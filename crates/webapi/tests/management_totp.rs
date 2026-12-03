//! Administrator TOTP and backup codes supplement the same real passkey ceremony.
mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;
use operator::ORIGIN;
use reqwest::Method;
use serde_json::json;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn management_second_factor_is_bound_and_single_use() {
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", ORIGIN);
    }
    let live = live::start(&url).await;
    let (admin, mut passkey) = operator::operator_with_key(&live, &url).await;
    let base = "/api/management/authenticator";
    let (status, setup) = admin
        .call(&live, Method::POST, &format!("{base}/start"), None)
        .await;
    assert_eq!(status, 200, "{setup}");
    let totp = mailrs_webapi::handlers::totp_util::build_totp(
        setup["secret"].as_str().unwrap(),
        "administrator",
    )
    .unwrap();
    let now = chrono::Utc::now().timestamp() as u64;
    let enrollment_code = totp.generate(now).to_string();
    let next_code = totp.generate(now + 30).to_string();
    let (status, reply) = admin
        .call(
            &live,
            Method::POST,
            &format!("{base}/finish"),
            Some(json!({"flow":setup["flow"],"code":enrollment_code})),
        )
        .await;
    assert_eq!(status, 200, "{status}");
    let codes = reply["backup_codes"].as_array().unwrap();
    assert_eq!(codes.len(), 8);
    assert_eq!(
        admin
            .call(&live, Method::GET, "/api/management/session", None)
            .await
            .0,
        401
    );
    for (proof, status) in [
        (None, 401),
        (Some(next_code.as_str()), 204),
        (Some(next_code.as_str()), 401),
        (codes[0].as_str(), 204),
        (codes[0].as_str(), 401),
    ] {
        let response =
            management::assertion_with_code(&live, &mut passkey, ORIGIN, "operator", proof)
                .await
                .send()
                .await
                .unwrap();
        assert_eq!(response.status(), status);
    }
    let response =
        management::assertion_with_code(&live, &mut passkey, ORIGIN, "operator", codes[1].as_str())
            .await
            .send()
            .await
            .unwrap();
    let cookie = management::cookie(&response, "__Host-mailrs_admin");
    let me = live
        .http
        .get(format!("{}/api/management/session", live.base))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    let operator = operator::Operator {
        id: admin.id,
        cookie,
        csrf: me["csrf_token"].as_str().unwrap().to_owned(),
    };
    assert_eq!(
        operator
            .call(
                &live,
                Method::POST,
                &format!("{base}/remove"),
                Some(json!({"code":"invalid"}))
            )
            .await
            .0,
        422
    );
    assert_eq!(
        operator
            .call(&live, Method::GET, "/api/management/session", None)
            .await
            .0,
        200
    );
    assert_eq!(
        operator
            .call(
                &live,
                Method::POST,
                &format!("{base}/remove"),
                Some(json!({"code":codes[2]}))
            )
            .await
            .0,
        204
    );
    assert_eq!(
        management::sign_in(&live, &mut passkey, ORIGIN, "operator")
            .await
            .status(),
        204
    );
    let sessions = live.audit_facts("management.session.create");
    for method in ["passkey", "passkey+totp", "passkey+backup-code"] {
        assert!(
            sessions
                .iter()
                .any(|row| row["detail"] == method && row["actor"] == operator.id)
        );
    }
    for action in ["management.totp.enable", "management.totp.disable"] {
        let facts = live.audit_facts(action);
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0]["actor"], operator.id);
        assert_eq!(facts[0]["detail"], "");
    }
}
