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
    mailrs_auth_guard::login::approval_key(account, &hex::encode(digest))
}

pub(super) fn valid(account: &str, source: IpAddr, code: &str) -> Result<bool, StatusCode> {
    if code.len() > 32 {
        return Ok(false);
    }
    let key = code_key(account, source, code);
    with_kevy(|c| Ok(c.del(&[key.as_bytes()])? == 1))
}

/// Only called after verifying the password. At most one message per
/// account per rolling ten-minute interval, even across web workers.
pub(super) async fn issue(
    state: &Arc<WebState>,
    account: &str,
    source: IpAddr,
) -> Result<(), StatusCode> {
    let code = reset_code::new_code();
    let key = code_key(account, source, &code);
    let throttle = format!("ag:approval-cooldown:{}", account.to_ascii_lowercase());
    let reserved = with_kevy(|db| {
        // Honor unexpired delivery reservations from the previous layout.
        let window = crate::handlers::complete::now_secs() / TTL.as_secs() as i64;
        let old = |w| mailrs_auth_guard::login::approval_rate_key(account, w);
        if db.exists(&[old(window).as_bytes(), old(window - 1).as_bytes()])? > 0 {
            return Ok(false);
        }
        let ttl = TTL.as_secs().to_string();
        let reply = db.pipeline(|p| {
            p.cmd(&[
                b"SET",
                throttle.as_bytes(),
                key.as_bytes(),
                b"NX",
                b"EX",
                ttl.as_bytes(),
            ]);
        })?;
        match reply.as_slice() {
            [kevy_client::Reply::Simple(ok)] if ok == b"OK" => Ok(true),
            [kevy_client::Reply::Nil] => Ok(false),
            _ => Err(std::io::Error::other(
                "approval delivery reservation failed",
            )),
        }
    })?;
    if !reserved {
        return Ok(());
    }
    let sent = deliver(state, account, source, &key, &code).await;
    if sent.is_err() {
        with_kevy(|db| {
            db.del(&[key.as_bytes()])?;
            // A late failure may only release its own delivery reservation.
            let script = b"if redis.call('GET',KEYS[1]) == ARGV[1] then return redis.call('DEL',KEYS[1]) end return 0";
            let reply = db.pipeline(|p| {
                p.cmd(&[b"EVAL", script, b"1", throttle.as_bytes(), key.as_bytes()]);
            })?;
            match reply.as_slice() {
                [kevy_client::Reply::Int(0 | 1)] => Ok(()),
                _ => Err(std::io::Error::other("approval delivery cleanup failed")),
            }
        })?;
    }
    sent
}

async fn deliver(
    state: &Arc<WebState>,
    account: &str,
    source: IpAddr,
    key: &str,
    code: &str,
) -> Result<(), StatusCode> {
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
