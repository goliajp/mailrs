//! TOTP helpers — mirrored from `crates/server/src/totp.rs` so
//! `mailrs-webapi` doesn't need to depend on the server binary crate.
//! Same algorithm (SHA1, 6 digits, 30 s period).

use axum::http::StatusCode;
use rand_core::Rng;
use totp_rs::{Algorithm, Builder, Secret, Totp};

/// Generate a random base32-encoded TOTP secret (160 bits / 20 bytes).
pub fn generate_secret() -> String {
    let mut raw = [0u8; 20];
    rand_core::UnwrapErr(getrandom::SysRng).fill_bytes(&mut raw);
    Secret::from(raw).to_base32()
}

/// Build a TOTP instance from a base32-encoded secret + account label.
pub fn build_totp(secret_base32: &str, account: &str) -> Result<Totp, String> {
    let secret = Secret::try_from_base32(secret_base32).map_err(|e| e.to_string())?;
    Builder::new()
        .with_algorithm(Algorithm::SHA1)
        .with_digits(6)
        .with_skew(1)
        .with_step_duration(30)
        .with_secret(secret)
        .with_issuer(Some("mailrs"))
        .with_account_name(account)
        .build()
        .map_err(|e| e.to_string())
}

/// Verify a 6-digit code against a base32-encoded secret.
pub fn verify_code(secret_base32: &str, code: &str) -> bool {
    let Ok(totp) = build_totp(secret_base32, "") else {
        return false;
    };
    totp.check_current(code).is_some()
}

/// otpauth URL for QR-code enrollment.
pub fn get_otpauth_url(secret_base32: &str, account: &str, issuer: &str) -> String {
    format!(
        "otpauth://totp/{issuer}:{account}?secret={secret_base32}&issuer={issuer}&algorithm=SHA1&digits=6&period=30",
    )
}

/// Eight 8-hex-char recovery codes.
pub fn generate_recovery_codes() -> Vec<String> {
    (0..8)
        .map(|_| {
            let mut bytes = [0u8; 4];
            rand_core::UnwrapErr(getrandom::SysRng).fill_bytes(&mut bytes);
            hex::encode(bytes)
        })
        .collect()
}

/// Field of `totp:{address}` holding the recovery codes' argon2 hashes,
/// one per line (a PHC string has commas in it).
pub const RECOVERY_HASHES: &[u8] = b"recovery_hashes";
/// Where codes were once kept in plaintext; read only to convert them.
const RECOVERY_PLAIN: &[u8] = b"recovery_codes";

fn hash(code: &str) -> Result<String, password_hash::Error> {
    use argon2::password_hash::PasswordHasher;
    Ok(argon2::Argon2::default()
        .hash_password(code.as_bytes())?
        .to_string())
}

fn matches(code: &str, stored: &str) -> bool {
    use password_hash::{PasswordVerifier, phc::PasswordHash};
    PasswordHash::new(stored).is_ok_and(|h| {
        argon2::Argon2::default()
            .verify_password(code.as_bytes(), &h)
            .is_ok()
    })
}

/// The stored form of `codes`.
pub fn hash_recovery_codes(codes: &[String]) -> Result<String, password_hash::Error> {
    codes
        .iter()
        .map(|c| hash(c))
        .collect::<Result<Vec<_>, _>>()
        .map(|hashes| hashes.join("\n"))
}

/// Where an account stands on its second factor for one attempt.
#[derive(Debug, PartialEq, Eq)]
pub enum SecondFactor {
    /// No authenticator enrolled; the password is all there is.
    NotEnrolled,
    /// Enrolled, and the attempt carried no code.
    Missing,
    /// The code is the current one-time code, or a recovery code (now used up).
    Passed,
    /// The code is neither.
    Failed,
}

