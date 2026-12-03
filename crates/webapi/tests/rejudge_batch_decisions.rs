//! Mailbox password confirmation audits successful proof.
mod live;
use mailrs_core_sidestate::families::audit::AuditFact;
use reqwest::Method;
use serde_json::json;
const KEVY: &str = "mem://webapi-rejudge-batch-decisions";
const SUPER: &str = "super@example.test";
const PLAIN: &str = "plain@example.test";
const PW: &str = "pw";

fn audit_rows(action: &str) -> Vec<AuditFact> {
    let mut kv = kevy_client::Connection::connect(KEVY).expect("kevy");
    kv.lrange(mailrs_core_sidestate::keys::admin::AUDIT_LOG, 0, -1)
        .expect("audit log")
        .iter()
        .map(|r| serde_json::from_slice::<AuditFact>(r).expect("audit row"))
        .filter(|f| f.action == action)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mailbox_confirmation_audits_successful_proof() {
    unsafe { std::env::set_var("MAILRS_KEVY_URL", KEVY) };
    let live = live::start(KEVY).await;
    for who in [SUPER, PLAIN] {
        live.add_account(who, PW).await;
    }
    let sup = live.login(SUPER, PW).await;
    let plain = live.login(PLAIN, PW).await;
    // a failed confirmation writes no audit line; a successful one does
    let (status, _) = live
        .call(
            Method::POST,
            "/api/auth/confirm",
            &plain,
            Some(json!({ "password": "wrong" })),
        )
        .await;
    assert_eq!(status, 401);
    assert!(
        audit_rows("auth.confirm").is_empty(),
        "a failure is not audited"
    );
    live.confirm(&sup, PW).await;
    let confirmed = audit_rows("auth.confirm");
    assert_eq!(confirmed.len(), 1, "{confirmed:?}");
    assert_eq!(
        (confirmed[0].actor.as_str(), confirmed[0].target.as_str()),
        (SUPER, SUPER)
    );
}
