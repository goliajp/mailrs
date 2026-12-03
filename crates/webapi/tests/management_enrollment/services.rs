use crate::live::Live;
use reqwest::Method;
use serde_json::{Value, json};

pub(super) async fn check(
    live: &Live,
    origin: &str,
    owner: &str,
    proof: &str,
    actor: &str,
    delegate: &str,
    delegate_proof: &str,
) {
    let base = format!("{}/api/management/services", live.base);
    let id = uuid::Uuid::new_v4().to_string();
    let url = format!("{base}/{id}");
    let call = |method, path: &str, cookie: &str, csrf: &str, body: Value| {
        live.http
            .request(method, path)
            .header("cookie", cookie)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", csrf)
            .json(&body)
            .send()
    };
    let spec = json!({"name":"Cawls messages"});
    for (cookie, csrf, expected) in [
        ("", "", 401),
        (delegate, delegate_proof, 403),
        (owner, "", 403),
    ] {
        assert_eq!(
            call(Method::PUT, &url, cookie, csrf, spec.clone())
                .await
                .unwrap()
                .status(),
            expected
        );
    }
    assert_eq!(
        call(Method::GET, &base, delegate, "", Value::Null)
            .await
            .unwrap()
            .status(),
        403
    );
    let (one, two) = tokio::join!(
        call(Method::PUT, &url, owner, proof, spec.clone()),
        call(Method::PUT, &url, owner, proof, spec.clone())
    );
    let mut status = [
        one.unwrap().status().as_u16(),
        two.unwrap().status().as_u16(),
    ];
    status.sort_unstable();
    assert_eq!(status, [200, 201]);
    let page = call(Method::GET, &base, owner, "", Value::Null)
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let rows = page["items"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], id);
    assert_eq!(rows[0]["created_by"], actor);
    assert_eq!(
        call(Method::PUT, &url, owner, proof, json!({"name":"Other"}))
            .await
            .unwrap()
            .status(),
        409
    );
    assert_eq!(
        call(
            Method::PUT,
            &url,
            owner,
            proof,
            json!({"name":"Cawls messages","scopes":["admin"]})
        )
        .await
        .unwrap()
        .status(),
        422
    );
    for _ in 0..2 {
        assert_eq!(
            call(Method::DELETE, &url, owner, proof, Value::Null)
                .await
                .unwrap()
                .status(),
            204
        );
    }
    assert_eq!(
        call(Method::PUT, &url, owner, proof, spec)
            .await
            .unwrap()
            .status(),
        409
    );
    let page = call(Method::GET, &base, owner, "", Value::Null)
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(page["items"][0]["retired_by"], actor);
    let history = call(
        Method::GET,
        &format!("{}/api/admin/audit-log?actor={actor}", live.base),
        owner,
        "",
        Value::Null,
    )
    .await
    .unwrap()
    .json::<Value>()
    .await
    .unwrap();
    let actions: Vec<_> = history["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["target"] == id)
        .map(|f| f["action"].as_str().unwrap())
        .collect();
    assert_eq!(actions, ["service.retire", "service.create"]);
}
