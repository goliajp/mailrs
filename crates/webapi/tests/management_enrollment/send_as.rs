use crate::live::Live;
use reqwest::Method;
use serde_json::{Value, json};

pub(super) async fn check(
    live: &Live,
    origin: &str,
    operator: &str,
    csrf: &str,
    delegate: &str,
    actor: &Value,
) {
    let mailbox = "messages@east.test";
    let alias = "ada@east.test";
    live.add_account(mailbox, "pw").await;
    let personal = live.login(mailbox, "pw").await;
    let created = live
        .http
        .post(format!("{}/api/admin/aliases", live.base))
        .header("origin", origin)
        .header("cookie", operator)
        .header("x-mailrs-admin-csrf", csrf)
        .json(&json!({"source_address":alias,"target_address":mailbox}))
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), 200);
    let effective = || live.call(Method::GET, "/api/auth/me", &personal, None);
    let (status, before) = effective().await;
    assert_eq!(status, 200);
    assert!(
        !before["send_as"]
            .as_array()
            .unwrap()
            .contains(&json!(alias))
    );
    let path = format!("/api/admin/accounts/{mailbox}/send-as");
    let call = |method, cookie: &str, proof: &str, grants: Option<Value>| {
        let req = live
            .http
            .request(method, format!("{}{path}", live.base))
            .header("cookie", cookie)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", proof);
        if let Some(list) = grants {
            req.json(&json!({"send_as":list}))
        } else {
            req
        }
        .send()
    };
    let read = || call(Method::GET, operator, "", None);
    assert_eq!(live.call(Method::GET, &path, &personal, None).await.0, 401);
    assert_eq!(
        call(Method::GET, delegate, "", None)
            .await
            .unwrap()
            .status(),
        403
    );
    for (session, proof, expected) in [
        (delegate, csrf, 403),
        (operator, "", 403),
        (operator, csrf, 204),
    ] {
        assert_eq!(
            call(Method::PUT, session, proof, Some(json!([alias, alias])))
                .await
                .unwrap()
                .status(),
            expected
        );
    }
    assert_eq!(
        call(Method::PUT, operator, csrf, Some(json!(["broken"])))
            .await
            .unwrap()
            .status(),
        400
    );
    assert_eq!(
        read()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap(),
        json!({"send_as":[alias]})
    );
    assert!(
        effective().await.1["send_as"]
            .as_array()
            .unwrap()
            .contains(&json!(alias))
    );
    assert!(
        live.audit_facts("account.send_as")
            .iter()
            .any(|row| row["actor"] == *actor && row["target"] == mailbox)
    );
    assert_eq!(
        call(Method::PUT, operator, csrf, Some(json!([])))
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(
        read().await.unwrap().json::<Value>().await.unwrap(),
        json!({"send_as":[]})
    );
    assert!(
        !effective().await.1["send_as"]
            .as_array()
            .unwrap()
            .contains(&json!(alias))
    );
    assert_eq!(
        live.http
            .delete(format!("{}/api/admin/aliases/{alias}", live.base))
            .header("origin", origin)
            .header("cookie", operator)
            .header("x-mailrs-admin-csrf", csrf)
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
}