/// Check `code` against `address`'s enrolled authenticator, the way every
/// sign-in and every confirmation does. A store that cannot be read is an
/// error, never "not enrolled": that would let a blink of the store skip
/// the second factor.
pub fn second_factor(address: &str, code: Option<&str>) -> Result<SecondFactor, StatusCode> {
    let key = mailrs_core_sidestate::keys::credentials::totp_key(address);
    crate::handlers::kevy_util::off_reactor(|| {
        crate::kevy_pool::with_conn(|c| {
            let secret = c.hget(key.as_bytes(), b"secret")?;
            let enabled = c.hget(key.as_bytes(), b"enabled")?;
            match enabled.as_deref() {
                None | Some(b"0") => return Ok(SecondFactor::NotEnrolled),
                Some(b"1") => {}
                Some(_) => {
                    return Err(std::io::Error::other(
                        "invalid authenticator enrollment flag",
                    ));
                }
            }
            let secret = secret
                .ok_or_else(|| std::io::Error::other("enrolled authenticator has no secret"))?;
            let Some(code) = code else {
                return Ok(SecondFactor::Missing);
            };
            if verify_code(&String::from_utf8(secret).unwrap_or_default(), code)
                || consume_recovery_code(c, &key, code)?
            {
                return Ok(SecondFactor::Passed);
            }
            Ok(SecondFactor::Failed)
        })
    })
    .map_err(|error| {
        tracing::warn!(%error, "authenticator check failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })
}

/// Use up `code` if it is one of `key`'s recovery codes. Codes still kept
/// in plaintext are hashed and the plaintext dropped on the way, whether
/// or not `code` matches.
pub fn consume_recovery_code(
    c: &mut kevy_client::Connection,
    key: &str,
    code: &str,
) -> std::io::Result<bool> {
    let key = key.as_bytes();
    let code = code.trim();
    loop {
        let stored = c.hget(key, RECOVERY_HASHES)?.unwrap_or_default();
        let plain = c.hget(key, RECOVERY_PLAIN)?.unwrap_or_default();
        let text = |bytes: Vec<u8>| {
            String::from_utf8(bytes)
                .map_err(|_| std::io::Error::other("invalid recovery code record"))
        };
        let mut hashes: Vec<String> = text(stored.clone())?.lines().map(str::to_owned).collect();
        for legacy in text(plain.clone())?.split(',').filter(|s| !s.is_empty()) {
            hashes.push(
                hash(legacy).map_err(|_| std::io::Error::other("could not hash recovery code"))?,
            );
        }
        let hit = (!code.is_empty())
            .then(|| hashes.iter().position(|h| matches(code, h)))
            .flatten();
        if let Some(i) = hit {
            hashes.remove(i);
        } else if plain.is_empty() {
            return Ok(false);
        }
        let replacement = hashes.join("\n");
        if replace_codes(c, key, &stored, &plain, replacement.as_bytes())? {
            return Ok(hit.is_some());
        }
        // Another caller used a code or replaced the authenticator while hashing.
    }
}

fn replace_codes(
    c: &mut kevy_client::Connection,
    key: &[u8],
    stored: &[u8],
    plain: &[u8],
    replacement: &[u8],
) -> std::io::Result<bool> {
    if let kevy_client::Connection::Embedded(store) = c {
        return Ok(store.atomic_all_shards(|ctx| {
            if ctx
                .hget(key, RECOVERY_HASHES)?
                .as_deref()
                .unwrap_or_default()
                != stored
                || ctx
                    .hget(key, RECOVERY_PLAIN)?
                    .as_deref()
                    .unwrap_or_default()
                    != plain
            {
                return Ok(false);
            }
            ctx.hset(key, &[(RECOVERY_HASHES, replacement)])?;
            ctx.hdel(key, &[RECOVERY_PLAIN])?;
            Ok(true)
        })?);
    }
    const REPLACE: &[u8] = br#"
if (redis.call('HGET', KEYS[1], ARGV[1]) or '') ~= ARGV[3] or
   (redis.call('HGET', KEYS[1], ARGV[2]) or '') ~= ARGV[4] then return 0 end
redis.call('HSET', KEYS[1], ARGV[1], ARGV[5])
redis.call('HDEL', KEYS[1], ARGV[2])
return 1
"#;
    let replies = c.pipeline(|p| {
        p.cmd(&[
            b"EVAL",
            REPLACE,
            b"1",
            key,
            RECOVERY_HASHES,
            RECOVERY_PLAIN,
            stored,
            plain,
            replacement,
        ]);
    })?;
    match replies.as_slice() {
        [kevy_client::Reply::Int(1)] => Ok(true),
        [kevy_client::Reply::Int(0)] => Ok(false),
        _ => Err(std::io::Error::other("could not replace recovery codes")),
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    #[test]
    fn a_code_works_once_and_plaintext_codes_are_converted() {
        let mut c = kevy_client::Connection::connect("mem://recovery-codes").unwrap();
        let key = &mailrs_core_sidestate::keys::credentials::totp_key("alice@x.test");
        c.hset(key.as_bytes(), &[(RECOVERY_PLAIN, b"aaaa1111,bbbb2222")])
            .unwrap();
        assert!(!consume_recovery_code(&mut c, key, "nope").unwrap());
        assert_eq!(
            c.hget(key.as_bytes(), RECOVERY_PLAIN).unwrap(),
            None,
            "plaintext dropped"
        );
        let stored =
            String::from_utf8(c.hget(key.as_bytes(), RECOVERY_HASHES).unwrap().unwrap()).unwrap();
        assert_eq!(stored.lines().count(), 2);
        assert!(!stored.contains("aaaa1111"));
        assert!(consume_recovery_code(&mut c, key, "aaaa1111").unwrap());
        assert!(
            !consume_recovery_code(&mut c, key, "aaaa1111").unwrap(),
            "used up"
        );
        assert!(consume_recovery_code(&mut c, key, " bbbb2222 ").unwrap());
        assert!(!consume_recovery_code(&mut c, key, "").unwrap());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn concurrent_redemption_preserves_other_codes() {
        let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
        for url in [url.as_str(), "mem://recovery-race"] {
            let key = &mailrs_core_sidestate::keys::credentials::totp_key("concurrent");
            let mut db = kevy_client::Connection::connect(url).unwrap();
            db.hset(key.as_bytes(), &[(RECOVERY_PLAIN, b"aaaa1111,bbbb2222")])
                .unwrap();
            let start = std::sync::Barrier::new(2);
            let winners = std::thread::scope(|scope| {
                let workers: Vec<_> = (0..2)
                    .map(|_| {
                        scope.spawn(|| {
                            let mut db = kevy_client::Connection::connect(url).unwrap();
                            start.wait();
                            consume_recovery_code(&mut db, key, "aaaa1111").unwrap()
                        })
                    })
                    .collect();
                workers
                    .into_iter()
                    .map(|w| usize::from(w.join().unwrap()))
                    .sum::<usize>()
            });
            assert_eq!(winners, 1);
            assert!(consume_recovery_code(&mut db, key, "bbbb2222").unwrap());
            assert!(db.hget(key.as_bytes(), RECOVERY_PLAIN).unwrap().is_none());
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn enrollment_replaces_old_backup_codes_and_rejects_stale_changes() {
        use crate::handlers::totp_enrollment::Change;
        let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
        for url in [url.as_str(), "mem://recovery-enrollment"] {
            let mut db = kevy_client::Connection::connect(url).unwrap();
            let key = mailrs_core_sidestate::keys::credentials::totp_key("enrollment");
            let key = key.as_bytes();
            db.hset(key, &[(RECOVERY_PLAIN, b"old")]).unwrap();
            let first = Change::Prepare {
                secret: "first",
                hashes: "first-hashes",
            };
            let second = Change::Prepare {
                secret: "second",
                hashes: "second-hashes",
            };
            assert!(first.commit(&mut db, key).unwrap());
            assert!(second.commit(&mut db, key).unwrap());
            assert!(db.hget(key, RECOVERY_PLAIN).unwrap().is_none());
            assert!(!Change::Enable("first").commit(&mut db, key).unwrap());
            assert!(Change::Enable("second").commit(&mut db, key).unwrap());
            assert!(!first.commit(&mut db, key).unwrap());
            assert!(!Change::Disable("first").commit(&mut db, key).unwrap());
            assert_eq!(
                db.hget(key, RECOVERY_HASHES).unwrap().unwrap(),
                b"second-hashes"
            );
            assert!(Change::Disable("second").commit(&mut db, key).unwrap());
            assert!(!Change::Enable("second").commit(&mut db, key).unwrap());
            assert!(db.hget(key, RECOVERY_HASHES).unwrap().is_none());
        }
    }

    #[test]
    fn new_codes_are_stored_hashed() {
        let codes = generate_recovery_codes();
        let stored = hash_recovery_codes(&codes).unwrap();
        assert_eq!(stored.lines().count(), 8);
        for code in &codes {
            assert!(!stored.contains(code.as_str()));
        }
    }
}
