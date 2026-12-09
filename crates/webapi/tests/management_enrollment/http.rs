//! Requests sent from more than one phase of the enrollment test.

use std::future::Future;

use crate::live::Live;
use serde_json::{Value, json};

type Sent = reqwest::Result<reqwest::Response>;

pub(super) fn get(live: &Live, path: &str, cookie: &str) -> impl Future<Output = Sent> + use<> {
    live.http
        .get(format!("{}{path}", live.base))
        .header("cookie", cookie)
        .send()
}

pub(super) fn post(
    live: &Live,
    origin: &str,
    path: &str,
    cookie: &str,
    proof: &str,
    body: Value,
) -> impl Future<Output = Sent> + use<> {
    live.http
        .post(format!("{}{path}", live.base))
        .header("cookie", cookie)
        .header("origin", origin)
        .header("x-mailrs-admin-csrf", proof)
        .json(&body)
        .send()
}

/// The founder's enrollment start, under the founder's name whatever the grant.
pub(super) fn start(live: &Live, origin: &str, grant: &str) -> impl Future<Output = Sent> + use<> {
    live.http
        .post(format!("{}/api/management/enrollment/start", live.base))
        .header("origin", origin)
        .json(&json!({"username":"Test.Owner", "grant":grant}))
        .send()
}

pub(super) fn add_domain(
    live: &Live,
    origin: &str,
    cookie: &str,
    proof: &str,
    domain: &str,
) -> impl Future<Output = Sent> + use<> {
    live.http
        .post(format!("{}/api/admin/domains", live.base))
        .header("origin", origin)
        .header("cookie", cookie)
        .header("x-mailrs-admin-csrf", proof)
        .json(&json!({"name":domain}))
        .send()
}
