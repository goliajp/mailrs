//! Server-wide SMTP diagnostics require an independent instance session for the
//! upgrade and for the lifetime of the stream.
mod live;
#[path = "live/management.rs"]
mod management;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::StreamExt;
use mailrs_core_sidestate::installation::{administrators, enrollment, initialize, login};
use tokio_tungstenite::tungstenite::{
    Error, Message,
    client::IntoClientRequest,
    http::{HeaderValue, Request},
};

const SUPER: &str = "root@example.test";
const ORIGIN: &str = "https://admin.example.test";

fn handshake(live: &live::Live, cookie: &str, origin: &'static str) -> Request<()> {
    let mut req = format!("{}/api/events/smtp", live.base.replacen("http", "ws", 1))
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("cookie", HeaderValue::from_str(cookie).unwrap());
    req.headers_mut()
        .insert("origin", HeaderValue::from_static(origin));
    req
}

async fn refused(req: Request<()>, status: u16) {
    match tokio_tungstenite::connect_async(req).await {
        Err(Error::Http(response)) => assert_eq!(response.status().as_u16(), status),
        _ => panic!("expected HTTP {status} before WebSocket upgrade"),
    }
}
// a subscriber starts blocking feed readers that end only with the
// process; see `events_reach_their_user.rs` for why the runtime is built by
// hand and shut down in the background
#[test]
fn only_an_administrator_may_watch_the_smtp_trace() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("runtime");
    let outcome = rt.block_on(rt.spawn(only_admins()));
    rt.shutdown_background();
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}

async fn only_admins() {
    let (_server, store) = mailrs_test_docker::kevy::kevy_server().await;
    // SAFETY: this binary has a single test and configures before starting Web.
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &store);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", ORIGIN);
    }
    let live = live::start(&store).await;
    live.add_account(SUPER, "pw").await;
    live.make_super(SUPER);
    let token = live.login(SUPER, "pw").await;
    refused(
        handshake(&live, &format!("mailrs_session={token}"), ORIGIN),
        401,
    )
    .await;
    let mut db = kevy_client::Connection::connect(&store).unwrap();
    let owner = initialize(&mut db, "operator").unwrap();
    let grant = URL_SAFE_NO_PAD.encode([8; 32]);
    enrollment::issue(&mut db, "operator", &grant).unwrap();
    let mut key =
        management::enroll_named(&live, ORIGIN, "operator", &owner.founding_admin_id, &grant).await;
    let login = management::sign_in(&live, &mut key, ORIGIN, "operator").await;
    let cookie = management::cookie(&login, "__Host-mailrs_admin");
    refused(handshake(&live, &cookie, "https://other.example.test"), 403).await;

    let domains = ["example.test".to_owned()].into_iter().collect();
    let regional = administrators::create_delegated(
        &mut db,
        "regional",
        domains,
        &owner.founding_admin_id,
        &grant,
    )
    .unwrap();
    let mut regional_key =
        management::enroll_named(&live, ORIGIN, "regional", &regional.id, &grant).await;
    let regional_session = management::sign_in(&live, &mut regional_key, ORIGIN, "regional").await;
    refused(
        handshake(
            &live,
            &management::cookie(&regional_session, "__Host-mailrs_admin"),
            ORIGIN,
        ),
        403,
    )
    .await;

    for idle in [false, true] {
        let response = management::sign_in(&live, &mut key, ORIGIN, "operator").await;
        let cookie = management::cookie(&response, "__Host-mailrs_admin");
        let (mut socket, _) = tokio_tungstenite::connect_async(handshake(&live, &cookie, ORIGIN))
            .await
            .unwrap();
        let bus = live.state.trace_bus.get().unwrap();
        let duration = std::time::Duration::from_secs(10);
        // Subscribe before publishing a diagnostic. The upgrade and subscription
        // run on different tasks.
        tokio::time::timeout(duration, async {
            while bus.receiver_count() == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        bus.send("first".to_owned()).unwrap();
        let first = tokio::time::timeout(duration, socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(first.to_text().unwrap(), "first");
        login::revoke_sessions(&mut db, "operator").unwrap();
        if !idle {
            bus.send("after-revocation".to_owned()).unwrap();
        }
        let next = tokio::time::timeout(duration, socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(matches!(next, Message::Close(Some(ref frame)) if u16::from(frame.code) == 1008));
        refused(handshake(&live, &cookie, ORIGIN), 401).await;
    }
}
