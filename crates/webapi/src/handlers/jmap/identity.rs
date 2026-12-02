//! `Identity/get`: the addresses the account may send as — its own and
//! those it was granted. Masked addresses are not listed; there can be a
//! thousand of them, and the masked-email API is where they are managed.

use std::collections::BTreeMap;

use base64::Engine as _;
use mailrs_jmap::error::JmapMethodError;
use serde_json::{Value, json};

use super::ctx::{Ctx, fail, requested_ids};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// `I` + the address, base64url.
pub fn id(address: &str) -> String {
    format!("I{}", B64.encode(address.to_ascii_lowercase()))
}

/// Index all usable identities. The boolean controls discovery in the From picker.
async fn addresses(ctx: &Ctx) -> Result<BTreeMap<String, bool>, JmapMethodError> {
    let permissions = ctx
        .state
        .core
        .effective_permissions(&ctx.user)
        .await
        .map_err(fail)?;
    let mut addresses = BTreeMap::new();
    for (address, listed) in permissions
        .masks
        .iter()
        .map(|a| (a.as_str(), false))
        .chain(permissions.send_as.iter().map(|a| (a.as_str(), true)))
        .chain(std::iter::once((ctx.user.as_str(), true)))
    {
        let address = address.trim().to_ascii_lowercase();
        if !address.is_empty() {
            addresses.insert(address, listed);
        }
    }
    Ok(addresses)
}

/// A masked identity can be used when the client supplies its exact id.
pub async fn address_of(ctx: &Ctx, identity_id: &str) -> Result<Option<String>, JmapMethodError> {
    Ok(addresses(ctx)
        .await?
        .into_keys()
        .find(|a| id(a) == identity_id))
}

pub async fn get(ctx: &Ctx, args: &Value) -> Result<(String, Value), JmapMethodError> {
    ctx.check_account(args)?;
    let wanted = requested_ids(args);
    let all = addresses(ctx).await?;
    let mut selected: Vec<_> = all
        .iter()
        .filter(|(a, listed)| wanted.as_ref().map_or(**listed, |w| w.contains(&id(a))))
        .map(|(a, _)| a)
        .collect();
    selected.sort_by_key(|a| !a.eq_ignore_ascii_case(&ctx.user));
    let list: Vec<Value> = selected
        .into_iter()
        .map(|a| {
            json!({
                "id": id(a),
                "name": "",
                "email": a,
                "replyTo": null,
                "bcc": null,
                "textSignature": "",
                "htmlSignature": "",
                "mayDelete": false,
            })
        })
        .collect();
    let not_found: Vec<String> = wanted
        .unwrap_or_default()
        .into_iter()
        .filter(|w| !all.keys().any(|a| id(a) == *w))
        .collect();
    let state = format!(
        "{:016x}",
        mailrs_core_api::method::message_index::fnv64(
            serde_json::to_vec(&all).map_err(fail)?.as_slice()
        )
    );
    Ok((
        "Identity/get".into(),
        json!({ "accountId": ctx.user, "state": state, "list": list, "notFound": not_found }),
    ))
}
