//! Records written by webauthn-rs 0.6.2 (see the `source` of each fixture)
//! read as `webauthn_l3` passkeys that keep their key, counter and flags,
//! and still verify assertions signed by the original private key.
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{self, EcdsaKeyPair, Ed25519KeyPair, RsaKeyPair};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use webauthn_l3::{CredentialPublicKey, Passkey, RelyingParty};

use super::super::passkeys::{KeySet, rehearse};
use super::{read, same_as_stored, to_value};

const FIXTURES: &str = include_str!("../../../tests/fixtures/legacy_passkeys.jsonl");
const RP_ID: &str = "admin.example.test";
const ORIGIN: &str = "https://admin.example.test";

fn fixtures() -> Vec<Value> {
    FIXTURES
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn fixture(name: &str) -> Value {
    fixtures().into_iter().find(|f| f["name"] == name).unwrap()
}

fn b64(v: &Value) -> Vec<u8> {
    B64.decode(v.as_str().unwrap()).unwrap()
}

fn expected_key(cred: &Value) -> CredentialPublicKey {
    let key = &cred["cred"]["key"];
    if let Some(ec) = key.get("EC_EC2") {
        let (x, y) = (b64(&ec["x"]), b64(&ec["y"]));
        return match x.len() {
            32 => CredentialPublicKey::Es256 {
                x: x.try_into().unwrap(),
                y: y.try_into().unwrap(),
            },
            _ => CredentialPublicKey::Es384 {
                x: x.try_into().unwrap(),
                y: y.try_into().unwrap(),
            },
        };
    }
    if let Some(okp) = key.get("EC_OKP") {
        return CredentialPublicKey::Ed25519 {
            x: b64(&okp["x"]).try_into().unwrap(),
        };
    }
    let rsa = &key["RSA"];
    let e: Vec<u8> = rsa["e"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b.as_u64().unwrap() as u8)
        .collect();
    assert_eq!(e, [1, 0, 1]);
    CredentialPublicKey::Rs256 {
        n: b64(&rsa["n"]),
        e,
    }
}

#[test]
fn every_legacy_record_keeps_its_id_key_counter_and_flags() {
    let all = fixtures();
    assert_eq!(all.len(), 6);
    for f in &all {
        let cred = &f["legacy"]["cred"];
        let key = read(&f["legacy"]).unwrap_or_else(|e| panic!("{}: {e}", f["name"]));
        assert_eq!(key.id, b64(&cred["cred_id"]), "{}", f["name"]);
        assert_eq!(key.public_key, expected_key(cred), "{}", f["name"]);
        assert_eq!(u64::from(key.sign_count), cred["counter"].as_u64().unwrap());
        assert_eq!(key.user_verified, cred["user_verified"].as_bool().unwrap());
        assert_eq!(
            key.backup_eligible,
            cred["backup_eligible"].as_bool().unwrap()
        );
        assert_eq!(key.backup_state, cred["backup_state"].as_bool().unwrap());
        assert_eq!(key.user_id, None);
        let written = to_value(&key).unwrap();
        assert_eq!(written["v"], 1);
        assert_eq!(read(&written).unwrap(), key);
        assert_eq!(Passkey::from_json(key.to_json().as_bytes()).unwrap(), key);
    }
    let synced = read(&fixture("es256_synced")["legacy"]).unwrap();
    assert!(synced.backup_eligible && synced.backup_state && synced.sign_count == 0);
    assert_eq!(read(&fixture("rs256")["legacy"]).unwrap().sign_count, 7);
}

#[test]
fn the_rehearsal_comparison_catches_a_changed_id_key_or_counter() {
    for f in fixtures() {
        let legacy = &f["legacy"];
        let key = read(legacy).unwrap();
        same_as_stored(legacy, &key).unwrap_or_else(|e| panic!("{}: {e}", f["name"]));
        let mut id = key.clone();
        id.id[0] ^= 1;
        assert_eq!(
            same_as_stored(legacy, &id).unwrap_err(),
            "credential id differs"
        );
        let mut counter = key.clone();
        counter.sign_count += 1;
        assert_eq!(
            same_as_stored(legacy, &counter).unwrap_err(),
            "counter or flags differ"
        );
        let mut public = key.clone();
        public.public_key = match key.public_key {
            CredentialPublicKey::Es256 { x, mut y } => {
                y[31] ^= 1;
                CredentialPublicKey::Es256 { x, y }
            }
            CredentialPublicKey::Es384 { mut x, y } => {
                x[0] ^= 1;
                CredentialPublicKey::Es384 { x, y }
            }
            CredentialPublicKey::Ed25519 { mut x } => {
                x[5] ^= 1;
                CredentialPublicKey::Ed25519 { x }
            }
            CredentialPublicKey::Rs256 { mut n, e } => {
                n[10] ^= 1;
                CredentialPublicKey::Rs256 { n, e }
            }
        };
        assert!(
            same_as_stored(legacy, &public)
                .unwrap_err()
                .starts_with("public key "),
            "{}",
            f["name"]
        );
    }
}

type Sign = Box<dyn Fn(&[u8]) -> Vec<u8>>;

fn signer(name: &str, pkcs8: &[u8]) -> Sign {
    let rng = SystemRandom::new();
    let ecdsa = |alg: &'static signature::EcdsaSigningAlgorithm| {
        let pair = EcdsaKeyPair::from_pkcs8(alg, pkcs8).unwrap();
        Box::new(move |m: &[u8]| {
            pair.sign(&SystemRandom::new(), m)
                .unwrap()
                .as_ref()
                .to_vec()
        }) as Sign
    };
    match name {
        "es256_platform" | "es256_synced" => ecdsa(&signature::ECDSA_P256_SHA256_ASN1_SIGNING),
        "es384" => ecdsa(&signature::ECDSA_P384_SHA384_ASN1_SIGNING),
        "ed25519" => {
            let pair = Ed25519KeyPair::from_pkcs8(pkcs8).unwrap();
            Box::new(move |m: &[u8]| pair.sign(m).as_ref().to_vec())
        }
        "rs256" => {
            let pair = RsaKeyPair::from_pkcs8(pkcs8).unwrap();
            Box::new(move |m: &[u8]| {
                let mut sig = vec![0; pair.public_modulus_len()];
                pair.sign(&signature::RSA_PKCS1_SHA256, &rng, m, &mut sig)
                    .unwrap();
                sig
            })
        }
        other => panic!("no signer for {other}"),
    }
}

