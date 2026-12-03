//! Read the first-generation singleton as well as a set of separately revocable keys.
use std::{collections::HashSet, io};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use webauthn_rs::prelude::Passkey;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct EnrolledKey {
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
            .any(|key| !seen.insert(key.credential.cred_id().to_vec()))
        {
            return Err(io::Error::other("duplicate management passkey"));
        }
        Ok(Self { document, keys })
    }

    pub(super) fn encode(&mut self) -> io::Result<Vec<u8>> {
        // Keep an untouched singleton readable on the first upgrade login.
        if self.keys.len() == 1 && self.document.get("credential").is_some() {
            self.document["credential"] = serde_json::to_value(&self.keys[0].credential)?;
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
