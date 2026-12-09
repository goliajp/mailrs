//! Read the first-generation singleton as well as a set of separately revocable keys.
use std::{collections::HashSet, io};

use kevy_client::Connection;
use mailrs_core_sidestate::installation::{administrators, login};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use webauthn_l3::{Passkey, PendingRegistration, RelyingParty};

use super::legacy_passkey;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct EnrolledKey {
    #[serde(with = "legacy_passkey")]
    pub(super) credential: Passkey,
    pub(super) enrolled_at: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(super) label: String,
}

pub(super) const MAX_KEYS: usize = 8;

pub(super) struct KeySet {
    pub(super) keys: Vec<EnrolledKey>,
    pub(super) document: Value,
}

impl KeySet {
    pub(super) fn read(raw: &[u8]) -> io::Result<Self> {
        let document: Value = serde_json::from_slice(raw)?;
        let keys: Vec<EnrolledKey> = match (document.get("passkeys"), document.get("credential")) {
            (Some(keys), None) => serde_json::from_value(keys.clone())?,
            (None, Some(_)) => vec![serde_json::from_value(document.clone())?],
            _ => return Err(io::Error::other("missing or ambiguous management passkeys")),
        };
        if keys.is_empty() || keys.len() > MAX_KEYS {
            return Err(io::Error::other("invalid management passkey count"));
        }
        let mut seen = HashSet::new();
        if keys
            .iter()
            .any(|key| !seen.insert(key.credential.id.clone()))
        {
            return Err(io::Error::other("duplicate management passkey"));
        }
        Ok(Self { document, keys })
    }

    pub(super) fn encode(&mut self) -> io::Result<Vec<u8>> {
        // Keep an untouched singleton readable on the first upgrade login.
        if self.keys.len() == 1 && self.document.get("credential").is_some() {
            self.document["credential"] = legacy_passkey::to_value(&self.keys[0].credential)?;
        } else {
            let object = self
                .document
                .as_object_mut()
                .ok_or_else(|| io::Error::other("invalid factor record"))?;
            object.remove("credential");
            object.remove("enrolled_at");
            object.insert("passkeys".into(), serde_json::to_value(&self.keys)?);
        }
        Ok(serde_json::to_vec(&self.document)?)
    }
}

fn refused() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "registration refused")
}

/// Verify a new passkey. It must carry user verification and must not be
/// enrolled for any administrator of this installation already.
pub(crate) fn register(
    db: &mut Connection,
    rp: &RelyingParty,
    credential: &[u8],
    pending: &PendingRegistration,
) -> io::Result<Passkey> {
    let key = rp
        .finish_registration(credential, pending)
        .map_err(|_| refused())?;
    if !key.user_verified || enrolled_anywhere(db, &key.id)? {
        return Err(refused());
    }
    Ok(key)
}

fn enrolled_anywhere(db: &mut Connection, id: &[u8]) -> io::Result<bool> {
    for admin in administrators::list(db)? {
        let raw = match login::registered(db, &admin.username) {
            Ok((_, raw)) => raw,
            // a pending grant or ceremony holds no passkey
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => continue,
            Err(e) => return Err(e),
        };
        if KeySet::read(&raw)?
            .keys
            .iter()
            .any(|k| k.credential.id == id)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// One stored-key check of the rehearsal: the first 8 hex digits of
/// sha256(credential id), or `None` when the id itself is unreadable.
pub struct KeyCheck {
    pub fingerprint: Option<String>,
    pub outcome: Result<(), String>,
}

/// Convert every passkey of one stored factor document, then encode the
/// document and read it back, as the first login after the upgrade does.
pub fn rehearse(raw: &[u8]) -> Result<Vec<KeyCheck>, String> {
    use sha2::{Digest, Sha256};
    let document: Value = serde_json::from_slice(raw).map_err(|_| "not JSON")?;
    let stored: Vec<Option<&Value>> = match (document.get("passkeys"), document.get("credential")) {
        (Some(Value::Array(keys)), None) => keys.iter().map(|k| k.get("credential")).collect(),
        (None, Some(credential)) => vec![Some(credential)],
        _ => return Err("missing or ambiguous passkeys".into()),
    };
    let mut checks: Vec<KeyCheck> = stored
        .iter()
        .copied()
        .map(|value| {
            let converted = value
                .ok_or_else(|| "no credential".to_owned())
                .and_then(legacy_passkey::read);
            let id = match &converted {
                Ok(key) => Some(key.id.clone()),
                Err(_) => value.and_then(stored_id),
            };
            KeyCheck {
                fingerprint: id.map(|id| hex::encode(&Sha256::digest(&id)[..4])),
                outcome: converted.map(|_| ()),
            }
        })
        .collect();
    if checks.iter().all(|c| c.outcome.is_ok()) {
        // fixed messages: a serde error can quote the document
        let mut set = KeySet::read(raw).map_err(|_| "not a valid key set")?;
        let encoded = set.encode().map_err(|_| "could not encode")?;
        let again = KeySet::read(&encoded).map_err(|_| "encoded set does not read back")?;
        for ((check, original), (before, after)) in checks
            .iter_mut()
            .zip(&stored)
            .zip(set.keys.iter().zip(&again.keys))
        {
            if before.credential != after.credential || before.enrolled_at != after.enrolled_at {
                check.outcome = Err("changed by re-encoding".into());
            } else if let Some(original) = original {
                check.outcome = legacy_passkey::same_as_stored(original, &after.credential);
            }
        }
    }
    Ok(checks)
}

fn stored_id(value: &Value) -> Option<Vec<u8>> {
    let id = value
        .get("id")
        .or_else(|| value.get("cred").and_then(|c| c.get("cred_id")))?;
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    URL_SAFE_NO_PAD.decode(id.as_str()?).ok()
}
