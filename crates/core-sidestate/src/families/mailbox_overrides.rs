//! Explicit mailbox grant decisions belong to one incarnation of an account.
//! Historical address-keyed JSON was never authoritative and is not read here.
use kevy_client::Connection;
use mailrs_core_api::method::admin::AccountIdentity;
use serde::{Deserialize, Serialize};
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
    let Some(raw) = conn.get(key(identity).as_bytes())? else {
        return Ok(Overrides::default());
    };
    let settings: Overrides = serde_json::from_slice(&raw)?;
    if !settings.valid() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid mailbox permission override",
        ));
    }
    Ok(settings)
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
