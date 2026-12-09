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
    assert!(finish(&mut db, "owner", |_, _, _| Ok(vec![1])).is_err());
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
                    // only one request can take the ceremony
                    racing.wait();
                    finish(&mut db, "owner", |_, state, _| {
                        assert_eq!(state, b"pending");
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
    assert!(finish(&mut db, "owner", |_, _, _| Ok(vec![2])).is_err());
    assert_eq!(
        db.ttl_ms(format!("{{admin:audit_log}}:{key}:revision").as_bytes())
            .unwrap(),
        -1
    );
    assert!(issue(&mut db, "owner", &new).is_err());
}

#[tokio::test]
async fn a_directory_write_requires_a_writable_audit_log() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use mailrs_core_sidestate::{
        families::audit::AuditFact, installation::administrators as admins, keys::admin::AUDIT_LOG,
    };
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    let mut db = Connection::connect(&url).unwrap();
    let installation = initialize(&mut db, "owner").unwrap();
    let old_key = format!(
        "management:v3:administrators:{}",
        installation.installation_id
    );
    let old_id = URL_SAFE_NO_PAD.encode([4; 16]);
    db.hset(old_key.as_bytes(), &[(b"legacy", old_id.as_bytes())])
        .unwrap();
    let old = admins::lookup(&mut db, "legacy").unwrap();
    assert_eq!(old.id, old_id);
    admins::retire(&mut db, "legacy", &old_id).unwrap();
    assert!(admins::lookup(&mut db, "legacy").is_err());
    assert_eq!(admins::list(&mut db).unwrap().len(), 1);
    let owner = installation.founding_admin_id;
    let delegated = admins::create_delegated(
        &mut db,
        "regional",
        ["east.test".into()].into(),
        &owner,
        &URL_SAFE_NO_PAD.encode([7; 32]),
    )
    .unwrap();
    // Only this disposable database is used. Simulate a wrong-type restore.
    db.del(&[AUDIT_LOG]).unwrap();
    db.set(AUDIT_LOG, b"invalid audit list").unwrap();
    assert!(admins::create(&mut db, "second").is_err());
    assert!(admins::lookup(&mut db, "second").is_err());
    assert!(
        admins::set_domains(
            &mut db,
            "regional",
            &delegated.id,
            delegated.revision,
            Default::default(),
            &owner
        )
        .is_err()
    );
    assert!(admins::retire(&mut db, "regional", &delegated.id).is_err());
    let unchanged = admins::lookup(&mut db, "regional").unwrap();
    assert_eq!(unchanged.scope, delegated.scope);
    assert_eq!(unchanged.revision, delegated.revision);
    db.del(&[AUDIT_LOG]).unwrap();
    let second = admins::create(&mut db, "second").unwrap();
    assert_eq!(admins::create(&mut db, "second").unwrap().id, second.id);
    admins::set_domains(
        &mut db,
        "regional",
        &delegated.id,
        delegated.revision,
        Default::default(),
        &owner,
    )
    .unwrap();
    admins::retire(&mut db, "regional", &delegated.id).unwrap();
    let facts: Vec<AuditFact> = db
        .lrange(AUDIT_LOG, 0, -1)
        .unwrap()
        .iter()
        .map(|raw| serde_json::from_slice(raw).unwrap())
        .collect();
    assert_eq!(facts.len(), 3);
    assert_eq!(facts[0].action, "management.administrator.retire");
    assert_eq!(facts[1].target, delegated.id);
    assert_eq!(facts[1].actor, owner);
    assert_eq!(facts[2].target, second.id);
}

#[tokio::test]
async fn factor_recovery_and_revocation_require_their_audit_fact() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use mailrs_core_sidestate::{
        installation::{enrollment, login},
        keys::admin::AUDIT_LOG,
    };

    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    let mut db = Connection::connect(&url).unwrap();
    let owner = initialize(&mut db, "owner").unwrap();
    let old_stream = format!(
        "management:v3:first-factor:{}:{}:revision",
        owner.installation_id, owner.founding_admin_id
    );
    let registered = b"\x03{\"session_generation\":\"original\"}";
    db.pipeline(|p| {
        p.cmd(&[b"XADD", old_stream.as_bytes(), b"7-0", b"state", registered]);
    })
    .unwrap();
    let grant = URL_SAFE_NO_PAD.encode([19; 32]);
    db.set(AUDIT_LOG, b"wrong list type").unwrap();
    assert!(login::revoke_sessions(&mut db, "owner").is_err());
    assert!(enrollment::recover(&mut db, "owner", &grant).is_err());
    assert_eq!(
        login::registered(&mut db, "owner").unwrap().1,
        registered[1..]
    );
    db.del(&[AUDIT_LOG]).unwrap();
    login::revoke_sessions(&mut db, "owner").unwrap();
    assert_ne!(
        login::registered(&mut db, "owner").unwrap().1,
        registered[1..]
    );
    enrollment::recover(&mut db, "owner", &grant).unwrap();
    assert!(login::registered(&mut db, "owner").is_err());
    let facts: Vec<mailrs_core_sidestate::families::audit::AuditFact> = db
        .lrange(AUDIT_LOG, 0, -1)
        .unwrap()
        .iter()
        .map(|bytes| serde_json::from_slice(bytes).unwrap())
        .collect();
    assert_eq!(facts.len(), 2);
    assert_eq!(facts[0].action, "management.factor.recover");
    assert_eq!(facts[1].action, "management.sessions.revoke");
    assert!(
        facts
            .iter()
            .all(|fact| fact.target == owner.founding_admin_id)
    );
}

