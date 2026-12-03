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
        // Exercise a new incarnation after the normal delete-and-purge path.
        std::env::set_var("MAILRS_DELETED_ACCOUNT_DAYS", "0");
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
    let revision = || op(Method::GET, override_path.clone(), None);
    let initial = revision().await.1["revision"].clone();
    let edits = serde_json::json!({"revision":initial, "overrides":[{"permission":"mail.read","granted":true}]});
    assert_eq!(call(Method::GET, override_path.clone(), None).await.0, 401);
    assert_eq!(
        op(Method::PUT, override_path.clone(), Some(edits.clone()))
            .await
            .0,
        204
    );
    let current = revision().await.1;
    assert_ne!(current["revision"], initial);
    assert_eq!(current["overrides"], edits["overrides"]);
    assert_eq!(
        op(Method::PUT, override_path.clone(), Some(edits.clone()))
            .await
            .0,
        409
    );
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
            Some(serde_json::json!({"revision":current["revision"], "overrides":[{"permission":"admin.accounts","granted":true}]}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        op(
            Method::PUT,
            override_path.clone(),
            Some(serde_json::json!({"revision":current["revision"], "overrides":[{"permission":"mail.read","granted":false},{"permission":"mail.send","granted":false}]}))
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
            Some(serde_json::json!({"revision":revision().await.1["revision"], "overrides":[]}))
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
    for (action, count) in [("overrides.update.requested", 4), ("overrides.update", 3)] {
        let facts = live.audit_facts(action);
        assert_eq!(
            facts.len(),
            count,
            "each accepted write must record {action}"
        );
        assert!(
            facts
                .iter()
                .all(|e| e["target"] == id && e["actor"] == operator.id)
        );
    }

    // A newly created account at the same address starts with the very
    // same default policy. The original form still belongs to the old ID.
    live.core
        .remove_account_by(ADMIN, &operator.id)
        .await
        .unwrap();
    live.add_account(ADMIN, "new-password").await;
    live.core.ensure_account_identity(ADMIN).await.unwrap();
    let fresh = revision().await.1;
    assert_ne!(fresh["revision"], initial);
    assert_eq!(
        op(Method::PUT, override_path.clone(), Some(edits)).await.0,
        409
    );
    assert_eq!(revision().await.1, fresh);

    let competing = |granted| {
        serde_json::json!({
            "revision":fresh["revision"],
            "overrides":[{"permission":"mail.send","granted":granted}]
        })
    };
    let allow = competing(true);
    let deny = competing(false);
    let (first, second) = tokio::join!(
        op(Method::PUT, override_path.clone(), Some(allow.clone())),
        op(Method::PUT, override_path.clone(), Some(deny.clone())),
    );
    let winner = match (first.0, second.0) {
        (204, 409) => allow,
        (409, 204) => deny,
        statuses => panic!("expected one committed edit and one conflict: {statuses:?}"),
    };
    assert_eq!(revision().await.1["overrides"], winner["overrides"]);
}
