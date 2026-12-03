//! Explicit mailbox grant decisions belong to one incarnation of an account.
//! Historical address-keyed JSON was never authoritative and is not read here.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use kevy_client::Connection;
use mailrs_core_api::method::admin::AccountIdentity;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub permission: String,
    pub granted: bool,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Overrides {
    pub overrides: Vec<Entry>,
}

impl Overrides {
    pub fn denies(&self, permission: &str) -> bool {
        self.overrides
            .iter()
            .any(|entry| !entry.granted && entry.permission == permission)
    }

    pub fn valid(&self) -> bool {
        self.overrides.len() <= super::permission_groups::MAILBOX_GRANTS.len()
            && self.overrides.iter().enumerate().all(|(index, entry)| {
                super::permission_groups::MAILBOX_GRANTS.contains(&entry.permission.as_str())
                    && !self.overrides[..index]
                        .iter()
                        .any(|prior| prior.permission == entry.permission)
            })
    }

    pub fn apply(self, grants: &mut Vec<String>) -> Vec<String> {
        let mut denied = Vec::new();
        for entry in self.overrides {
            grants.retain(|grant| grant != &entry.permission);
            if entry.granted {
                grants.push(entry.permission);
            } else {
                denied.push(entry.permission);
            }
        }
        grants.sort();
        grants.dedup();
        denied
    }
}

fn key(identity: AccountIdentity) -> String {
    format!(
        "management:mailbox-overrides:{}:{}",
        identity.principal_id.0, identity.mailbox_id.0
    )
}

pub fn load(conn: &mut Connection, identity: AccountIdentity) -> io::Result<Overrides> {
    decode(conn.get(key(identity).as_bytes())?.as_deref())
}

fn decode(raw: Option<&[u8]>) -> io::Result<Overrides> {
    let settings: Overrides = match raw {
        Some(bytes) => serde_json::from_slice(bytes)?,
        None => Overrides::default(),
    };
    if !settings.valid() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid mailbox permission override",
        ));
    }
    Ok(settings)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub revision: String,
    pub overrides: Vec<Entry>,
}

impl Snapshot {
    pub fn into_settings(self) -> Overrides {
        Overrides {
            overrides: self.overrides,
        }
    }
}

fn revision(key: &str, raw: Option<&[u8]>) -> String {
    let mut hash = Sha256::new();
    hash.update(key.as_bytes());
    hash.update([0]);
    hash.update(raw.unwrap_or_default());
    URL_SAFE_NO_PAD.encode(hash.finalize())
}

pub fn snapshot(conn: &mut Connection, identity: AccountIdentity) -> io::Result<Snapshot> {
    let key = key(identity);
    let raw = conn.get(key.as_bytes())?;
    let settings = decode(raw.as_deref())?;
    Ok(Snapshot {
        revision: revision(&key, raw.as_deref()),
        overrides: settings.overrides,
    })
}

pub fn replace(
    conn: &mut Connection,
    identity: AccountIdentity,
    settings: &Overrides,
) -> io::Result<()> {
    if !settings.valid() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid mailbox permission override",
        ));
    }
    let key = key(identity);
    if settings.overrides.is_empty() {
        conn.del(&[key.as_bytes()])?;
    } else {
        conn.set(key.as_bytes(), &serde_json::to_vec(settings)?)?;
    }
    Ok(())
}

/// Compare the bytes and mailbox identity seen by the editor in the same
/// transaction as the replacement. An empty override list is a valid state.
pub fn replace_if_current(
    conn: &mut Connection,
    identity: AccountIdentity,
    expected: &str,
    settings: &Overrides,
) -> io::Result<bool> {
    if !settings.valid() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid mailbox permission override",
        ));
    }
    let key = key(identity);
    let field = key.as_bytes();
    let bytes = serde_json::to_vec(settings)?;
    if let Connection::Embedded(store) = conn {
        return Ok(store.atomic_all_shards(|ctx| {
            if revision(&key, ctx.get(field)?.as_deref()) != expected {
                return Ok(false);
            }
            ctx.set(field, &bytes);
            Ok(true)
        })?);
    }
    conn.watch(&[field])?;
    let current = conn.get(field);
    if !current
        .as_ref()
        .is_ok_and(|raw| revision(&key, raw.as_deref()) == expected)
    {
        conn.unwatch()?;
        current?;
        return Ok(false);
    }
    let mut tx = conn.multi()?;
    tx.set(field, &bytes)?;
    let Some(mut replies) = tx.exec_watched_typed()? else {
        return Ok(false);
    };
    replies.next_ok()?;
    Ok(true)
}

/// Standalone cores without a side store have no managed overrides.
pub fn at(url: Option<&str>, identity: Option<AccountIdentity>) -> io::Result<Overrides> {
    match (url, identity) {
        (Some(url), Some(id)) => load(&mut Connection::connect(url)?, id),
        _ => Ok(Overrides::default()),
    }
}

/// Protocol directories call this after verifying the identity behind the credential.
pub async fn permits_read(
    url: Option<String>,
    identity: Option<AccountIdentity>,
) -> io::Result<bool> {
    if identity.is_none() || url.is_none() {
        return Ok(true);
    }
    tokio::task::spawn_blocking(move || {
        at(url.as_deref(), identity).map(|settings| !settings.denies("mail.read"))
    })
    .await
    .map_err(io::Error::other)?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_edit_cannot_replace_a_newer_policy_or_edit_another_mailbox() {
        let mut db = Connection::connect("mem://concurrent-overrides").unwrap();
        let identity = AccountIdentity::generate();
        let before = snapshot(&mut db, identity).unwrap().revision;
        let deny = Overrides {
            overrides: vec![Entry {
                permission: "mail.send".into(),
                granted: false,
            }],
        };
        assert!(!replace_if_current(&mut db, AccountIdentity::generate(), &before, &deny).unwrap());
        assert!(replace_if_current(&mut db, identity, &before, &deny).unwrap());
        assert!(!replace_if_current(&mut db, identity, &before, &Overrides::default()).unwrap());
        assert!(load(&mut db, identity).unwrap().denies("mail.send"));
    }

    #[test]
    fn denied_group_grant_is_removed_and_never_follows_a_recreated_address() {
        let mut db = Connection::connect("mem://scoped-overrides").unwrap();
        let id = AccountIdentity::generate();
        let entry = |p: &str, granted| Entry {
            permission: p.into(),
            granted,
        };
        let edits = Overrides {
            overrides: vec![entry("mail.send", false), entry("mail.read", true)],
        };
        db.set(
            b"admin:account:alice@example.test:overrides",
            br#"{"permissions":["admin.accounts"]}"#,
        )
        .unwrap();
        replace(&mut db, id, &edits).unwrap();
        for invalid in [
            vec![entry("admin.accounts", true)],
            vec![entry("mail.send", true), entry("mail.send", false)],
        ] {
            assert!(replace(&mut db, id, &Overrides { overrides: invalid }).is_err());
        }
        let mut grants = vec!["mail.send".to_string()];
        assert_eq!(load(&mut db, id).unwrap().apply(&mut grants), ["mail.send"]);
        assert_eq!(grants, ["mail.read"]);
        assert!(
            load(&mut db, AccountIdentity::generate())
                .unwrap()
                .overrides
                .is_empty()
        );
        db.set(key(id).as_bytes(), b"broken").unwrap();
        assert!(load(&mut db, id).is_err());
        replace(&mut db, id, &Overrides::default()).unwrap();
        assert!(load(&mut db, id).unwrap().overrides.is_empty());
    }
}