#[tokio::test]
async fn restored_enrollment_requires_a_new_host_grant_even_during_commit() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use mailrs_core_sidestate::installation::{enrollment, login};

    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    let mut db = Connection::connect(&url).unwrap();
    initialize(&mut db, "owner").unwrap();
    let token = URL_SAFE_NO_PAD.encode([7; 32]);
    let begin = |db: &mut Connection| enrollment::begin(db, "owner", &token, |_| Ok(((), vec![1])));
    enrollment::issue(&mut db, "owner", &token).unwrap();
    login::after_restore(&mut db).unwrap();
    assert_eq!(
        begin(&mut db).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    enrollment::issue(&mut db, "owner", &token).unwrap();
    begin(&mut db).unwrap();
    login::after_restore(&mut db).unwrap();
    assert_eq!(
        enrollment::finish(&mut db, "owner", |_, _, _| panic!("stale ceremony"))
            .unwrap_err()
            .kind(),
        ErrorKind::PermissionDenied
    );

    enrollment::issue(&mut db, "owner", &token).unwrap();
    begin(&mut db).unwrap();
    let result = enrollment::finish(&mut db, "owner", |_, _, _| {
        login::after_restore(&mut Connection::connect(&url)?)?;
        Ok(vec![2])
    });
    assert_eq!(result.unwrap_err().kind(), ErrorKind::PermissionDenied);
    enrollment::issue(&mut db, "owner", &token).unwrap();
    begin(&mut db).unwrap();
    enrollment::finish(&mut db, "owner", |_, _, _| Ok(vec![3])).unwrap();
    assert_eq!(login::registered(&mut db, "owner").unwrap().1, vec![3]);
    login::after_restore(&mut db).unwrap();
    assert_eq!(
        login::registered(&mut db, "owner").unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    enrollment::recover(&mut db, "owner", &token).unwrap();
    begin(&mut db).unwrap();
    enrollment::finish(&mut db, "owner", |_, _, _| Ok(vec![4])).unwrap();
    assert_eq!(login::registered(&mut db, "owner").unwrap().1, vec![4]);
}

#[tokio::test]
async fn an_upgraded_directory_imports_the_founder_once_and_preserves_retirements() {
    use mailrs_core_sidestate::installation::administrators::{create, list, lookup, retire};
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    let mut db = Connection::connect(&url).unwrap();
    let record = initialize(&mut db, "Owner").unwrap();
    let old = format!("management:v3:administrators:{}", record.installation_id);
    let dir = format!("{{admin:audit_log}}:{old}");
    // This stale legacy row has already been imported and retired in v3.
    db.hset(
        old.as_bytes(),
        &[(b"retired" as &[u8], record.founding_admin_id.as_bytes())],
    )
    .unwrap();
    db.hset(dir.as_bytes(), &[(b":imported" as &[u8], b"1" as &[u8])])
        .unwrap();
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let url = url.clone();
            std::thread::spawn(move || list(&mut Connection::connect(&url).unwrap()).unwrap())
        })
        .collect();
    for worker in workers {
        let admins = worker.join().unwrap();
        assert_eq!(admins.len(), 1);
        assert_eq!(admins[0].id, record.founding_admin_id);
        assert_eq!(admins[0].revision, 0);
    }
    assert_eq!(
        create(&mut db, "OWNER").unwrap().id,
        record.founding_admin_id
    );
    assert_eq!(
        lookup(&mut db, "retired").unwrap_err().kind(),
        ErrorKind::NotFound
    );
    assert_eq!(
        retire(&mut db, "owner", &record.founding_admin_id)
            .unwrap_err()
            .kind(),
        ErrorKind::PermissionDenied
    );
}
