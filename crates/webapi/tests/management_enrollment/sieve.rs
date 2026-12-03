use crate::live::Live;
use reqwest::Method;
use serde_json::{Value, json};

pub(super) async fn check(live: &Live, origin: &str, operator: &str, csrf: &str, delegate: &str) {
    let address = "rules@east.test";
    live.add_account(address, "pw").await;
    let personal = live.login(address, "pw").await;
    let path = format!("/api/admin/accounts/{address}/sieve");
    let call = |method, cookie: &str, proof: &str, script: Option<&str>| {
        let req = live
            .http
            .request(method, format!("{}{path}", live.base))
            .header("cookie", cookie)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", proof);
        if let Some(script) = script {
            req.json(&json!({"script":script}))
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
    let put = |script| call(Method::POST, operator, csrf, Some(script));
    assert_eq!(
        call(Method::POST, operator, "", Some("keep;"))
            .await
            .unwrap()
            .status(),
        403
    );
    let local = r#"redirect "team@west.test";"#;
    assert_eq!(put(local).await.unwrap().status(), 204);
    for invalid in [r#"redirect "out@external.test";"#, "if {"] {
        let resp = put(invalid).await.unwrap();
        assert_eq!(resp.status(), 422);
        let body: Value = resp.json().await.unwrap();
        assert!(!body["message"].as_str().unwrap().is_empty());
    }
    let read = || call(Method::GET, operator, "", None);
    let saved: Value = read()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(saved["script"], local);
    assert_eq!(
        call(Method::DELETE, operator, csrf, None)
            .await
            .unwrap()
            .status(),
        204
    );
    let empty: Value = read()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(empty["script"], "");
}
