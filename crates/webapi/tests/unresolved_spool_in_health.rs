//! The public health probe exposes the count an operator can act on.
mod live;

#[tokio::test]
async fn health_reports_set_aside_mail_without_exposing_message_names() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("unresolved");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("private-spool-name"), b"private body").unwrap();
    let net = "mem://web-health-unresolved";
    // SAFETY: the only test in this process, before either service starts.
    unsafe {
        std::env::set_var("MAILRS_SPOOL_ROOT", root.path());
        std::env::set_var("MAILRS_KEVY_URL", net);
    }
    let live = live::start(net).await;
    for count in [1, 0] {
        let health: serde_json::Value = live
            .http
            .get(format!("{}/api/health", live.base))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(health["spool"]["unresolved"], count);
        assert!(!health.to_string().contains("private-spool-name"));
        if count == 1 {
            std::fs::remove_file(dir.join("private-spool-name")).unwrap();
        }
    }
}
