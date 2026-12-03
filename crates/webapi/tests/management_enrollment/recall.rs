use crate::live;
use mailrs_core_sidestate::families::audit::AuditFact;
use reqwest::Method;
use serde_json::{Value, json};

fn audit_rows(action: &str) -> Vec<AuditFact> {
    let mut kv =
        kevy_client::Connection::connect(&std::env::var("MAILRS_KEVY_URL").unwrap()).expect("kevy");
    kv.lrange(mailrs_core_sidestate::keys::admin::AUDIT_LOG, 0, -1)
        .expect("audit log")
        .iter()
        .map(|r| serde_json::from_slice::<AuditFact>(r).expect("audit row"))
        .filter(|f| f.action == action)
        .collect()
}

/// A round recorded as pending, as the core writes one over the cap.
fn seed_pending(live: &live::Live, observation: &str) {
    let entry = json!({
        "at": 1_788_000_000, "released_at": 0, "pending": true,
        "would_hold": 60, "rules": ["executable-attachment"], "discarded_at": 0,
    })
    .to_string();
    live.mailbox
        .store_ref()
        .hset(
            b"rejudge:batches",
            &[(observation.as_bytes(), entry.as_bytes())],
        )
        .expect("seed batch");
}

pub(super) async fn check(
    live: &live::Live,
    origin: &str,
    owner: &str,
    csrf: &str,
    actor: &str,
    delegate: &str,
    delegate_csrf: &str,
) {
    seed_pending(live, "r1");
    seed_pending(live, "r2");
    let path = |obs: &str, what: &str| format!("/api/admin/rejudge/batches/{obs}/{what}");
    let request = |method, path: &str, cookie: &str, proof: &str| {
        live.http
            .request(method, format!("{}{path}", live.base))
            .header("cookie", cookie)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", proof)
            .send()
    };
    for verb in ["release", "confirm", "discard"] {
        let url = path("r1", verb);
        for (cookie, proof) in [(owner, ""), (delegate, delegate_csrf)] {
            assert_eq!(
                request(Method::POST, &url, cookie, proof)
                    .await
                    .unwrap()
                    .status(),
                403
            );
        }
        assert!(audit_rows(&format!("rejudge.batch_{verb}.requested")).is_empty());
    }
    let call = |method, path: &str| {
        let response = request(method, path, owner, csrf);
        async move {
            let response = response.await.unwrap();
            (
                response.status().as_u16(),
                response.json::<Value>().await.unwrap_or(Value::Null),
            )
        }
    };
    let (status, list) = call(Method::GET, "/api/admin/rejudge/batches").await;
    assert_eq!(status, 200);
    let r1 = list["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|b| b["observation"] == "r1")
        .cloned()
        .expect("r1 listed");
    assert_eq!(
        (r1["pending"].clone(), r1["would_hold"].clone()),
        (json!(true), json!(60)),
        "{r1}"
    );

    // confirmed: the decisions go through, each audited by the core and here
    let (status, got) = call(Method::POST, &path("r1", "confirm")).await;
    assert_eq!((status, got.clone()), (200, json!({ "held": 0 })), "{got}");
    let rows = audit_rows("rejudge.batch_confirm");
    assert_eq!(rows.len(), 2, "core and webapi: {rows:?}");
    assert!(
        rows.iter().all(|r| r.actor == actor && r.target == "r1"),
        "{rows:?}"
    );
    assert!(
        rows.iter().any(|r| r.detail.contains("would_hold=60")),
        "{rows:?}"
    );
    let (status, got) = call(Method::POST, &path("r2", "discard")).await;
    assert_eq!(
        (status, got.clone()),
        (200, json!({ "would_hold": 60 })),
        "{got}"
    );
    let rows = audit_rows("rejudge.batch_discard");
    assert_eq!(rows.len(), 2, "core and webapi: {rows:?}");
    assert!(
        rows.iter().all(|r| r.actor == actor && r.target == "r2"),
        "{rows:?}"
    );

    // decided rounds are listed as such and cannot be decided again
    let (_, list) = call(Method::GET, "/api/admin/rejudge/batches").await;
    for b in list["items"].as_array().expect("items") {
        assert_eq!(b["pending"], false, "{b}");
    }
    for (obs, what) in [("r1", "confirm"), ("r2", "confirm"), ("r2", "discard")] {
        let (status, _) = call(Method::POST, &path(obs, what)).await;
        assert_eq!(status, 409, "{obs} {what}");
    }
    let (status, _) = call(Method::POST, &path("r999", "confirm")).await;
    assert_eq!(status, 404);

    // a discarded round holds nothing to put back: refused like a waiting
    // one, with no audit line on either tier and the round left as it was
    let (status, _) = call(Method::POST, &path("r2", "release")).await;
    assert_eq!(status, 409);
    assert!(audit_rows("rejudge.batch_release").is_empty());
    let (_, list) = call(Method::GET, "/api/admin/rejudge/batches").await;
    let r2 = list["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|b| b["observation"] == "r2")
        .cloned()
        .expect("r2 listed");
    assert_eq!(r2["released_at"], 0, "{r2}");
    let (status, released) = call(Method::POST, &path("r1", "release")).await;
    assert_eq!((status, released), (200, json!({"released":0})));
    assert_eq!(call(Method::POST, &path("r1", "release")).await.0, 409);
    seed_pending(live, "r3");
    live.mailbox
        .store_ref()
        .hset(
            b"rejudge:candidates:r3",
            &[(b"message".as_slice(), b"invalid".as_slice())],
        )
        .unwrap();
    for verb in ["confirm", "discard"] {
        assert_eq!(call(Method::POST, &path("r3", verb)).await.0, 500);
    }
    live.mailbox
        .store_ref()
        .del(&[b"rejudge:candidates:r3"])
        .unwrap();
    assert_eq!(call(Method::POST, &path("r3", "discard")).await.0, 200);
    live.mailbox
        .store_ref()
        .hset(
            b"rejudge:batches",
            &[(b"broken".as_slice(), b"invalid".as_slice())],
        )
        .unwrap();
    let (status, _) = call(Method::GET, "/api/admin/rejudge/batches").await;
    assert_eq!(status, 500);
    assert_eq!(call(Method::POST, &path("broken", "confirm")).await.0, 500);
    live.mailbox
        .store_ref()
        .hdel(b"rejudge:batches", &[b"broken"])
        .unwrap();
}
