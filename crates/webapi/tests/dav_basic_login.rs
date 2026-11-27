//! Calendar clients log in with HTTP Basic: no credentials gets a 401 with
//! a challenge, the account password gets in, a wrong one does not, and
//! repeated wrong ones lock the client out of that account.

mod live;

use reqwest::StatusCode;

const KEVY: &str = "mem://webapi-dav-basic-login";
const ALICE: &str = "alice+home@example.test";

async fn propfind(live: &live::Live, auth: Option<(&str, &str)>) -> reqwest::Response {
    let mut req = live
        .http
        .request(
            reqwest::Method::from_bytes(b"PROPFIND").expect("method"),
            format!("{}/dav/", live.base),
        )
        .header("depth", "0");
    if let Some((user, pass)) = auth {
        req = req.basic_auth(user, Some(pass));
    }
    req.send().await.expect("request")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn calendar_clients_log_in_with_basic() {
    // SAFETY: the only test in this binary, before anything reads kevy
    unsafe { std::env::set_var("MAILRS_KEVY_URL", KEVY) };
    let live = live::start(KEVY).await;
    live.add_account(ALICE, "pw").await;

    // Follow the same redirect as a DAV client, retaining its method and body.
    for (service, collection) in [("caldav", "calendars"), ("carddav", "addressbooks")] {
        let response = live
            .http
            .request(
                reqwest::Method::from_bytes(b"PROPFIND").unwrap(),
                format!("{}/.well-known/{service}", live.base),
            )
            .basic_auth(ALICE, Some("pw"))
            .header("depth", "0")
            .body("<D:propfind xmlns:D='DAV:'><D:prop><D:current-user-principal/></D:prop></D:propfind>")
            .send().await.unwrap();
        assert_eq!(response.status(), StatusCode::MULTI_STATUS);
        assert_eq!(response.url().path(), "/dav/");
        let principal = response.text().await.unwrap();
        assert!(principal.contains("<D:current-user-principal><D:href>/dav/</D:href>"));
        let home = format!("/dav/{collection}/alice%2Bhome@example.test/");
        assert!(principal.contains(&format!("<D:href>{home}</D:href>")));
        let listing = live
            .http
            .request(
                reqwest::Method::from_bytes(b"PROPFIND").unwrap(),
                format!("{}{home}", live.base),
            )
            .basic_auth(ALICE, Some("pw"))
            .header("depth", "1")
            .send()
            .await
            .unwrap();
        assert_eq!(listing.status(), StatusCode::MULTI_STATUS);
        assert!(
            listing
                .text()
                .await
                .unwrap()
                .contains(&format!("<D:href>{home}</D:href>"))
        );
    }

    let r = propfind(&live, None).await;
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    let challenge = r.headers().get("www-authenticate").expect("a challenge");
    assert!(challenge.to_str().unwrap().starts_with("Basic "));

    let r = propfind(&live, Some((ALICE, "pw"))).await;
    assert_eq!(r.status(), StatusCode::MULTI_STATUS, "the password gets in");
    assert!(r.text().await.unwrap().contains(ALICE));

    // a session still works, as for the web client
    let bearer = live.login(ALICE, "pw").await;
    let r = live
        .http
        .request(
            reqwest::Method::from_bytes(b"PROPFIND").expect("method"),
            format!("{}/dav/", live.base),
        )
        .header("depth", "0")
        .bearer_auth(&bearer)
        .send()
        .await
        .expect("request");
    assert_eq!(r.status(), StatusCode::MULTI_STATUS);

    for _ in 0..5 {
        let r = propfind(&live, Some((ALICE, "wrong"))).await;
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
        assert!(r.headers().contains_key("www-authenticate"));
    }
    let r = propfind(&live, Some((ALICE, "pw"))).await;
    assert_eq!(
        r.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "five wrong passwords lock the client out, even with the right one"
    );
    assert!(r.headers().contains_key("retry-after"));
}
