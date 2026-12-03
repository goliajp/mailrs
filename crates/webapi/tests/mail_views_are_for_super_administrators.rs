//! The outbound queue and its suppressions, the audit log, the audit reads
//! of someone else's mailbox, sign-in events, per-user spam feedback and
//! anyone's sieve script all show other people's mail traffic, reading or
//! signing in. An administrator holding admin.* permissions used to read
//! them; only a super administrator may, over REST and over MCP alike. The
//! rest of the admin surface still answers an administrator.

mod live;

use reqwest::Method;

const KEVY: &str = "mem://webapi-mail-views-are-for-super-administrators";
const ADMIN: &str = "admin@example.test";
const SUPER: &str = "root@example.test";
const TOOLS: [&str; 5] = [
    "get_audit_log",
    "list_admin_queue",
    "list_failed_outbound",
    "list_scheduled_outbound",
    "list_auth_events",
];

#[tokio::test]
async fn only_a_super_administrator_sees_other_peoples_mail() {
    // SAFETY: the only test in this binary, before anything reads kevy
    unsafe { std::env::set_var("MAILRS_KEVY_URL", KEVY) };
    let live = live::start(KEVY).await;
    live.add_account(ADMIN, "pw").await;
    live.add_account(SUPER, "pw").await;
    for p in ["admin.queue", "admin.accounts", "admin.domains"] {
        live.grant(ADMIN, p).await;
    }
    live.make_super(SUPER);
    let admin = live.login(ADMIN, "pw").await;
    let root = live.login(SUPER, "pw").await;

    for path in ["/api/admin/accounts/admin%40example.test/sieve"] {
        let (status, _) = live.call(Method::GET, path, &admin, None).await;
        assert_eq!(status, 403, "{path} for an administrator");
        let (status, body) = live.call(Method::GET, path, &root, None).await;
        assert_ne!(status, 403, "{path} for a super administrator: {body}");
    }

    for token in [&admin, &root] {
        for method in [Method::GET, Method::DELETE] {
            assert_eq!(
                live.call(method, "/api/admin/suppressions", token, None)
                    .await
                    .0,
                401
            );
        }
        assert_eq!(
            live.call(Method::GET, "/api/admin/spam-feedback-stats", token, None)
                .await
                .0,
            401
        );
    }

    // the audit reads also want a recent confirmation, asked only once the
    // caller is let in: a super administrator is asked, an administrator is
    // refused before the question
    let (status, body) = live
        .call(Method::GET, "/api/admin/audit/accounts", &admin, None)
        .await;
    assert_eq!(status, 403);
    assert_ne!(
        body["error"], "confirm_required",
        "the administrator got past the gate"
    );
    let (status, body) = live
        .call(Method::GET, "/api/admin/audit/accounts", &root, None)
        .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (403, Some("confirm_required"))
    );

    // nor may an administrator change someone's sieve script
    let sieve = "/api/admin/accounts/admin%40example.test/sieve";
    live.confirm(&admin, "pw").await;
    let script = serde_json::json!({ "script": "keep;" });
    let (status, _) = live.call(Method::POST, sieve, &admin, Some(script)).await;
    assert_eq!(status, 403, "writing a sieve script");
    let (status, _) = live.call(Method::DELETE, sieve, &admin, None).await;
    assert_eq!(status, 403, "deleting a sieve script");

    let (status, _) = live
        .call(Method::GET, "/api/admin/domains", &root, None)
        .await;
    assert_eq!(
        status, 401,
        "mailbox super administrator cannot enter the V3 domain API"
    );
    let (status, body) = live
        .call(Method::GET, "/api/admin/accounts", &admin, None)
        .await;
    assert_eq!(status, 200, "the rest of the admin surface: {body}");

    let mut as_admin = live.mcp(&admin).await;
    for tool in TOOLS {
        assert!(
            as_admin.tool(tool, serde_json::json!({})).await.is_err(),
            "{tool} for an administrator"
        );
    }
    let mut as_root = live.mcp(&root).await;
    let mut db = kevy_client::Connection::connect(KEVY).unwrap();
    mailrs_core_sidestate::families::audit::append(&mut db, SUPER, "test.audit", SUPER, "", 1)
        .unwrap();
    use mailrs_core_sidestate::families::outbound::{PENDING_IDX, job_key};
    let job = br#"{"sender":"sender@example.test","message_data_b64":"private","future_payload":"private","last_error":{"body":"private"}}"#;
    db.hset(job_key("889").as_bytes(), &[(b"blob" as &[u8], &job[..])])
        .unwrap();
    db.lpush(PENDING_IDX, &[b"889"]).unwrap();
    let expected = serde_json::json!({"items":[{"id":"889","sender":"sender@example.test","status":"pending"}]});
    assert_eq!(
        as_root
            .tool("list_admin_queue", serde_json::json!({}))
            .await
            .unwrap(),
        expected
    );
    let latest = as_root
        .tool("get_audit_log", serde_json::json!({"limit":1}))
        .await
        .unwrap();
    assert_eq!(latest["entries"].as_array().unwrap().len(), 1);
    let empty = as_root
        .tool("get_audit_log", serde_json::json!({"limit":0}))
        .await
        .unwrap();
    assert_eq!(empty["entries"], serde_json::json!([]));
    for credential in [&admin, &root] {
        for route in [
            "/api/admin/queues",
            "/api/admin/audit-log",
            "/api/admin/audit-log/export",
            "/api/admin/auth-events",
        ] {
            assert_eq!(live.call(Method::GET, route, credential, None).await.0, 401);
        }
    }
    for tool in [
        "get_audit_log",
        "list_admin_queue",
        "list_failed_outbound",
        "list_scheduled_outbound",
    ] {
        let answer = as_root.tool(tool, serde_json::json!({})).await;
        assert!(
            answer.is_ok(),
            "{tool} for a super administrator: {answer:?}"
        );
    }
}
