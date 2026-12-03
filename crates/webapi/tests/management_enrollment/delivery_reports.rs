use crate::live::Live;

pub(super) async fn check(live: &Live, owner_cookie: &str) {
    let get = |path: &str| {
        live.http
            .get(format!("{}{path}", live.base))
            .header("cookie", owner_cookie)
            .send()
    };
    // A failed instance-wide read must not look like a successful empty report.
    let mut db =
        kevy_client::Connection::connect(&std::env::var("MAILRS_KEVY_URL").unwrap()).unwrap();
    for (path, key) in [
        (
            "/api/admin/rbl-status",
            mailrs_core_sidestate::families::egress::RBL_STATUS,
        ),
        ("/api/admin/reputation", b"admin:reputation".as_slice()),
    ] {
        db.set(key, b"broken-json").unwrap();
        assert_eq!(get(path).await.unwrap().status(), 500);
        db.del(&[key]).unwrap();
    }
    let reporter = "signals@east.test";
    live.add_account(reporter, "pw").await;
    let votes = format!("spam_feedback:{reporter}");
    db.hset(
        votes.as_bytes(),
        &[(b"first".as_slice(), b"spam".as_slice())],
    )
    .unwrap();
    let path = "/api/admin/spam-feedback-stats";
    let feedback: serde_json::Value = get(path).await.unwrap().json().await.unwrap();
    assert_eq!(feedback["per_user"][reporter]["spam"], 1);
    db.set(votes.as_bytes(), b"wrong-type").unwrap();
    assert_eq!(get(path).await.unwrap().status(), 500);
    db.del(&[votes.as_bytes()]).unwrap();
}
