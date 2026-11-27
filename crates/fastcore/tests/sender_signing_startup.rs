//! A configured signing key must work before the sender can claim queued mail.
use std::process::Command;

#[test]
fn unusable_default_signing_key_stops_delivery_at_startup() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.pem");
    for (name, value, reason) in [
        (
            "MAILRS_DKIM_PRIVATE_KEY",
            missing.to_str().unwrap(),
            "cannot read the configured DKIM signing key",
        ),
        (
            "MAILRS_DKIM_PRIVATE_KEY_PEM",
            "invalid test key",
            "failed to parse DKIM key",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_mailrs-fastcore-sender"))
            .env_clear()
            .env("MAILRS_KEVY_URL", "kevy://127.0.0.1:1")
            .env("MAILRS_DKIM_DOMAIN", "example.test")
            .env("MAILRS_DKIM_SELECTOR", "mail")
            .env(name, value)
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{error}");
        assert!(error.contains(reason), "{error}");
        assert!(!error.contains("invalid test key"));
    }
}
