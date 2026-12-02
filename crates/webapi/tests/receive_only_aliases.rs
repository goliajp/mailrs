//! An inbound alias has no credentials, even when a migrated store still
//! contains an old account record under that name.
mod live;

use mailrs_core_api::{error::CoreApiError, method::admin::AddAccountRequest};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn aliases_receive_without_becoming_principals() {
    const STORE: &str = "mem://receive-only-aliases";
    const OWNER: &str = "owner@example.test";
    const ALIAS: &str = "staff@example.test";
    const PASSWORD: &str = "test-mail-password";
    // SAFETY: this binary runs a single test.
    unsafe { std::env::set_var("MAILRS_KEVY_URL", STORE) };
    let live = live::start(STORE).await;
    live.add_account(OWNER, PASSWORD).await;
    live.core.upsert_local_alias(ALIAS, OWNER).await.unwrap();
    assert_eq!(
        live.mailbox.resolve_alias(ALIAS).unwrap().as_deref(),
        Some(OWNER)
    );

    let new = AddAccountRequest {
        address: ALIAS.into(),
        display_name: String::new(),
        password: PASSWORD.into(),
        password_hash: None,
    };
    assert!(matches!(
        live.core.add_account(&new).await,
        Err(CoreApiError::Conflict(_))
    ));
    assert!(matches!(
        live.core.upsert_local_alias(OWNER, ALIAS).await,
        Err(CoreApiError::Conflict(_))
    ));
    let blob = live.mailbox.get_account_blob(OWNER).unwrap().unwrap();
    let mut stale: serde_json::Value = serde_json::from_str(&blob).unwrap();
    stale["address"] = ALIAS.into();
    live.mailbox
        .insert_account(ALIAS, &stale.to_string())
        .unwrap();
    {
        use base64::Engine;
        let mut conn = kevy_client::Connection::connect(STORE).unwrap();
        let (_, secret) =
            mailrs_auth_guard::app_passwords::create(&mut conn, ALIAS, "legacy device", 1)
                .unwrap()
                .unwrap();
        let auth = base64::engine::general_purpose::STANDARD.encode(format!("{ALIAS}:{secret}"));
        let reply = live
            .http
            .request(
                reqwest::Method::from_bytes(b"PROPFIND").unwrap(),
                format!("{}/dav/", live.base),
            )
            .header("authorization", format!("Basic {auth}"))
            .send()
            .await
            .unwrap();
        assert_eq!(reply.status(), 401);
    }
    for address in [ALIAS, "Staff@example.test"] {
        let response = live
            .http
            .post(format!("{}/api/auth/login", live.base))
            .json(&serde_json::json!({"address": address, "password": PASSWORD}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 401);
        assert!(matches!(
            live.core.get_account_with_hash(address).await,
            Err(CoreApiError::Forbidden)
        ));
    }
    live.core
        .upsert_local_alias("@example.test", OWNER)
        .await
        .unwrap();
    let token = live.login(OWNER, PASSWORD).await;
    assert_eq!(
        live.call(reqwest::Method::GET, "/api/auth/me", &token, None)
            .await
            .0,
        200
    );
    // An imported routing record may have been written outside the admin API.
    live.mailbox
        .upsert_alias(OWNER, "another@example.test")
        .unwrap();
    assert_eq!(
        live.call(reqwest::Method::GET, "/api/auth/me", &token, None)
            .await
            .0,
        401
    );
}
