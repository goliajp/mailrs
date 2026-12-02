use std::{
    io::ErrorKind,
    sync::{Arc, Barrier},
};

use kevy_client::Connection;
use mailrs_core_sidestate::installation::initialize;

#[tokio::test]
async fn an_empty_installation_gets_one_founding_principal() {
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    let mut conn = Connection::connect(&url).unwrap();
    for invalid in ["", "alice@example.test", "admin ", "1st", "á"] {
        assert_eq!(
            initialize(&mut conn, invalid).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
    }

    let start = Arc::new(Barrier::new(8));
    let results = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|i| {
                let start = Arc::clone(&start);
                let url = &url;
                scope.spawn(move || {
                    let mut db = Connection::connect(url).unwrap();
                    start.wait();
                    initialize(&mut db, if i % 2 == 0 { "First" } else { "Second" })
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|w| w.join().unwrap())
            .collect::<Vec<_>>()
    });
    let winner = results.iter().find_map(|r| r.as_ref().ok()).unwrap();
    assert_ne!(winner.installation_id, winner.founding_admin_id);
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 4);
    for result in &results {
        match result {
            Ok(record) => assert_eq!(record, winner),
            Err(error) => assert_eq!(error.kind(), ErrorKind::AlreadyExists),
        }
    }
    assert_eq!(
        initialize(&mut conn, &winner.founding_username.to_ascii_uppercase()).unwrap(),
        *winner
    );
}
