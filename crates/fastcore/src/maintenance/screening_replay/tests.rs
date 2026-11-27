use super::super::hangup::{Hangup, seed};
use super::*;
use mailrs_core_routes::screening_replay::{ReplayQuery, replay};

async fn walked(state: &Arc<FastcoreState>, hangup: &Hangup) -> serde_json::Value {
    let q = ReplayQuery {
        skip: 0,
        limit: 100,
        days: 36_500,
        pause_ms: 0,
        scope: Scope::All,
    };
    let res = replay(state.as_ref(), &q, String::new(), || hangup.hung_up());
    assert_eq!(res.status(), axum::http::StatusCode::OK);
    serde_json::from_slice(
        &axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap(),
    )
    .unwrap()
}

#[tokio::test]
async fn the_replay_stops_soon_after_the_caller_hangs_up() {
    let root = tempfile::tempdir().unwrap();
    let maildir = root.path().join("x/u/new");
    std::fs::create_dir_all(&maildir).unwrap();
    // The common fixture indexes this blob for each conversation.
    std::fs::write(
        maildir.join("missing-file"),
        b"Subject: replay check\r\n\r\nmessage\r\n",
    )
    .unwrap();
    let mut state = crate::tests::fresh_state_owned();
    state.maildir_root = root.path().to_str().unwrap().into();
    state.net_url = Some("mem://replay-hangup".into());
    let state = Arc::new(state);
    seed(&state, "u@x", 5);
    let all = walked(&state, &Hangup::never()).await;
    assert_eq!(all["walked"], 5, "{all}");
    let cut = walked(&state, &Hangup::after(2)).await;
    assert_eq!(cut["walked"], 2, "{cut}");
    assert_eq!(cut["stopped_early"], true, "{cut}");
}
