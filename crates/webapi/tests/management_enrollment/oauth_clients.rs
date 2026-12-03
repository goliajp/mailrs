use crate::live::Live;
use reqwest::Method;
use serde_json::Value;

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
    db.sadd(b"oidc:clients:index", &[b"calendar", b"already-retired"])
        .unwrap();
    db.hset(
        b"oidc:client:calendar",
        &[
            (b"name".as_slice(), b"Calendar".as_slice()),
            (b"redirect_uri", b"https://calendar.example.test/cb"),
            (b"scopes", b"openid,email"),
            (b"client_secret", b"private-fixture"),
        ],
    )
    .unwrap();
    let url = format!("{}/api/admin/oauth-clients", live.base);
    let call = |method, suffix: &str, session: &str, csrf: &str| {
        live.http
            .request(method, format!("{url}{suffix}"))
            .header("cookie", session)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", csrf)
            .send()
    };
    assert_eq!(
        call(Method::GET, "", delegate, delegate_proof)
            .await
            .unwrap()
            .status(),
        403
    );
    let registered = call(Method::GET, "", owner, proof)
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(registered["items"].as_array().unwrap().len(), 1);
    assert_eq!(registered["items"][0]["name"], "Calendar");
    assert!(!registered.to_string().contains("private-fixture"));
    let closed = call(Method::POST, "", owner, proof).await.unwrap();
    assert_eq!(closed.status(), 403);
    assert_eq!(
        closed.json::<Value>().await.unwrap()["error"],
        "oauth_client_registration_closed"
    );
    assert_eq!(
        call(Method::DELETE, "/calendar", owner, "")
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        call(Method::DELETE, "/calendar", delegate, delegate_proof)
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        call(Method::DELETE, "/calendar", owner, proof)
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(db.exists(&[b"oidc:client:calendar"]).unwrap(), 0);
    assert_eq!(
        call(Method::DELETE, "/calendar", owner, proof)
            .await
            .unwrap()
            .status(),
        204
    );
    db.set(b"oidc:clients:index", b"broken").unwrap();
    assert_eq!(
        call(Method::GET, "", owner, proof).await.unwrap().status(),
        500
    );
    assert_eq!(
        call(Method::DELETE, "/calendar", owner, proof)
            .await
            .unwrap()
            .status(),
        500
    );
    db.del(&[b"oidc:clients:index"]).unwrap();
}
