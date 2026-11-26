//! The TLS identity shared by the mail protocol listeners.

use std::path::PathBuf;

pub(crate) fn from_env() -> std::io::Result<Option<mailrs_tls_reload::TlsState>> {
    let cert = std::env::var_os("MAILRS_TLS_CERT").map(PathBuf::from);
    let key = std::env::var_os("MAILRS_TLS_KEY").map(PathBuf::from);
    mailrs_tls_reload::watch_configured(cert.as_deref(), key.as_deref(), "fastcore")
}
