//! Change a signed-in mailbox's effective access through an independent operator.
mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;
use reqwest::Method;
const ADMIN: &str = "user@example.test";

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn explicit_mailbox_decisions_apply_to_existing_sessions() {
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    // SAFETY: single test in this process, before the servers start.
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
    }
    let live = live::start(&url).await;
    live.core.add_domain("example.test").await.unwrap();
    live.add_account(ADMIN, "pw").await;
    let admin = live.login(ADMIN, "pw").await;
    let operator = operator::operator(&live, &url).await;
    let call = |method, path: String, body| {
        let (live, admin) = (&live, &admin);
        async move { live.call(method, &path, admin, body).await }
    };
    let op = |method, path: String, body| {
        let (live, operator) = (&live, &operator);
        async move { operator.call(live, method, &path, body).await }
    };
    let override_path = format!("/api/admin/accounts/{ADMIN}/overrides");
    live.core.ensure_account_identity(ADMIN).await.unwrap();
    let edits = serde_json::json!({"overrides":[{"permission":"mail.read","granted":true}]});
    assert_eq!(call(Method::GET, override_path.clone(), None).await.0, 401);
    assert_eq!(
        op(Method::PUT, override_path.clone(), Some(edits.clone()))
            .await
            .0,
        204
    );
    assert_eq!(op(Method::GET, override_path.clone(), None).await.1, edits);
    assert!(
        live.core
            .effective_permissions(ADMIN)
            .await
            .unwrap()
            .permissions
            .contains(&"mail.read".into())
    );
    assert_eq!(
        op(
            Method::PUT,
            override_path.clone(),
            Some(serde_json::json!({"overrides":[{"permission":"admin.accounts","granted":true}]}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        op(
            Method::PUT,
            override_path.clone(),
            Some(serde_json::json!({"overrides":[{"permission":"mail.read","granted":false},{"permission":"mail.send","granted":false}]}))
        )
        .await
        .0,
        204
    );
    assert!(
        !live
            .core
            .effective_permissions(ADMIN)
            .await
            .unwrap()
            .permissions
            .contains(&"mail.read".into())
    );
    assert_eq!(
        call(Method::GET, "/api/conversations".into(), None).await.0,
        403
    );
    assert_eq!(
        call(
            Method::POST,
            "/api/mail/send".into(),
            Some(serde_json::json!({}))
        )
        .await
        .0,
        403
    );
    assert!(
        !live
            .core
            .effective_permissions(ADMIN)
            .await
            .unwrap()
            .may_send_as(ADMIN)
    );
    assert_eq!(
        op(
            Method::PUT,
            override_path.clone(),
            Some(serde_json::json!({"overrides":[]}))
        )
        .await
        .0,
        204
    );

    assert_eq!(
        call(Method::GET, "/api/conversations".into(), None).await.0,
        200
    );
    assert!(
        live.core
            .effective_permissions(ADMIN)
            .await
            .unwrap()
            .may_send_as(ADMIN)
    );

    let id = live
        .core
        .login_principal(ADMIN)
        .await
        .unwrap()
        .identity
        .unwrap()
        .principal_id
        .0
        .to_string();
    for action in ["overrides.update.requested", "overrides.update"] {
        let facts = live.audit_facts(action);
        assert_eq!(facts.len(), 3, "each accepted write must record {action}");
        assert!(
            facts
                .iter()
                .all(|e| e["target"] == id && e["actor"] == operator.id)
        );
    }
}
