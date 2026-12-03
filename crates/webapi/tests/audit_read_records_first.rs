//! Reading someone else's mail through the audit routes and the audit MCP
//! tools leaves its audit row by the time the mail comes back.

mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;

use reqwest::Method;

const ADMIN: &str = "admin@example.test";
const ALICE: &str = "alice@example.test";
const TID: &str = "t-1@partner.example";

fn rows(kv: &mut kevy_client::Connection) -> Vec<serde_json::Value> {
    kv.lrange(mailrs_core_sidestate::keys::admin::AUDIT_LOG, 0, -1)
        .expect("audit log")
        .iter()
        .map(|r| serde_json::from_slice(r).expect("row"))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_audit_read_is_recorded_before_it_answers() {
    // SAFETY: the only test in this binary, before anything reads kevy
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    let maildir = tempfile::tempdir().unwrap();
    unsafe {
        std::env::set_var("MAILRS_MAILDIR", maildir.path());
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
    }
    let live = live::start(&url).await;
    let (operator, mut authenticator) = operator::operator_with_key(&live, &url).await;
    live.add_account(ADMIN, "pw").await;
    live.add_account(ALICE, "pw").await;
    live.grant(ADMIN, "admin.accounts").await;
    // the audit reads are for a super administrator
    live.make_super(ADMIN);
    let admin = live.login(ADMIN, "pw").await;
    live.confirm(&admin, "pw").await;
    live.mailbox.ensure_thread_table();
    live.mailbox
        .record_message_arrival(&mailrs_mailbox_kevy::MessageArrival {
            category: "inbox",
            is_own: false,
            latest_date: 1_786_000_000,
            latest_preview: "private body fragment",
            senders_csv: "Friend <friend@partner.example>",
            subject: "hello",
            thread_id: TID,
            unread: true,
            user: ALICE,
        })
        .expect("arrival");
    const RAW: &[u8] = b"From: friend@partner.example\r\nTo: alice@example.test\r\nSubject: hello\r\n\r\nprivate body fragment\r\n";
    let folder = maildir.path().join("example.test/alice/new");
    std::fs::create_dir_all(&folder).unwrap();
    let blob = "1793000000.M1P1.host";
    std::fs::write(folder.join(blob), RAW).unwrap();
    let message_id = "m-1@partner.example";
    let row = serde_json::json!({"uid":1,"sender":"friend@partner.example","recipients":ALICE,"subject":"hello","internal_date":1786000000,"date":1786000000,"message_id":message_id,"in_reply_to":"","thread_id":TID,"flags":0,"size":RAW.len(),"modseq":1});
    live.mailbox
        .upsert_user_message(
            ALICE,
            TID,
            message_id,
            1786000000,
            row.to_string().as_bytes(),
            &mailrs_mailbox_kevy::UserMessageFacts {
                blob_ref: blob,
                uid: 1,
                flags: 0,
                modseq: 1,
            },
        )
        .unwrap();
    live.mailbox.register_uid(ALICE, 1, message_id).unwrap();
    let mut kv = kevy_client::Connection::connect(&url).expect("kevy");
    assert!(
        rows(&mut kv)
            .iter()
            .all(|r| !r["action"].as_str().unwrap_or("").starts_with("audit."))
    );

    let mailbox = live
        .core
        .ensure_account_identity(ALICE)
        .await
        .unwrap()
        .mailbox_id
        .0
        .to_string();
    let (status, directory) = operator
        .call(&live, Method::GET, "/api/admin/audit/accounts", None)
        .await;
    assert_eq!(status, 200);
    assert!(
        directory["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|account| account["address"] == ALICE)
    );
    assert!(
        rows(&mut kv)
            .iter()
            .any(|r| r["action"] == "audit.list_accounts" && r["actor"] == operator.id)
    );
    let (status, listed) = operator
        .call(
            &live,
            Method::GET,
            "/api/admin/audit/conversations?user=alice%40example.test",
            None,
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(listed["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(listed["items"][0]["snippet"], "");
    assert!(!listed.to_string().contains("private body fragment"));
    let (status, detail) = operator
        .call(
            &live,
            Method::GET,
            &format!("/api/admin/audit/conversations/{TID}?user=alice%40example.test"),
            None,
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(detail["thread_id"], TID);
    assert_eq!(detail["snippet"], "");
    assert!(!detail.to_string().contains("private body fragment"));
    for (action, detail) in [
        ("audit.list_conversations", "via web"),
        ("audit.read_thread_metadata", TID),
    ] {
        assert!(rows(&mut kv).iter().any(|r| r["action"] == action
            && r["actor"] == operator.id
            && r["target"] == mailbox
            && r["detail"] == detail));
    }

    let content = format!("/api/admin/audit/conversations/{TID}/messages?user={ALICE}");
    assert_eq!(live.call(Method::GET, &content, &admin, None).await.0, 401);
    assert_eq!(
        operator.call(&live, Method::GET, &content, None).await.0,
        403
    );
    let issue = "/api/management/audit-access";
    let request = serde_json::json!({"user": ALICE,"resource":{"thread":TID},"reason":"delivery investigation"});
    assert_eq!(
        operator
            .call(
                &live,
                Method::POST,
                issue,
                Some(serde_json::json!({"user":ALICE,"resource":{"thread":TID},"reason":"  "}))
            )
            .await
            .0,
        422
    );
    let (status, grant) = operator
        .call(&live, Method::POST, issue, Some(request.clone()))
        .await;
    assert_eq!(status, 201, "{grant}");
    let id = grant["id"].as_str().unwrap();
    let read = |path: &str| {
        operator
            .request(&live, Method::GET, path)
            .header("x-mailrs-audit-grant", id)
            .send()
    };
    let body = read(&content)
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert!(
        body["items"][0]["text_body"]
            .as_str()
            .unwrap()
            .contains("private body fragment")
    );
    assert_eq!(
        read(&content.replace(TID, "another-thread"))
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        read(&content.replace(ALICE, ADMIN)).await.unwrap().status(),
        403
    );
    assert_eq!(
        read(&format!("/api/admin/audit/messages/1/raw?user={ALICE}"))
            .await
            .unwrap()
            .status(),
        403
    );
    assert!(rows(&mut kv).iter().any(|r| {
        r["actor"] == operator.id
            && r["action"] == "audit.read_thread"
            && r["target"] == mailbox
            && r["detail"]
                .as_str()
                .unwrap_or("")
                .contains("delivery investigation")
    }));
    assert_eq!(
        operator
            .call(&live, Method::DELETE, &format!("{issue}/{id}"), None)
            .await
            .0,
        204
    );
    assert_eq!(read(&content).await.unwrap().status(), 403);

    let second = management::sign_in(&live, &mut authenticator, operator::ORIGIN, "operator").await;
    let second_cookie = management::cookie(&second, "__Host-mailrs_admin");
    let raw_req =
        serde_json::json!({"user":ALICE,"resource":{"raw":1},"reason":"check transport headers"});
    let (status, raw) = operator
        .call(&live, Method::POST, issue, Some(raw_req))
        .await;
    assert_eq!(status, 201);
    let raw_path = format!("/api/admin/audit/messages/1/raw?user={ALICE}");
    let raw_id = raw["id"].as_str().unwrap();
    let other = live
        .http
        .get(format!("{}{raw_path}", live.base))
        .header("cookie", second_cookie)
        .header("x-mailrs-audit-grant", raw_id)
        .send()
        .await
        .unwrap();
    assert_eq!(
        other.status(),
        403,
        "a second session of the same operator cannot borrow a grant"
    );
    let get_raw = || {
        operator
            .request(&live, Method::GET, &raw_path)
            .header("x-mailrs-audit-grant", raw_id)
            .send()
    };
    let response = get_raw().await.unwrap().error_for_status().unwrap();
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.bytes().await.unwrap().as_ref(), RAW);
    assert_eq!(
        operator
            .request(&live, Method::GET, &content)
            .header("x-mailrs-audit-grant", raw_id)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        operator
            .call(&live, Method::DELETE, &format!("{issue}/{raw_id}"), None)
            .await
            .0,
        204
    );
    assert_eq!(get_raw().await.unwrap().status(), 403);

    let mut mcp = live.mcp(&admin).await;
    for tool in ["audit_read_thread", "audit_list_conversations"] {
        assert!(
            mcp.tool(
                tool,
                serde_json::json!({"target_user":ALICE,"thread_id":TID})
            )
            .await
            .is_err()
        );
    }
    let rpc = |tool: &str, args: serde_json::Value| {
        operator.request(&live, Method::POST,"/api/management/mcp")
        .header("accept","application/json, text/event-stream")
        .header("mcp-protocol-version","2025-03-26")
        .json(&serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":tool,"arguments":args}}))
    };
    let response = rpc(
        "audit_list_conversations",
        serde_json::json!({"target_user":ALICE}),
    )
    .send()
    .await
    .unwrap();
    let status = response.status();
    let payload = response.text().await.unwrap();
    assert_eq!(status, 200, "{payload}");
    let message: serde_json::Value = serde_json::from_str(&payload).unwrap();
    let listed: serde_json::Value = serde_json::from_str(
        message["result"]["content"][0]["text"]
            .as_str()
            .expect(&payload),
    )
    .unwrap();
    assert_eq!(listed["items"][0]["snippet"], "");
    let args = serde_json::json!({"target_user":ALICE,"thread_id":TID});
    let denied = rpc("audit_read_thread", args.clone())
        .header("x-mailrs-audit-grant", id)
        .send()
        .await
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert!(denied.get("error").is_some(), "{denied}");
    let (_, fresh) = operator
        .call(&live, Method::POST, issue, Some(request))
        .await;
    let allowed = rpc("audit_read_thread", args)
        .header("x-mailrs-audit-grant", fresh["id"].as_str().unwrap())
        .send()
        .await
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert!(
        allowed["result"]["content"][0]["text"].is_string(),
        "{allowed}"
    );
    use sha2::{Digest, Sha256};
    let fresh_id = fresh["id"].as_str().unwrap();
    let cookie = operator
        .cookie
        .strip_prefix("__Host-mailrs_admin=")
        .unwrap();
    let stored = format!(
        "management:v3:audit-access:{}",
        hex::encode(Sha256::digest(format!("{cookie}.{fresh_id}").as_bytes()))
    );
    assert!(
        kv.expire(stored.as_bytes(), std::time::Duration::from_millis(1))
            .unwrap()
    );
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    assert_eq!(
        operator
            .request(&live, Method::GET, &content)
            .header("x-mailrs-audit-grant", fresh_id)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    let (status,before_fault)=operator.call(&live,Method::POST,issue,Some(serde_json::json!({"user":ALICE,"resource":{"thread":TID},"reason":"investigation"}))).await;
    assert_eq!(status, 201);
    let key = mailrs_core_sidestate::keys::admin::AUDIT_LOG;
    kv.set(key, b"unwritable-list").unwrap();
    let unavailable = operator
        .request(&live, Method::GET, &content)
        .header("x-mailrs-audit-grant", before_fault["id"].as_str().unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(unavailable.status(), 503);
    assert!(unavailable.bytes().await.unwrap().is_empty());
    for path in [
        "/api/admin/audit/accounts",
        "/api/admin/audit/conversations?user=alice%40example.test",
    ] {
        let (status, body) = operator.call(&live, Method::GET, path, None).await;
        assert_eq!(status, 503);
        assert!(body.is_null());
    }
}