// the AuthenticationResponseJSON a browser would send for `key`
fn assertion(
    options: &str,
    key: &Passkey,
    counter: u32,
    sign: &dyn Fn(&[u8]) -> Vec<u8>,
) -> Vec<u8> {
    let options: Value = serde_json::from_str(options).unwrap();
    let challenge = options["challenge"].as_str().unwrap();
    let client = format!(
        r#"{{"type":"webauthn.get","challenge":"{challenge}","origin":"{ORIGIN}","crossOrigin":false}}"#
    );
    let mut flags = 0x05;
    if key.backup_eligible {
        flags |= 0x08;
    }
    if key.backup_state {
        flags |= 0x10;
    }
    let mut auth_data = Sha256::digest(RP_ID).to_vec();
    auth_data.push(flags);
    auth_data.extend_from_slice(&counter.to_be_bytes());
    let mut signed = auth_data.clone();
    signed.extend_from_slice(&Sha256::digest(client.as_bytes()));
    let id = B64.encode(&key.id);
    json!({
        "id": id, "rawId": id, "type": "public-key",
        "response": {
            "clientDataJSON": B64.encode(client),
            "authenticatorData": B64.encode(&auth_data),
            "signature": B64.encode(sign(&signed)),
            "userHandle": B64.encode([0x11; 16]),
        },
        "clientExtensionResults": {},
    })
    .to_string()
    .into_bytes()
}

#[test]
fn a_converted_record_verifies_its_original_private_key() {
    let rp = RelyingParty::new(RP_ID, "Mailrs administration", ORIGIN);
    let mut checked = 0;
    for f in fixtures() {
        let Some(pkcs8) = f["pkcs8"].as_str() else {
            continue;
        };
        let name = f["name"].as_str().unwrap();
        let sign = signer(name, &B64.decode(pkcs8).unwrap());
        let mut key = read(&f["legacy"]).unwrap();
        let next = match key.sign_count {
            0 => 0,
            n => n + 1,
        };
        let (options, pending) = rp.start_authentication(&[key.clone()]).unwrap();
        let response = assertion(&options, &key, next, &*sign);
        let result = rp
            .finish_authentication_with(&response, &pending, &key)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            result.user_verified && !result.counter_regressed(),
            "{name}"
        );
        key.update(&result);
        assert_eq!(key.sign_count, next);

        // the same private key cannot replay an old counter
        if next > 0 {
            let (options, pending) = rp.start_authentication(&[key.clone()]).unwrap();
            let response = assertion(&options, &key, next, &*sign);
            let result = rp
                .finish_authentication_with(&response, &pending, &key)
                .unwrap();
            assert!(result.counter_regressed(), "{name}");
        }
        // and a changed signature does not verify
        let (options, pending) = rp.start_authentication(&[key.clone()]).unwrap();
        let mut response: Value =
            serde_json::from_slice(&assertion(&options, &key, next + 1, &*sign)).unwrap();
        let mut sig = b64(&response["response"]["signature"]);
        let last = sig.len() - 1;
        sig[last] ^= 1;
        response["response"]["signature"] = B64.encode(sig).into();
        let tampered = response.to_string().into_bytes();
        assert!(
            rp.finish_authentication_with(&tampered, &pending, &key)
                .is_err(),
            "{name}"
        );
        checked += 1;
    }
    assert_eq!(checked, 5);
}

