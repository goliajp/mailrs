//! The outbound queue and its suppressions, the audit log, the audit reads
//! of someone else's mailbox, sign-in events, per-user spam feedback and
//! anyone's sieve script all show other people's mail traffic, reading or
//! signing in. An administrator holding admin.* permissions used to read
//! them; only a super administrator may, over REST and over MCP alike. The
//! rest of the admin surface still answers an administrator.

mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;

use reqwest::Method;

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
    let (_store, store) = mailrs_test_docker::kevy::kevy_server().await;
    // SAFETY: the only test in this binary, before anything reads kevy
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &store);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
    }
    let live = live::start(&store).await;
    live.add_account(ADMIN, "pw").await;
    live.add_account(SUPER, "pw").await;
    for p in ["admin.queue", "admin.accounts", "admin.domains"] {
        live.grant(ADMIN, p).await;
    }
    live.make_super(SUPER);
    let admin = live.login(ADMIN, "pw").await;
    let root = live.login(SUPER, "pw").await;

    for token in [&admin, &root] {
        let path = "/api/admin/accounts/admin%40example.test/sieve";
        for method in [Method::GET, Method::POST, Method::DELETE] {
            let body = (method == Method::POST).then(|| serde_json::json!({"script":"keep;"}));
            assert_eq!(live.call(method, path, token, body).await.0, 401);
        }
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

    for mailbox in [&admin, &root] {
        assert_eq!(
            live.call(Method::GET, "/api/admin/audit/accounts", mailbox, None)
                .await
                .0,
            401
        );
    }

    let (status, _) = live
        .call(Method::GET, "/api/admin/domains", &root, None)
        .await;
    assert_eq!(
        status, 401,
        "mailbox super administrator cannot enter the V3 domain API"
    );
    let (status, _) = live
        .call(Method::GET, "/api/admin/accounts", &admin, None)
        .await;
    assert_eq!(status, 401, "directory requires a named administrator");

    let mut as_admin = live.mcp(&admin).await;
    for tool in TOOLS {
        assert!(
            as_admin.tool(tool, serde_json::json!({})).await.is_err(),
            "{tool} for an administrator"
        );
    }
    let mut as_root = live.mcp(&root).await;
    let mut db = kevy_client::Connection::connect(&store).unwrap();
    mailrs_core_sidestate::families::audit::append(&mut db, SUPER, "test.audit", SUPER, "", 1)
        .unwrap();
    use mailrs_core_sidestate::families::outbound::{PENDING_IDX, job_key};
    let job = br#"{"sender":"sender@example.test","message_data_b64":"private","future_payload":"private","last_error":{"body":"private"}}"#;
    db.hset(job_key("889").as_bytes(), &[(b"blob" as &[u8], &job[..])])
        .unwrap();
    db.lpush(PENDING_IDX, &[b"889"]).unwrap();
    let operator = operator::operator(&live, &store).await;
    let expected = serde_json::json!({"items":[{"id":"889","sender":"sender@example.test","status":"pending"}]});
    assert_eq!(
        operator
            .mcp_tool(&live, "list_admin_queue", serde_json::json!({}))
            .await
            .unwrap(),
        expected
    );
    let latest = operator
        .mcp_tool(&live, "get_audit_log", serde_json::json!({"limit":1}))
        .await
        .unwrap();
    assert_eq!(latest["entries"].as_array().unwrap().len(), 1);
    let empty = operator
        .mcp_tool(&live, "get_audit_log", serde_json::json!({"limit":0}))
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
    use mailrs_core_sidestate::families::outbound::{FAILED_SET, SCHEDULED_IDX, pause};
    db.sadd(FAILED_SET, &[b"995"]).unwrap();
    db.zadd(SCHEDULED_IDX, &[(2000.0, b"996".as_slice())])
        .unwrap();
    pause::pause(&mut db, ADMIN, "mail held", 1000).unwrap();
    let empty = serde_json::json!({});
    let release = serde_json::json!({"address": ADMIN,"held":"discard"});
    for (name, args) in [
        ("list_admin_queue", &empty),
        ("get_queue", &empty),
        ("get_audit_log", &empty),
        ("list_auth_events", &empty),
        ("retry_queue_message", &serde_json::json!({"id":"995"})),
        ("list_failed_outbound", &empty),
        ("list_scheduled_outbound", &empty),
        ("list_outbound_paused", &empty),
        ("resume_outbound_paused", &release),
    ] {
        assert!(as_root.tool(name, args.clone()).await.is_err(), "{name}");
    }
    for (name, items) in [
        ("list_failed_outbound", serde_json::json!(["995"])),
        (
            "list_scheduled_outbound",
            serde_json::json!([{"id":"996","scheduled_at":2000}]),
        ),
        (
            "list_outbound_paused",
            serde_json::json!([{"address":ADMIN,"reason":"mail held","since":1000,"held":0}]),
        ),
    ] {
        let body = operator.mcp_tool(&live, name, empty.clone()).await.unwrap();
        assert_eq!(body["items"], items);
    }
    assert_eq!(
        operator
            .mcp_tool(&live, "get_queue", empty.clone())
            .await
            .unwrap()["pending"],
        1
    );
    let events = operator
        .mcp_tool(
            &live,
            "list_auth_events",
            serde_json::json!({"account":SUPER,"channel":"web"}),
        )
        .await
        .unwrap();
    assert!(
        events["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["account"] == SUPER),
        "{events}"
    );
    assert!(
        operator
            .mcp_tool(
                &live,
                "list_auth_events",
                serde_json::json!({"source":"not-an-ip"})
            )
            .await
            .is_err()
    );
    let retry = |id: &str| serde_json::json!({"id":id});
    let terminal = operator
        .mcp_tool(&live, "retry_queue_message", retry("995"))
        .await
        .unwrap();
    assert_eq!(terminal["ok"], false);
    assert!(db.smembers(FAILED_SET).unwrap().contains(&b"995".to_vec()));
    db.hset(
        job_key("993").as_bytes(),
        &[
            (b"state" as &[u8], b"pending" as &[u8]),
            (b"blob", br#"{"id":993,"attempts":1}"#),
        ],
    )
    .unwrap();
    db.zadd(
        mailrs_core_sidestate::families::outbound::RETRY_IDX,
        &[(2000.0, b"993".as_slice())],
    )
    .unwrap();
    let released = operator
        .mcp_tool(&live, "retry_queue_message", retry("993"))
        .await
        .unwrap();
    assert_eq!(
        released,
        serde_json::json!({"ok":true,"id":"993","requeued":"pending"})
    );
    assert_eq!(
        operator
            .mcp_tool(&live, "retry_queue_message", retry("993"))
            .await
            .unwrap()["ok"],
        false
    );
    assert_eq!(db.llen(PENDING_IDX).unwrap(), 2);
    operator
        .mcp_tool(&live, "resume_outbound_paused", release.clone())
        .await
        .unwrap();
    assert!(!pause::is_paused(&mut db, ADMIN).unwrap());
    assert!(
        operator
            .mcp_tool(&live, "resume_outbound_paused", release)
            .await
            .is_err()
    );
}
