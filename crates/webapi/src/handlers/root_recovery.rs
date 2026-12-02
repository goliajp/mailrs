//! The host designates one existing super administrator. A recovery kit can
//! satisfy an account challenge only after that mailbox has proved its password.
use std::sync::Arc;

use axum::http::StatusCode;
use sha2::{Digest, Sha256};

use crate::{WebState, handlers::kevy_util::with_kevy};

const KEY: &[u8] = b"mailrs:root-recovery:v1";

/// Include the creation time so deleting and recreating a mailbox retires the kit.
pub(super) fn principal(address: &str, created_at: i64) -> String {
    format!("{}:{created_at}", address.to_ascii_lowercase())
}

pub(super) fn designated(principal: &str) -> Result<bool, StatusCode> {
    with_kevy(|c| Ok(c.hget(KEY, b"principal")?.as_deref() == Some(principal.as_bytes())))
}

pub(super) fn status(principal: &str) -> Result<Option<serde_json::Value>, StatusCode> {
    with_kevy(|c| {
        let fields = c.hgetall(KEY)?;
        let mut owner_matches = false;
        let mut generation = None;
        let mut remaining = 0;
        for pair in fields.chunks_exact(2) {
            match pair[0].as_slice() {
                b"principal" => owner_matches = pair[1] == principal.as_bytes(),
                b"generation" => generation = String::from_utf8(pair[1].clone()).ok(),
                field if field.starts_with(b"proof:") => remaining += 1,
                _ => {}
            }
        }
        Ok(owner_matches.then(|| {
            serde_json::json!({
                "generation": generation, "remaining": remaining
            })
        }))
    })
}

async fn consume(
    state: &Arc<WebState>,
    address: &str,
    principal: &str,
    code: &str,
) -> Result<bool, StatusCode> {
    if code.len() != 35 || !code.starts_with("MR-") {
        return Ok(false);
    }
    if !designated(principal)? {
        return Ok(false);
    }
    crate::handlers::kevy_util::require_super(state, address).await?;
    let field = format!(
        "proof:{principal}:{}",
        hex::encode(Sha256::digest(code.as_bytes()))
    );
    let used = with_kevy(|c| Ok(c.hdel(KEY, &[field.as_bytes()])? == 1))?;
    if used {
        crate::handlers::audit::record(address, "auth.root_recovery.used", address, "");
    }
    Ok(used)
}

pub(super) async fn for_settings(
    state: &Arc<WebState>,
    user: &str,
) -> Result<Option<serde_json::Value>, StatusCode> {
    let saved = with_kevy(|c| Ok(c.hget(KEY, b"principal")?))?;
    let Some(owner) = saved.and_then(|b| String::from_utf8(b).ok()) else {
        return Ok(None);
    };
    if !owner.rsplit_once(':').is_some_and(|(addr, _)| addr == user) {
        return Ok(None);
    }
    let acct = state
        .core
        .get_account_with_hash(user)
        .await
        .map_err(crate::handlers::admin::map_err)?;
    status(&principal(user, acct.public.created_at))
}

/// Verify a password sign-in or a sensitive action with the same enrolled factors.
pub(crate) async fn password_factor(
    state: &Arc<WebState>,
    account: &mailrs_core_api::method::admin::AccountWire,
    code: Option<&str>,
) -> Result<crate::handlers::totp_util::SecondFactor, StatusCode> {
    use crate::handlers::totp_util::{self, SecondFactor};
    let id = principal(&account.address, account.created_at);
    if let Some(proof) = code.filter(|v| v.starts_with("MR-")) {
        return Ok(if consume(state, &account.address, &id, proof).await? {
            SecondFactor::Passed
        } else {
            SecondFactor::Failed
        });
    }
    let factor = totp_util::second_factor(&account.address, code)?;
    if factor == SecondFactor::NotEnrolled && designated(&id)? {
        return Ok(if code.is_some() {
            SecondFactor::Failed
        } else {
            SecondFactor::Missing
        });
    }
    Ok(factor)
}
