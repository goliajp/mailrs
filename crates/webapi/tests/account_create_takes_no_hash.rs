//! Creating an account over REST takes a password and nothing else. The
//! core also accepts a ready hash, for copying accounts between cores; one
//! sent to webapi is ignored, so an administrator cannot set someone's
//! password to a value they know without going through the password rules.

mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;

use reqwest::Method;

async fn login_status(live: &live::Live, address: &str, password: &str) -> u16 {
    live.http
        .post(format!("{}/api/auth/login", live.base))
        .json(&serde_json::json!({ "address": address, "password": password }))
        .send()
        .await
        .expect("login")
        .status()
        .as_u16()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hash_sent_with_a_new_account_is_ignored() {
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    // SAFETY: the only test in this binary, before anything reads kevy
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
    };
    let live = live::start(&url).await;
    let operator = operator::operator(&live, &url).await;
    live.core.add_domain("example.test").await.unwrap();
    let known = {
        use argon2::password_hash::PasswordHasher;
        let salt = b"somesaltsomesalt";
        argon2::Argon2::default()
            .hash_password_with_salt(b"a-value-the-admin-knows", salt)
            .expect("hash")
            .to_string()
    };
    let supplied = uuid::Uuid::new_v4().to_string();
    for (address, hash) in [
        ("hashed@example.test", known.as_str()),
        ("emptied@example.test", ""),
    ] {
        let created = operator
            .request(&live, Method::POST, "/api/admin/accounts")
            .json(&serde_json::json!({
                "address": address, "display_name": "", "password": supplied, "password_hash": hash
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(created.status(), 204, "create {address}");
        assert_eq!(
            login_status(&live, address, &supplied).await,
            200,
            "{address} does not take the password that was sent"
        );
    }
    assert_eq!(
        login_status(&live, "hashed@example.test", "a-value-the-admin-knows").await,
        401,
        "the hash that was sent was stored"
    );
}
