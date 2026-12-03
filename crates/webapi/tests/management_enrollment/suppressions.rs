use crate::live::Live;
use mailrs_core_sidestate::families::suppression::{self, Source};

pub(super) async fn check(
    live: &Live,
    origin: &str,
    owner: &str,
    proof: &str,
    delegate: &str,
    delegate_proof: &str,
) {
    let mut db =
        kevy_client::Connection::connect(&std::env::var("MAILRS_KEVY_URL").unwrap()).unwrap();
    let address = "complaint@example.test";
    suppression::add(&mut db, address, Source::Complaint, "fixture complaint", 42).unwrap();
    let url = format!("{}/api/admin/suppressions", live.base);
    let remove = |suffix: &str, cookie: &str, csrf: &str| {
        live.http
            .delete(format!("{url}{suffix}"))
            .header("cookie", cookie)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", csrf)
            .send()
    };
    for (cookie, csrf) in [(delegate, delegate_proof), (owner, "")] {
        assert_eq!(remove("", cookie, csrf).await.unwrap().status(), 403);
    }
    assert_eq!(
        live.http
            .get(&url)
            .header("cookie", delegate)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    let list = live
        .http
        .get(&url)
        .header("cookie", owner)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert!(
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["email"] == address && entry["source"] == "complaint")
    );
    for query in ["?address=", "?address=%20", "?address=%3C%3E"] {
        assert_eq!(remove(query, owner, proof).await.unwrap().status(), 400);
        assert!(suppression::is_suppressed(&mut db, address));
    }
    assert_eq!(
        remove("?address=other%40example.test", owner, proof)
            .await
            .unwrap()
            .status(),
        404
    );
    assert_eq!(
        remove("?address=complaint%40example.test", owner, proof)
            .await
            .unwrap()
            .status(),
        204
    );
    assert!(!suppression::is_suppressed(&mut db, address));
    suppression::add(&mut db, address, Source::Complaint, "fixture complaint", 43).unwrap();
    assert_eq!(remove("", owner, proof).await.unwrap().status(), 204);
    assert!(!suppression::is_suppressed(&mut db, address));
}
