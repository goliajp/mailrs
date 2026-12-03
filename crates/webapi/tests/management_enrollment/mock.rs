use crate::live::Live;
use mailrs_core_sidestate::keys::admin::AUDIT_LOG_COUNTER;
use serde_json::{Value, json};

pub(super) async fn check(
    live: &Live,
    origin: &str,
    owner: &str,
    proof: &str,
    delegate: &str,
    delegate_proof: &str,
    actor: &Value,
) {
    let settings = || async {
        let overview: Value = live
            .http
            .get(format!("{}/api/admin/mock", live.base))
            .header("cookie", owner)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        overview["settings"].clone()
    };
    let save = |cookie: &str, csrf: &str, body: &Value| {
        live.http
            .put(format!("{}/api/admin/mock/settings", live.base))
            .header("cookie", cookie)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", csrf)
            .json(body)
            .send()
    };
    let original = settings().await;
    let mut changed = original.clone();
    changed["retention_days"] = json!(0);
    assert_eq!(save(owner, proof, &changed).await.unwrap().status(), 400);
    changed["retention_days"] = json!(if original["retention_days"] == 7 {
        8
    } else {
        7
    });
    assert_eq!(
        save(delegate, delegate_proof, &changed)
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(save(owner, "", &changed).await.unwrap().status(), 403);
    let mut db =
        kevy_client::Connection::connect(&std::env::var("MAILRS_KEVY_URL").unwrap()).unwrap();
    let counter = db.get(AUDIT_LOG_COUNTER).unwrap().unwrap();
    db.set(AUDIT_LOG_COUNTER, b"invalid counter").unwrap();
    assert_eq!(save(owner, proof, &changed).await.unwrap().status(), 503);
    db.set(AUDIT_LOG_COUNTER, &counter).unwrap();
    assert_eq!(settings().await, original);
    assert_eq!(save(owner, proof, &changed).await.unwrap().status(), 200);
    assert_eq!(settings().await, changed);
    assert!(
        live.audit_facts("mock.settings_update")
            .iter()
            .any(|row| row["actor"] == *actor)
    );
    assert_eq!(save(owner, proof, &original).await.unwrap().status(), 200);
}
