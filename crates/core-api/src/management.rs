//! Scope of a named administrator, independent of mailbox permissions.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ManagementScope {
    Instance,
    Domains { domains: BTreeSet<String> },
}

impl ManagementScope {
    pub fn permits_domain(&self, name: &str) -> bool {
        match self {
            Self::Instance => true,
            Self::Domains { domains } => domains.contains(&name.to_ascii_lowercase()),
        }
    }
}
