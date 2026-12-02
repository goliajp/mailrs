//! Temporary approval for a challenged password login. Codes are scoped
//! to the mailbox and the requesting address. DEL is the one-use claim.
use std::{net::IpAddr, sync::Arc, time::Duration};

use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};

use crate::{
    WebState,
    handlers::{
        compose::{ComposeParts, build_rfc5322},
        kevy_util::with_kevy,
        reset_code, send_queue,
    },
};

const TTL: Duration = Duration::from_secs(600);

pub(super) fn prompt() -> Response {
    Json(serde_json::json!({"requires_totp": true, "factor": "administrator"})).into_response()
}

fn code_key(account: &str, source: IpAddr, code: &str) -> String {
    let digest = Sha256::digest(
        format!(
            "{}\n{}",
            source.to_canonical(),
            reset_code::normalized(code)
        )
        .as_bytes(),
    );
    format!(
        "ag:approval:{}:{}",
        account.to_ascii_lowercase(),
        hex::encode(digest)
    )
}

pub(super) fn valid(
    account: &str,
    source: IpAddr,
    code: &str,
    consume: bool,
) -> Result<bool, StatusCode> {
    if code.len() > 32 {
        return Ok(false);
    }
    let key = code_key(account, source, code);
    with_kevy(|c| {
        Ok(if consume {
            c.del(&[key.as_bytes()])? == 1
        } else {
            c.get(key.as_bytes())?.is_some()
        })
    })
}

/// Only called after verifying the password. At most one message per
/// account per ten-minute clock interval, even across web workers.
pub(super) async fn issue(
    state: &Arc<WebState>,
    account: &str,
    source: IpAddr,
) -> Result<(), StatusCode> {
    let window = crate::handlers::complete::now_secs() / TTL.as_secs() as i64;
    let throttle = format!("ag:approval-rate:{account}:{window}");
    if !with_kevy(|c| {
        let first = c.incr(throttle.as_bytes())? == 1;
        c.expire(throttle.as_bytes(), TTL)?;
        Ok(first)
    })? {
        return Ok(());
    }

    let directory = state.core.list_accounts().await.map_err(super::map_err)?;
    let mut recipients = Vec::new();
    for user in directory.items.into_iter().filter(|a| a.active) {
        match state.core.effective_permissions(&user.address).await {
            Ok(perms) if perms.is_super => recipients.push(user.address),
            Ok(_) | Err(mailrs_core_api::error::CoreApiError::NotFound(_)) => {}
            Err(error) => return Err(super::map_err(error)),
        }
    }
    if recipients.is_empty() {
        tracing::error!("no active super administrator can receive a sign-in approval");
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    let from = std::env::var(crate::login_guard::ALERT_FROM).unwrap_or_else(|_| {
        format!(
            "postmaster@{}",
            account.split_once('@').map_or("localhost", |(_, d)| d)
        )
    });
    let code = reset_code::new_code();
    let key = code_key(account, source, &code);
    let parts = ComposeParts {
        from: from.clone(),
        to: recipients.clone(),
        subject: "Mailrs sign-in approval".into(),
        body: format!(
            "Password sign-in for {account} from {source}. Confirm the request with the account owner through a known channel before sharing this code: {code}\nIt works once from that address for 10 minutes. Ignore unsolicited requests."
        ),
        ..Default::default()
    };
    let (_, message) = build_rfc5322(&parts, &from);
    with_kevy(|c| Ok(c.set_with_ttl(key.as_bytes(), b"1", TTL)?))?;
    send_queue::enqueue_security_alert(&from, &recipients, &message)
}
