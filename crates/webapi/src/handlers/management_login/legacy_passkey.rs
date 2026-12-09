//! A stored management passkey in either form: the `webauthn_l3` record,
//! which carries `"v"`, or the `Passkey` record webauthn-rs 0.6 wrote before
//! it. Passkeys are always written in the `webauthn_l3` form.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _, ser::Error as _};
use serde_json::Value;
use webauthn_l3::{CredentialPublicKey, Passkey};

pub(crate) fn read(value: &Value) -> Result<Passkey, String> {
    if value.get("v").is_some() {
        return Passkey::from_json(value.to_string().as_bytes()).map_err(|e| e.to_string());
    }
    let cred = value.get("cred").ok_or("no cred member")?;
    let counter = cred
        .get("counter")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or("counter is not a u32")?;
    let flag = |name: &str| {
        cred.get(name)
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("{name} is not a boolean"))
    };
    let key = public_key(cred.get("cred").ok_or("no public key")?)?;
    let mut passkey = Passkey::from_parts(
        bytes(cred.get("cred_id"), "cred_id")?,
        &key.to_cose(),
        counter,
        flag("user_verified")?,
        flag("backup_eligible")?,
        flag("backup_state")?,
    )
    .map_err(|e| e.to_string())?;
    passkey.transports = transports(cred.get("transports"))?;
    Ok(passkey)
}

pub(crate) fn to_value(passkey: &Passkey) -> serde_json::Result<Value> {
    serde_json::from_str(&passkey.to_json())
}

pub(super) fn serialize<S: Serializer>(passkey: &Passkey, s: S) -> Result<S::Ok, S::Error> {
    to_value(passkey).map_err(S::Error::custom)?.serialize(s)
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Passkey, D::Error> {
    read(&Value::deserialize(d)?).map_err(D::Error::custom)
}

// webauthn-rs writes `COSEKey { type_, key: COSEKeyType }`; the key type is an
// externally tagged enum and its byte fields are base64url or byte arrays
fn public_key(cose: &Value) -> Result<CredentialPublicKey, String> {
    let alg = cose
        .get("type_")
        .and_then(Value::as_str)
        .ok_or("no algorithm")?;
    let (kind, params) = match cose.get("key").and_then(Value::as_object) {
        Some(key) if key.len() == 1 => key.iter().next().ok_or("no key type")?,
        _ => return Err("key is not one tagged key type".into()),
    };
    let curve = params.get("curve").and_then(Value::as_str);
    let field = |name: &str| bytes(params.get(name), name);
    match (alg, kind.as_str(), curve) {
        ("ES256" | "ECDSA_SHA256", "EC_EC2", Some("SECP256R1")) => Ok(CredentialPublicKey::Es256 {
            x: sized(field("x")?, "x")?,
            y: sized(field("y")?, "y")?,
        }),
        ("ES384" | "ECDSA_SHA384", "EC_EC2", Some("SECP384R1")) => Ok(CredentialPublicKey::Es384 {
            x: sized(field("x")?, "x")?,
            y: sized(field("y")?, "y")?,
        }),
        ("EDDSA", "EC_OKP", Some("ED25519")) => Ok(CredentialPublicKey::Ed25519 {
            x: sized(field("x")?, "x")?,
        }),
        ("RS256", "RSA", None) => Ok(CredentialPublicKey::Rs256 {
            n: minimal(field("n")?),
            e: minimal(field("e")?),
        }),
        _ => Err(format!(
            "unsupported key {alg} {kind} {}",
            curve.unwrap_or("-")
        )),
    }
}

/// Compares a record read back after conversion with the webauthn-rs record
/// it came from, field by field: the credential id, every public key
/// parameter as it sits in the COSE key, the counter and the flags. The COSE
/// key is decoded here rather than through `CredentialPublicKey`, so a
/// mistake in building it cannot hide in the comparison.
pub(crate) fn same_as_stored(stored: &Value, now: &Passkey) -> Result<(), String> {
    if stored.get("v").is_some() {
        return Ok(());
    }
    let cred = stored.get("cred").ok_or("no cred member")?;
    if bytes(cred.get("cred_id"), "cred_id")? != now.id {
        return Err("credential id differs".into());
    }
    let (_, params) = cred
        .get("cred")
        .and_then(|c| c.get("key"))
        .and_then(Value::as_object)
        .and_then(|k| k.iter().next())
        .ok_or("no key parameters")?;
    let cose = now.public_key.to_cose();
    let decoded = webauthn_l3::cbor::decode(&cose).map_err(|_| "cose key does not decode")?;
    let webauthn_l3::cbor::Value::Map(entries) = decoded else {
        return Err("cose key is not a map".into());
    };
    let label = |n: u64| {
        entries.iter().find_map(|(k, v)| match (k, v) {
            (webauthn_l3::cbor::Value::Negative(m), webauthn_l3::cbor::Value::Bytes(b))
                if *m == n =>
            {
                Some(b.to_vec())
            }
            _ => None,
        })
    };
    // ec2 and okp keep x at -2 and y at -3; rsa keeps n at -1 and e at -2
    let wanted: &[(&str, u64)] = match params.get("curve") {
        Some(_) => &[("x", 1), ("y", 2)],
        None => &[("n", 0), ("e", 1)],
    };
    for (name, n) in wanted {
        let Some(value) = params.get(*name) else {
            continue;
        };
        let mut was = bytes(Some(value), name)?;
        if params.get("curve").is_none() {
            was = minimal(was);
        }
        if label(*n).as_deref() != Some(was.as_slice()) {
            return Err(format!("public key {name} differs"));
        }
    }
    let flag = |name: &str| cred.get(name).and_then(Value::as_bool);
    if cred.get("counter").and_then(Value::as_u64) != Some(u64::from(now.sign_count))
        || flag("user_verified") != Some(now.user_verified)
        || flag("backup_eligible") != Some(now.backup_eligible)
        || flag("backup_state") != Some(now.backup_state)
    {
        return Err("counter or flags differ".into());
    }
    Ok(())
}

fn bytes(value: Option<&Value>, name: &str) -> Result<Vec<u8>, String> {
    match value {
        Some(Value::String(s)) => URL_SAFE_NO_PAD
            .decode(s)
            .map_err(|_| format!("{name} is not base64url")),
        Some(Value::Array(items)) => items
            .iter()
            .map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok()))
            .collect::<Option<Vec<u8>>>()
            .ok_or_else(|| format!("{name} is not a byte array")),
        _ => Err(format!("{name} is missing")),
    }
}

fn sized<const N: usize>(bytes: Vec<u8>, name: &str) -> Result<[u8; N], String> {
    let len = bytes.len();
    bytes
        .try_into()
        .map_err(|_| format!("{name} is {len} bytes, not {N}"))
}

// COSE carries RSA integers without leading zeros
fn minimal(mut bytes: Vec<u8>) -> Vec<u8> {
    let zeros = bytes.iter().take_while(|b| **b == 0).count();
    bytes.drain(..zeros);
    bytes
}

fn transports(value: Option<&Value>) -> Result<Vec<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|t| t.as_str().map(str::to_owned))
            .filter(|t| t.as_deref() != Some("unknown"))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| "transports are not strings".into()),
        Some(_) => Err("transports is not a list".into()),
    }
}

#[cfg(test)]
#[path = "legacy_passkey_tests.rs"]
mod tests;
