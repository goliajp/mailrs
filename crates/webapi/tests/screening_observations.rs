//! The server's own observations, recorded by hand: only a super
//! administrator may, every one carries a reason, and a mistake is
//! withdrawn rather than deleted.

mod live;

use reqwest::Method;
use serde_json::json;

const KEVY: &str = "mem://webapi-screening-observations";
const ADMIN: &str = "admin@example.test";
const USER: &str = "user@example.test";
const PW: &str = "pw";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mailbox_tokens_cannot_read_or_change_instance_screening() {
    // SAFETY: the only test in this binary, before anything reads kevy
    unsafe { std::env::set_var("MAILRS_KEVY_URL", KEVY) };
    let live = live::start(KEVY).await;
    live.add_account(ADMIN, PW).await;
    live.add_account(USER, PW).await;
    live.make_super(ADMIN);
    let admin = live.login(ADMIN, PW).await;
    let user = live.login(USER, PW).await;
    for token in [&admin, &user] {
        for (method, path) in [
            (Method::GET, "/api/admin/screening/observations"),
            (Method::POST, "/api/admin/screening/observations"),
            (Method::POST, "/api/admin/screening/hashes"),
        ] {
            assert_eq!(live.call(method, path, token, Some(json!({}))).await.0, 401);
        }
    }
}
