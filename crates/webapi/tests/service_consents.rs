//! REST consents belong to one mailbox generation and one active service.
#[path = "service_consents/expiry.rs"]
mod expiry;
mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;
use kevy_client::Connection;
use mailrs_core_sidestate::installation::{self, administrators::current_owner, services};
use reqwest::Method;
use serde_json::json;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_confirmed_owner_can_grant_mailbox_actions_to_an_active_service() {
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    let maildir = tempfile::tempdir().unwrap();
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
        std::env::set_var("MAILRS_MAILDIR", maildir.path());
    }
    let live = live::start(&url).await;
    let mut db = Connection::connect(&url).unwrap();
    installation::initialize(&mut db, "operator").unwrap();
    let admin = current_owner(&mut db).unwrap();
    let service = uuid::Uuid::new_v4().to_string();
    services::create(&mut db, &admin, &service, "Mail helper").unwrap();
    let address = "owner@example.test";
    live.add_account(address, "pw").await;
    live.add_account("other@example.test", "pw").await;
    let owner = live.login(address, "pw").await;
    let other = live.login("other@example.test", "pw").await;
    let path = "/api/auth/service-grants";
    let item = format!("{path}/{}", uuid::Uuid::new_v4());
    let spec = json!({"service_id":service,"expires_at":chrono::Utc::now().timestamp()+600,"actions":["list_conversations", "read_conversation", "send_mail"]});
    assert_eq!(
        live.call(Method::PUT, &item, &owner, Some(spec.clone()))
            .await
            .0,
        403
    );
    live.confirm(&owner, "pw").await;
    let (_, key) = live
        .call(
            Method::POST,
            "/api/agent/keys",
            &owner,
            Some(json!({"name":"agent","scopes":["admin"]})),
        )
        .await;
    for (method, url) in [
        (Method::GET, path),
        (Method::PUT, &item),
        (Method::DELETE, &item),
    ] {
        assert_eq!(
            live.call(
                method,
                url,
                key["secret"].as_str().unwrap(),
                Some(spec.clone())
            )
            .await
            .0,
            403
        );
    }
    for expected in [201, 200] {
        let (status, reply) = live
            .call(Method::PUT, &item, &owner, Some(spec.clone()))
            .await;
        assert_eq!(status, expected, "{reply}");
        assert_eq!(reply["service_id"], service);
    }
    assert_eq!(
        live.call(Method::GET, path, &other, None).await.1["items"],
        json!([])
    );
    assert_eq!(live.call(Method::DELETE, &item, &other, None).await.0, 404);
    let endpoint = format!("{item}/credential");
    let (status, first) = live
        .call(Method::POST, &endpoint, &owner, Some(json!({})))
        .await;
    assert_eq!(status, 200);
    let first_key = first["secret"].as_str().unwrap();
    let list = "/api/conversations";
    assert_eq!(live.call(Method::GET, list, first_key, None).await.0, 200);
    assert_eq!(
        live.call(Method::GET, "/api/auth/me", first_key, None)
            .await
            .0,
        403
    );
    assert_eq!(
        live.call(
            Method::GET,
            "/api/conversations/categories",
            first_key,
            None
        )
        .await
        .0,
        403
    );
    assert_eq!(
        live.call(Method::POST, &endpoint, &owner, Some(json!({})))
            .await
            .0,
        409
    );
    let rotate = || {
        live.call(
            Method::POST,
            &endpoint,
            &owner,
            Some(json!({"previous_credential_id":first["credential_id"]})),
        )
    };
    let (left, right) = tokio::join!(rotate(), rotate());
    let (second, loser) = if left.0 == 200 {
        (left, right)
    } else {
        (right, left)
    };
    assert_eq!(second.0, 200);
    assert_eq!(loser.0, 409);
    let second = second.1;
    let second_key = second["secret"].as_str().unwrap();
    assert_eq!(live.call(Method::GET, list, first_key, None).await.0, 401);
    assert_eq!(live.call(Method::GET, list, second_key, None).await.0, 200);
    let compose = "/api/mail/send";
    for refused in [
        json!({"draft_id":1}),
        json!({"forward_message_id":"private"}),
        json!({"from":"other@example.test"}),
    ] {
        assert_eq!(
            live.call(Method::POST, compose, second_key, Some(refused))
                .await
                .0,
            403
        );
    }
    let (status,sent)=live.call(Method::POST,compose,second_key,Some(json!({"from":"Mail helper <owner@example.test>","to":["other@example.test"],"subject":"consented mail","body":"one"}))).await;
    assert_eq!(status, 200, "{sent}");
    let (_, rows) = live.call(Method::GET, list, second_key, None).await;
    let thread = rows[0]["thread_id"].as_str().unwrap();
    assert_eq!(
        live.call(Method::GET, &format!("{list}/{thread}"), second_key, None)
            .await
            .0,
        200
    );
    let alias = "ada@example.test";
    let alias_grant = format!("{path}/{}", uuid::Uuid::new_v4());
    let mut aliases = spec.clone();
    aliases["send_as"] = json!([alias]);
    assert_eq!(
        live.call(Method::PUT, &alias_grant, &owner, Some(aliases.clone()))
            .await
            .0,
        403
    );
    let grants = mailrs_core_api::method::admin::SendAsList {
        send_as: vec![alias.into(), "additional@example.test".into()],
    };
    live.core.set_send_as(address, &grants).await.unwrap();
    let compose_from = |from: &str| json!({"from":from,"to":["other@example.test"],"subject":"mailbox service sender","body":"delivery"});
    let ada = compose_from("Ada <ada@example.test>");
    assert_eq!(
        live.call(Method::POST, compose, second_key, Some(ada.clone()))
            .await
            .0,
        403
    );
    let no_send = json!({"service_id":service, "actions":["list_conversations"], "send_as":[alias], "expires_at":spec["expires_at"]});
    assert_eq!(
        live.call(Method::PUT, &alias_grant, &owner, Some(no_send))
            .await
            .0,
        422
    );
    let (code, granted) = live
        .call(Method::PUT, &alias_grant, &owner, Some(aliases.clone()))
        .await;
    assert_eq!(code, 201, "{granted}");
    assert_eq!(granted["send_as"], json!([alias]));
    aliases["send_as"] = json!(["additional@example.test"]);
    assert_eq!(
        live.call(Method::PUT, &alias_grant, &owner, Some(aliases))
            .await
            .0,
        409
    );
    let (code, issued) = live
        .call(
            Method::POST,
            &format!("{alias_grant}/credential"),
            &owner,
            Some(json!({})),
        )
        .await;
    assert_eq!(code, 200);
    let key = issued["secret"].as_str().unwrap();
    assert_eq!(
        live.call(
            Method::POST,
            compose,
            key,
            Some(compose_from("additional@example.test"))
        )
        .await
        .0,
        403
    );
    let response = live
        .http
        .post(format!("{}{compose}", live.base))
        .bearer_auth(key)
        .json(&ada)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let request_id = response.headers()["x-request-id"]
        .to_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        uuid::Uuid::parse_str(&request_id)
            .unwrap()
            .get_version_num(),
        4
    );
    let receipt: serde_json::Value = response.json().await.unwrap();
    let facts = live.audit_facts("mail.send.service");
    let mut matching = facts
        .iter()
        .filter(|f| f["target"] == receipt["message_id"]);
    let fact = matching
        .next()
        .expect("service send audit for this message");
    assert!(matching.next().is_none(), "duplicate service send audit");
    assert_eq!(fact["actor"], service);
    let detail: serde_json::Value = serde_json::from_str(fact["detail"].as_str().unwrap()).unwrap();
    assert_eq!(detail["request_id"], request_id);
    assert_eq!(detail["from"], "Ada <ada@example.test>");
    assert_eq!(detail["credential_id"], issued["credential_id"]);
    assert_eq!(detail["grant_id"], granted["id"]);
    assert_eq!(detail["mailbox_id"], granted["owner"]["mailbox_id"]);
    live.core
        .set_send_as(address, &Default::default())
        .await
        .unwrap();
    assert_eq!(
        live.call(Method::POST, compose, key, Some(ada.clone()))
            .await
            .0,
        403
    );
    assert_eq!(
        live.call(Method::DELETE, &alias_grant, &owner, None)
            .await
            .0,
        204
    );
    // Reinstating the mailbox's sender permission cannot revive the revoked service credential.
    live.core.set_send_as(address, &grants).await.unwrap();
    assert_eq!(
        live.call(Method::POST, compose, key, Some(ada)).await.0,
        401
    );
    let mut changed = spec.clone();
    changed["actions"] = json!(["send_mail"]);
    assert_eq!(
        live.call(Method::PUT, &item, &owner, Some(changed)).await.0,
        409
    );
    assert_eq!(live.call(Method::DELETE, &item, &owner, None).await.0, 204);
    assert_eq!(live.call(Method::DELETE, &item, &owner, None).await.0, 204);
    assert_eq!(
        live.call(Method::PUT, &item, &owner, Some(spec.clone()))
            .await
            .0,
        409
    );
    assert_eq!(live.call(Method::GET, list, second_key, None).await.0, 401);
    let narrow = format!("{path}/{}", uuid::Uuid::new_v4());
    let mut read_spec = spec.clone();
    read_spec["actions"] = json!(["list_conversations"]);
    assert_eq!(
        live.call(Method::PUT, &narrow, &owner, Some(read_spec.clone()))
            .await
            .0,
        201
    );
    let (status, narrow_key) = live
        .call(
            Method::POST,
            &format!("{narrow}/credential"),
            &owner,
            Some(json!({})),
        )
        .await;
    assert_eq!(status, 200);
    let narrow_key = narrow_key["secret"].as_str().unwrap();
    let (status, summary) = live.call(Method::GET, list, narrow_key, None).await;
    assert_eq!(status, 200);
    assert_eq!(summary[0]["snippet"], "");
    assert_eq!(
        live.call(Method::POST, compose, narrow_key, Some(json!({})))
            .await
            .0,
        403
    );
    assert_eq!(
        live.call(Method::GET, &format!("{list}/{thread}"), narrow_key, None)
            .await
            .0,
        403
    );
    installation::login::after_restore(&mut db).unwrap();
    assert_eq!(live.call(Method::GET, list, narrow_key, None).await.0, 401);
    let active = format!("{path}/{}", uuid::Uuid::new_v4());
    assert_eq!(
        live.call(Method::PUT, &active, &owner, Some(read_spec))
            .await
            .0,
        201
    );
    let (status, active_key) = live
        .call(
            Method::POST,
            &format!("{active}/credential"),
            &owner,
            Some(json!({})),
        )
        .await;
    assert_eq!(status, 200);
    let active_key = active_key["secret"].as_str().unwrap();
    assert_eq!(live.call(Method::GET, list, active_key, None).await.0, 200);
    let operator = operator::operator(&live, &url).await;
    expiry::check(&live, &service, &operator).await;
    services::retire(&mut db, &admin, &service).unwrap();
    assert_eq!(live.call(Method::GET, list, active_key, None).await.0, 401);
    let next = format!("{path}/{}", uuid::Uuid::new_v4());
    assert_eq!(
        live.call(Method::PUT, &next, &owner, Some(spec)).await.0,
        404
    );
    let facts = db
        .lrange(mailrs_core_sidestate::keys::admin::AUDIT_LOG, 0, -1)
        .unwrap();
    let facts: Vec<serde_json::Value> = facts
        .iter()
        .map(|raw| serde_json::from_slice(raw).unwrap())
        .collect();
    for (action, count) in [
        ("service.consent", 7),
        ("service.consent.revoke", 2),
        ("service.credential.rotate", 8),
        ("mail.send.service", 2),
        ("service.consent.reset", 2),
    ] {
        assert_eq!(
            facts.iter().filter(|f| f["action"] == action).count(),
            count
        );
    }
}
