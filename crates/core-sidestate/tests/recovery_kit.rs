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
        owner_id: owner.founding_admin_id.clone(),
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
    enrollment::begin(&mut db, "owner", &grant, |_| Ok(((), b"state".to_vec()))).unwrap();
    enrollment::finish(&mut db, "owner", |_, _, _| Ok(b"verified".to_vec())).unwrap();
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

#[tokio::test]
async fn handoff_requires_two_named_operators_and_a_new_recoverable_kit() {
    use installation::administrators::{create, current_owner, lookup, retire};
    use mailrs_core_sidestate::keys::admin::AUDIT_LOG;
    let (_store, url) = mailrs_test_docker::kevy::kevy_server().await;
    let mut db = Connection::connect(&url).unwrap();
    let record = installation::initialize(&mut db, "first").unwrap();
    let first = &record.founding_admin_id;
    let next = create(&mut db, "second").unwrap();
    let grant = URL_SAFE_NO_PAD.encode([1; 32]);
    enrollment::issue(&mut db, "second", &grant).unwrap();
    enrollment::begin(&mut db, "second", &grant, |_| Ok(((), b"pending".to_vec()))).unwrap();
    enrollment::finish(&mut db, "second", |_, _, _| Ok(b"registered".to_vec())).unwrap();
    let material = |id: &str, n: u32, epoch: Option<String>| Activation {
        installation: record.installation_id.clone(),
        owner_id: id.to_owned(),
        previous_epoch: epoch,
        generation: format!("{n:032x}"),
        custodian: format!("{n:064x}"),
        proofs: (0..8)
            .map(|i| {
                Sha256::digest(format!("{:064x}", n * 10 + i).as_bytes())
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect()
            })
            .collect(),
    };
    activate(&mut db, material(first, 1, None)).unwrap();
    let epoch = login::session_epoch(&mut db, &record.installation_id).unwrap();
    assert!(handoff::begin(&mut db, &next.id, 0, "first", first).is_err());
    let pending = handoff::begin(&mut db, first, 0, "second", &next.id).unwrap();
    assert_eq!(
        handoff::begin(&mut db, first, 0, "second", &next.id)
            .unwrap()
            .id,
        pending.id
    );
    handoff::cancel(&mut db, &next.id, &pending.id).unwrap();
    let offer = handoff::begin(&mut db, first, 0, "second", &next.id).unwrap();
    let proof = format!("{:064x}", 20);
    assert!(handoff::accept(&mut db, &next.id, &offer.id, &proof).is_err());
    handoff::stage(
        &mut db,
        handoff::Stage {
            id: offer.id.clone(),
            kit: material(&next.id, 2, epoch.clone()),
        },
    )
    .unwrap();
    assert!(
        !handoff::status(&mut db)
            .unwrap()
            .to_string()
            .contains(&proof)
    );
    assert!(handoff::accept(&mut db, first, &offer.id, &proof).is_err());
    assert!(handoff::accept(&mut db, &next.id, &offer.id, &"0".repeat(64)).is_err());
    db.del(&[AUDIT_LOG]).unwrap();
    db.set(AUDIT_LOG, b"broken").unwrap();
    assert!(handoff::accept(&mut db, &next.id, &offer.id, &proof).is_err());
    assert_eq!(current_owner(&mut db).unwrap().id, *first);
    assert_eq!(status(&mut db).unwrap()["remaining"], 8);
    db.del(&[AUDIT_LOG]).unwrap();
    let mut other = Connection::connect(&url).unwrap();
    let barrier = Barrier::new(2);
    let wins = std::thread::scope(|s| {
        let a = s.spawn(|| {
            barrier.wait();
            handoff::accept(&mut other, &next.id, &offer.id, &proof).is_ok()
        });
        barrier.wait();
        usize::from(handoff::accept(&mut db, &next.id, &offer.id, &proof).is_ok())
            + usize::from(a.join().unwrap())
    });
    assert_eq!(wins, 1);
    let state = status(&mut db).unwrap();
    assert_eq!(state["owner_id"], next.id);
    assert_eq!(state["founder"], *first);
    assert_eq!(state["owner_revision"], 1);
    assert_eq!(state["remaining"], 7);
    assert_ne!(
        login::session_epoch(&mut db, &record.installation_id).unwrap(),
        epoch
    );
    assert!(retire(&mut db, "second", &next.id).is_err());
    retire(&mut db, "first", first).unwrap();
    assert!(lookup(&mut db, "first").is_err());
    assert_ne!(create(&mut db, "first").unwrap().id, *first);
    let recover = |generation: u32, code: u32| Redemption {
        generation: format!("{generation:032x}"),
        code: format!("{code:064x}"),
        enrollment_grant: grant.clone(),
    };
    assert!(redeem(&mut db, recover(1, 10)).is_err());
    assert!(redeem(&mut db, recover(2, 20)).is_err());
    redeem(&mut db, recover(2, 21)).unwrap();
    enrollment::begin(&mut db, "second", &grant, |admin| {
        assert_eq!(admin.id, next.id);
        Ok(((), b"new".to_vec()))
    })
    .unwrap();
}
