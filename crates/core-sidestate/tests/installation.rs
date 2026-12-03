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

#[tokio::test]
async fn only_one_connection_can_redeem_the_current_enrollment_grant() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use mailrs_core_sidestate::installation::enrollment::{begin, finish, issue};

    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    let mut db = Connection::connect(&url).unwrap();
    let owner = initialize(&mut db, "Owner").unwrap();
    let redeem = |db: &mut Connection, name: &str, token: &str| {
        begin(db, name, token, |r| Ok((r.id.clone(), b"pending".to_vec())))
    };
    let old = URL_SAFE_NO_PAD.encode([1; 32]);
    let new = URL_SAFE_NO_PAD.encode([2; 32]);
    assert!(issue(&mut db, "other", &old).is_err());
    issue(&mut db, "Owner", &old).unwrap();
    let key = format!(
        "management:v3:first-factor:{}:{}",
        owner.installation_id, owner.founding_admin_id
    );
    let pending = db.keys(format!("{key}:pending:*").as_bytes()).unwrap();
    assert_eq!(pending.len(), 1);
    assert!((1..=600_000).contains(&db.ttl_ms(&pending[0]).unwrap()));
    db.expire(&pending[0], std::time::Duration::from_millis(1))
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert!(redeem(&mut db, "owner", &old).is_err());
    issue(&mut db, "Owner", &old).unwrap();
    issue(&mut db, "Owner", &new).unwrap();
    assert!(redeem(&mut db, "owner", &old).is_err());
    assert!(redeem(&mut db, "other", &new).is_err());
    let start = Barrier::new(8);
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    let mut db = Connection::connect(&url).unwrap();
                    start.wait();
                    redeem(&mut db, "OWNER", &new)
                })
            })
            .collect();
        let mut wins = 0;
        for t in threads {
            match t.join().unwrap() {
                Ok(found) => {
                    assert_eq!(found, owner.founding_admin_id);
                    wins += 1;
                }
                Err(e) => assert_eq!(e.kind(), ErrorKind::PermissionDenied),
            }
        }
        assert_eq!(wins, 1);
    });
    assert!(redeem(&mut db, "owner", &new).is_err());
    issue(&mut db, "owner", &old).unwrap();
    assert!(finish(&mut db, "owner", |_, _| Ok(vec![1])).is_err());
    redeem(&mut db, "owner", &old).unwrap();
    assert!(
        db.keys(format!("{key}:pending:*").as_bytes())
            .unwrap()
            .iter()
            .any(|k| (1..=300_000).contains(&db.ttl_ms(k).unwrap()))
    );
    let racing = Barrier::new(8);
    let winners = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    let mut db = Connection::connect(&url).unwrap();
                    finish(&mut db, "owner", |state, _| {
                        assert_eq!(state, b"pending");
                        racing.wait();
                        Ok(vec![1])
                    })
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|w| w.join().unwrap())
            .filter(|r| r.is_ok())
            .count()
    });
    assert_eq!(winners, 1);
    use mailrs_core_sidestate::installation::login::update_factor;
    use sha2::{Digest, Sha256};
    let principal =
        mailrs_core_sidestate::installation::administrators::lookup(&mut db, "owner").unwrap();
    let snapshot = Sha256::digest([1]);
    update_factor(&mut db, &principal, &snapshot, &[2]).unwrap();
    assert_eq!(
        update_factor(&mut db, &principal, &snapshot, &[3])
            .unwrap_err()
            .kind(),
        ErrorKind::PermissionDenied
    );
    assert!(finish(&mut db, "owner", |_, _| Ok(vec![2])).is_err());
    assert_eq!(db.ttl_ms(format!("{key}:revision").as_bytes()).unwrap(), -1);
    assert!(issue(&mut db, "owner", &new).is_err());
}