#[test]
fn records_that_cannot_be_converted_say_why() {
    let base = fixture("es256_platform")["legacy"].clone();
    let mut short = base.clone();
    short["cred"]["cred"]["key"]["EC_EC2"]["x"] = B64.encode([1u8; 31]).into();
    assert_eq!(read(&short).unwrap_err(), "x is 31 bytes, not 32");
    let mut unsupported = base.clone();
    unsupported["cred"]["cred"]["type_"] = "INSECURE_RS1".into();
    assert!(
        read(&unsupported)
            .unwrap_err()
            .starts_with("unsupported key")
    );
    let mut counter = base.clone();
    counter["cred"]["counter"] = (u64::from(u32::MAX) + 1).into();
    assert_eq!(read(&counter).unwrap_err(), "counter is not a u32");
    assert_eq!(read(&json!({})).unwrap_err(), "no cred member");
    let mut array_id = base.clone();
    array_id["cred"]["cred_id"] = json!(b64(&base["cred"]["cred_id"]));
    assert_eq!(read(&array_id).unwrap(), read(&base).unwrap());
}

#[test]
fn a_singleton_and_a_key_list_are_rewritten_in_the_new_form() {
    let legacy = fixture("es256_platform")["legacy"].clone();
    let singleton = json!({
        "kind": "passkey", "enrolled_at": 1, "session_generation": "g",
        "totp": {"secret": "JBSWY3DPEHPK3PXP"}, "credential": legacy,
    });
    let mut set = KeySet::read(&serde_json::to_vec(&singleton).unwrap()).unwrap();
    let written: Value = serde_json::from_slice(&set.encode().unwrap()).unwrap();
    assert_eq!(written["credential"]["v"], 1);
    assert_eq!(written["totp"], singleton["totp"]);
    let mut list = KeySet::read(&serde_json::to_vec(&written).unwrap()).unwrap();
    list.keys.push(super::super::passkeys::EnrolledKey {
        credential: read(&fixture("rs256")["legacy"]).unwrap(),
        enrolled_at: 2,
        label: "Backup".into(),
    });
    let written: Value = serde_json::from_slice(&list.encode().unwrap()).unwrap();
    assert!(written.get("credential").is_none());
    assert_eq!(written["passkeys"][1]["credential"]["v"], 1);
    assert_eq!(
        KeySet::read(&serde_json::to_vec(&written).unwrap())
            .unwrap()
            .keys
            .len(),
        2
    );
}

#[test]
fn the_rehearsal_reports_each_key_without_its_material() {
    let all: Vec<Value> = fixtures()
        .into_iter()
        .map(|f| f["legacy"].clone())
        .collect();
    let keys: Vec<Value> = all
        .iter()
        .enumerate()
        .map(|(i, c)| json!({"credential": c, "enrolled_at": i, "label": ""}))
        .collect();
    let document =
        json!({"kind": "passkey", "totp": {"secret": "JBSWY3DPEHPK3PXP"}, "passkeys": keys});
    let checks = rehearse(&serde_json::to_vec(&document).unwrap()).unwrap();
    assert_eq!(checks.len(), 6);
    for (check, legacy) in checks.iter().zip(&all) {
        assert!(check.outcome.is_ok());
        let id = b64(&legacy["cred"]["cred_id"]);
        let full = hex::encode(Sha256::digest(&id));
        assert_eq!(check.fingerprint.as_deref(), Some(&full[..8]));
    }

    let mut broken = document.clone();
    broken["passkeys"][2]["credential"]["cred"]["cred"]["type_"] = "INSECURE_RS1".into();
    let checks = rehearse(&serde_json::to_vec(&broken).unwrap()).unwrap();
    let failed: Vec<_> = checks.iter().filter(|c| c.outcome.is_err()).collect();
    assert_eq!(failed.len(), 1);
    let reason = failed[0].outcome.as_ref().unwrap_err();
    assert!(!reason.contains("JBSWY3DP"));
    assert!(failed[0].fingerprint.is_some());

    let mut bad_set = document.clone();
    bad_set["passkeys"][1]["enrolled_at"] = "JBSWY3DPEHPK3PXP".into();
    let reason = match rehearse(&serde_json::to_vec(&bad_set).unwrap()) {
        Err(reason) => reason,
        Ok(_) => panic!("an unreadable key set passed"),
    };
    assert!(!reason.contains("JBSWY3DP"));
    assert!(rehearse(b"not json").is_err());
}
