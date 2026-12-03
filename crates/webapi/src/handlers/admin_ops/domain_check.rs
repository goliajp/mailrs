//! POST /api/admin/domains/{name}/check — MX, SPF, DKIM and DMARC for one
//! domain, as the list of checks the domain page renders.
//!
//! This half asks DNS; `report.rs` judges what came back.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};

use crate::WebState;

mod report;
mod signer;
use report::{DomainCheckReport, Lookup, Lookups, build_report};
use signer::{DkimSigning, Signing};

fn from_result<T>(
    r: Result<T, hickory_resolver::net::NetError>,
    f: impl FnOnce(T) -> Vec<String>,
) -> Lookup {
    match r {
        Ok(v) => Lookup::Found(f(v)),
        Err(e) if e.is_no_records_found() => Lookup::Missing,
        Err(e) => Lookup::Failed(e.to_string()),
    }
}

async fn txt(r: &hickory_resolver::TokioResolver, name: &str) -> Lookup {
    from_result(r.txt_lookup(name).await, |l| {
        l.answers()
            .iter()
            .filter_map(|record| match &record.data {
                hickory_resolver::proto::rr::RData::TXT(txt) => Some(txt.to_string()),
                _ => None,
            })
            .collect()
    })
}

pub(crate) async fn check_domain_dns(
    State(state): State<Arc<WebState>>,
    axum::Extension(admin): axum::Extension<
        crate::handlers::management_login::ManagementAdministrator,
    >,
    Path(name): Path<String>,
) -> Result<Json<DomainCheckReport>, StatusCode> {
    if !admin.scope.permits_domain(&name) {
        return Err(StatusCode::FORBIDDEN);
    }
    if admin.scope != mailrs_core_api::management::ManagementScope::Instance {
        let directory = state
            .core
            .list_domains()
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        if !directory
            .items
            .iter()
            .any(|d| d.name.eq_ignore_ascii_case(&name))
        {
            return Err(StatusCode::NOT_FOUND);
        }
    }
    let resolver = hickory_resolver::TokioResolver::builder_tokio()
        .and_then(|b| b.build())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let published =
        crate::handlers::kevy_util::with_kevy(mailrs_core_sidestate::families::dkim_signers::read)?;
    let mut dkim_signer =
        signer::finding(published.as_ref(), DkimSigning::from_env().as_ref(), &name);
    dkim_signer.restrict_to(&admin.scope);
    let dkim = match &dkim_signer.signing {
        Signing::By(s) if s.aligns_with(&name) => {
            txt(
                &resolver,
                &format!("{}._domainkey.{}", s.selector, s.domain),
            )
            .await
        }
        Signing::Unknown => Lookup::NotAsked(
            "MAILRS_DKIM_DOMAIN or MAILRS_DKIM_SELECTOR is not set on webapi".into(),
        ),
        _ => Lookup::NotAsked(format!("{name} has no aligned signature to look up")),
    };
    let mx = from_result(resolver.mx_lookup(&name).await, |l| {
        l.answers()
            .iter()
            .filter_map(|record| match &record.data {
                hickory_resolver::proto::rr::RData::MX(mx) => Some(format!(
                    "{} {}",
                    mx.preference,
                    mx.exchange.to_utf8().trim_end_matches('.')
                )),
                _ => None,
            })
            .collect()
    });
    let lookups = Lookups {
        mx,
        spf: txt(&resolver, &name).await,
        dkim_signer,
        dkim,
        dmarc: txt(&resolver, &format!("_dmarc.{name}")).await,
    };
    let now = crate::handlers::complete::now_secs();
    Ok(Json(build_report(&name, now, &lookups)))
}
