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
    let source = "copies@east.test";
    let target = "archive@west.test";
    live.add_account(source, "pw").await;
    live.add_account(target, "pw").await;
    let personal = live.login(source, "pw").await;
    let path = format!("/api/admin/accounts/{source}/forwards");
    let call = |method, cookie: &str, proof: &str, recipients: Option<Value>| {
        let req = live
            .http
            .request(method, format!("{}{path}", live.base))
            .header("cookie", cookie)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", proof);
        if let Some(recipients) = recipients {
            req.json(&json!({"forward_to":recipients}))
        } else {
            req
        }
        .send()
    };
    assert_eq!(live.call(Method::GET, &path, &personal, None).await.0, 401);
    assert_eq!(
        call(Method::GET, delegate, "", None)
            .await
            .unwrap()
            .status(),
        403
    );
    for (session, proof, status) in [
        (delegate, csrf, 403),
        (operator, "", 403),
        (operator, csrf, 204),
    ] {
        assert_eq!(
            call(
                Method::PUT,
                session,
                proof,
                Some(json!([target, " ARCHIVE@WEST.TEST "]))
            )
            .await
            .unwrap()
            .status(),
            status
        );
    }
    for invalid in [source, "unhosted@outside.test"] {
        assert_eq!(
            call(Method::PUT, operator, csrf, Some(json!([target, invalid])))
                .await
                .unwrap()
                .status(),
            400
        );
    }
    let read = || call(Method::GET, operator, "", None);
    assert_eq!(
        read()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap(),
        json!({"forward_to":[target]})
    );
    assert!(
        live.audit_facts("account.forwards")
            .iter()
            .any(|row| row["actor"] == *actor
                && row["target"] == source
                && row["detail"] == target)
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
        json!({"forward_to":[]})
    );
}
