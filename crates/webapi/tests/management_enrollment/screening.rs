use reqwest::Method;
use serde_json::{Value, json};

pub(super) async fn check(
    live: &crate::live::Live,
    origin: &str,
    cookie: &str,
    csrf: &str,
    actor: &str,
) {
    let call = |method: Method, path: &str, body: Option<Value>| {
        let mut request = live
            .http
            .request(method, format!("{}{path}", live.base))
            .header("cookie", cookie)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", csrf);
        if let Some(body) = body {
            request = request.json(&body);
        }
        async move {
            let response = request.send().await.unwrap();
            let status = response.status().as_u16();
            (
                status,
                response.json::<Value>().await.unwrap_or(Value::Null),
            )
        }
    };
    let incident = json!({"source": "incident", "kind": "ip", "value": "200.181.82.134", "stance": "deny",
                          "reason": "2026-10-24 incident: brute force from this address"});

    let (status, got) = call(
        Method::POST,
        "/api/admin/screening/observations",
        Some(incident),
    )
    .await;
    assert_eq!(status, 201, "{got}");
    let id = got["id"].as_str().unwrap().to_string();

    for (body, code) in [
        (
            json!({"source": "user_junk", "kind": "ip", "value": "1.2.3.4", "stance": "deny", "reason": "x"}),
            "source_not_by_hand",
        ),
        (
            json!({"source": "manual", "kind": "ip", "value": "1.2.3.4", "stance": "deny", "reason": " "}),
            "reason_required",
        ),
        (
            json!({"source": "manual", "kind": "ip", "value": "", "stance": "deny", "reason": "x"}),
            "invalid_observation",
        ),
        (
            json!({"source": "manual", "kind": "ip", "value": "", "stance": "retract", "reason": "x"}),
            "invalid_observation",
        ),
    ] {
        let (status, got) = call(
            Method::POST,
            "/api/admin/screening/observations",
            Some(body),
        )
        .await;
        assert_eq!((status, got["error"].as_str()), (400, Some(code)));
    }
    let retract = json!({"source": "manual", "kind": "ip", "value": "", "stance": "retract", "retracts": id, "reason": "recorded by mistake"});
    let (status, _) = call(
        Method::POST,
        "/api/admin/screening/observations",
        Some(retract),
    )
    .await;
    assert_eq!(status, 201);

    let hash =
        json!({"sha256": "AB".repeat(32), "stance": "allow", "reason": "the vendor's installer"});
    let (status, _) = call(Method::POST, "/api/admin/screening/hashes", Some(hash)).await;
    assert_eq!(status, 201);
    let bad = json!({"sha256": "not-hex", "stance": "deny", "reason": "x"});
    let (status, _) = call(Method::POST, "/api/admin/screening/hashes", Some(bad)).await;
    assert_eq!(status, 400);

    let (status, list) = call(Method::GET, "/api/admin/screening/observations", None).await;
    assert_eq!(status, 200);
    let obs = list["observations"].as_array().unwrap();
    assert_eq!(
        obs.len(),
        2,
        "facts are kept, the retraction beside what it withdraws"
    );
    assert_eq!(obs[0]["stance"], "retract");
    assert_eq!(obs[1]["actor"], actor);
    assert_eq!(list["hashes"][0]["actor"], actor);
    assert_eq!(list["hashes"][0]["sha256"], "ab".repeat(32));
}
