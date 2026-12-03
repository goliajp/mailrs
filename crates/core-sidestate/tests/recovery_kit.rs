use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use kevy_client::Connection;
use mailrs_core_sidestate::installation::{self, enrollment, login, recovery::*};
use sha2::{Digest, Sha256};
use std::sync::Barrier;

#[tokio::test]
async fn kits_rotate_redeem_once_and_stay_invalid_after_restore() {
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    let mut db = Connection::connect(&url).unwrap();
    let owner = installation::initialize(&mut db, "owner").unwrap();
    let codes: Vec<_> = (0..8).map(|n| format!("{n:064x}")).collect();
    let activation = |generation: u8, previous_epoch| Activation {
        installation: owner.installation_id.clone(),
        founder: owner.founding_admin_id.clone(),
        generation: format!("{generation:032x}"),
        previous_epoch,
        custodian: "a".repeat(64),
        proofs: codes
            .iter()
            .map(|code| {
                Sha256::digest(code.as_bytes())
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect()
            })
            .collect(),
    };
    let mut foreign = activation(1, None);
    foreign.installation = "different".into();
    assert!(activate(&mut db, foreign).is_err());
    activate(&mut db, activation(1, None)).unwrap();
    assert!(activate(&mut db, activation(1, None)).is_err());
    assert_eq!(status(&mut db).unwrap()["remaining"], 8);
    let grant = URL_SAFE_NO_PAD.encode([13; 32]);
    let request = |n: usize, generation: u8| Redemption {
        generation: format!("{generation:032x}"),
        code: codes[n].clone(),
        enrollment_grant: grant.clone(),
    };
    use mailrs_core_sidestate::keys::admin::AUDIT_LOG;
    db.del(&[AUDIT_LOG]).unwrap();
    db.set(AUDIT_LOG, b"invalid").unwrap();
    assert!(redeem(&mut db, request(0, 1)).is_err());
    assert_eq!(status(&mut db).unwrap()["remaining"], 8);
    db.del(&[AUDIT_LOG]).unwrap();
    let mut other = Connection::connect(&url).unwrap();
    let barrier = Barrier::new(2);
    let wins = std::thread::scope(|s| {
        let first = s.spawn(|| {
            barrier.wait();
            redeem(&mut other, request(0, 1)).is_ok()
        });
        barrier.wait();
        usize::from(redeem(&mut db, request(0, 1)).is_ok()) + usize::from(first.join().unwrap())
    });
    assert_eq!(wins, 1);
    assert_eq!(status(&mut db).unwrap()["remaining"], 7);
    assert!(!status(&mut db).unwrap().to_string().contains(&codes[0]));
    enrollment::begin(&mut db, "owner", &grant, |_, _| Ok(((), b"state".to_vec()))).unwrap();
    enrollment::finish(&mut db, "owner", |_, _| Ok(b"verified".to_vec())).unwrap();
    let epoch = login::session_epoch(&mut db, &owner.installation_id).unwrap();
    activate(&mut db, activation(2, epoch.clone())).unwrap();
    assert_ne!(
        login::session_epoch(&mut db, &owner.installation_id).unwrap(),
        epoch
    );
    assert!(redeem(&mut db, request(1, 1)).is_err());
    login::after_restore(&mut db).unwrap();
    assert_eq!(status(&mut db).unwrap()["remaining"], 0);
    assert!(redeem(&mut db, request(1, 2)).is_err());
    assert!(activate(&mut db, activation(3, epoch)).is_err());
}
