//! Two independent passkey sessions hand over an installation. A mailbox
//! session stays usable through the transition; the old admin sessions expire.
mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use mailrs_core_sidestate::installation::{
    administrators, enrollment,
    recovery::{
        self, Activation, Redemption,
        handoff::{self, Stage},
    },
};
use reqwest::Method;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_recipient_accepts_with_its_own_passkey_and_encrypted_kit_proof() {
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    // SAFETY: the only test in this executable, before either service starts.
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
    }
    let live = live::start(&url).await;
    let discovery: Value = live
        .http
        .get(format!("{}/api/auth/oidc/config", live.base))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        discovery["management_console_url"],
        format!("{}/admin/login", operator::ORIGIN)
    );

    let mut db = kevy_client::Connection::connect(&url).unwrap();
    let owner = operator::operator(&live, &url).await;
    live.add_account("mail@example.test", "mailbox-password")
        .await;
    let mailbox = live.login("mail@example.test", "mailbox-password").await;
    let next = administrators::create(&mut db, "next").unwrap();
    let grant = URL_SAFE_NO_PAD.encode([3; 32]);
    enrollment::issue(&mut db, "next", &grant).unwrap();
    let mut auth =
        management::enroll_named(&live, operator::ORIGIN, "next", &next.id, &grant).await;
    let login = management::sign_in(&live, &mut auth, operator::ORIGIN, "next").await;
    let cookie = management::cookie(&login, "__Host-mailrs_admin");
    let session: Value = live
        .http
        .get(format!("{}/api/management/session", live.base))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let recipient = operator::Operator {
        id: next.id.clone(),
        csrf: session["csrf_token"].as_str().unwrap().into(),
        cookie,
    };
    let path = "/api/management/ownership";
    let offer = json!({"revision":0,"target_id":next.id,"username":"next"});
    assert_eq!(
        live.call(Method::POST, path, &mailbox, Some(offer.clone()))
            .await
            .0,
        401
    );
    assert_eq!(
        recipient
            .call(&live, Method::POST, path, Some(offer.clone()))
            .await
            .0,
        403
    );
    let (status_code, created) = owner.call(&live, Method::POST, path, Some(offer)).await;
    assert_eq!(status_code, 200, "{created}");
    let id = created["id"].as_str().unwrap();
    let path_accept = format!("{path}/{id}/accept");
    let proof = format!("{:064x}", 0);
    let body = json!({"proof":proof});
    assert_eq!(
        recipient
            .call(&live, Method::POST, &path_accept, Some(body.clone()))
            .await
            .0,
        409
    );
    handoff::stage(
        &mut db,
        Stage {
            id: id.into(),
            kit: Activation {
                installation: next.installation_id.clone(),
                owner_id: next.id.clone(),
                previous_epoch: None,
                generation: "1".repeat(32),
                custodian: "2".repeat(64),
                proofs: (0..8)
                    .map(|i| {
                        Sha256::digest(format!("{i:064x}").as_bytes())
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect()
                    })
                    .collect(),
            },
        },
    )
    .unwrap();
    assert_eq!(
        owner
            .call(&live, Method::POST, &path_accept, Some(body.clone()))
            .await
            .0,
        403
    );
    let (status_code, state) = recipient.call(&live, Method::GET, path, None).await;
    assert_eq!(status_code, 200);
    assert_eq!(state["viewer_id"], next.id);
    assert!(!state.to_string().contains(&proof));
    assert_eq!(
        recipient
            .call(&live, Method::POST, &path_accept, Some(body))
            .await
            .0,
        204
    );
    for prior in [&owner, &recipient] {
        assert_eq!(prior.call(&live, Method::GET, path, None).await.0, 401);
    }
    let (status, profile) = live.call(Method::GET, "/api/auth/me", &mailbox, None).await;
    assert_eq!(status, 200);
    assert_eq!(profile["management_session_required"], true);
    assert_eq!(
        profile["management_console_url"],
        format!("{}/admin/login", operator::ORIGIN)
    );
    let login = management::sign_in(&live, &mut auth, operator::ORIGIN, "next").await;
    let state: Value = live
        .http
        .get(format!("{}{path}", live.base))
        .header("cookie", management::cookie(&login, "__Host-mailrs_admin"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(state["owner"]["id"], next.id);
    assert_eq!(state["revision"], 1);
    assert_eq!(state["offer"], Value::Null);

    // The new owner loses the passkey and uses another proof from its activated kit.
    let pending = management::pending_assertion(&live, &mut auth, operator::ORIGIN, "next").await;
    let replacement = URL_SAFE_NO_PAD.encode([19; 32]);
    let redeem = || Redemption {
        generation: "1".repeat(32),
        code: format!("{:064x}", 1),
        enrollment_grant: replacement.clone(),
    };
    recovery::redeem(&mut db, redeem()).unwrap();
    assert!(recovery::redeem(&mut db, redeem()).is_err());
    assert_eq!(pending.send().await.unwrap().status(), 401);
    let prior = management::cookie(&login, "__Host-mailrs_admin");
    assert_eq!(
        live.http
            .get(format!("{}{path}", live.base))
            .header("cookie", prior)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    let mut recovered =
        management::enroll_named(&live, operator::ORIGIN, "next", &next.id, &replacement).await;
    let login = management::sign_in(&live, &mut recovered, operator::ORIGIN, "next").await;
    let cookie = management::cookie(&login, "__Host-mailrs_admin");
    let session: Value = live
        .http
        .get(format!("{}/api/management/session", live.base))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(session["id"], next.id);
    let recovered = operator::Operator {
        id: next.id,
        csrf: session["csrf_token"].as_str().unwrap().into(),
        cookie,
    };
    let (status, offer) = recovered
        .call(
            &live,
            Method::POST,
            path,
            Some(json!({"revision":1,"target_id":owner.id,"username":"operator"})),
        )
        .await;
    assert_eq!(status, 200, "{offer}");
    assert_eq!(offer["from_id"], recovered.id);
    assert_eq!(offer["to_id"], owner.id);
    assert_eq!(
        live.call(Method::GET, "/api/auth/me", &mailbox, None)
            .await
            .0,
        200
    );
}
