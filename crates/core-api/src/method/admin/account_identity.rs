//! The identity of the signing principal and the mailbox it owns. Both survive
//! an address change or restore. A new account receives two new identifiers.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UserPrincipalId(pub Uuid);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MailboxResourceId(pub Uuid);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AccountIdentity {
    pub principal_id: UserPrincipalId,
    pub mailbox_id: MailboxResourceId,
}

impl AccountIdentity {
    pub fn generate() -> Self {
        Self {
            principal_id: UserPrincipalId(Uuid::new_v4()),
            mailbox_id: MailboxResourceId(Uuid::new_v4()),
        }
    }

    /// Decode the two nullable columns of an upgraded directory. Only a
    /// completely absent pair represents a legacy account.
    pub fn from_columns(
        principal: Option<&str>,
        mailbox: Option<&str>,
    ) -> Result<Option<Self>, &'static str> {
        match (principal, mailbox) {
            (None, None) => Ok(None),
            (Some(user), Some(resource)) => Ok(Some(Self {
                principal_id: UserPrincipalId(
                    Uuid::parse_str(user).map_err(|_| "invalid user principal ID")?,
                ),
                mailbox_id: MailboxResourceId(
                    Uuid::parse_str(resource).map_err(|_| "invalid mailbox resource ID")?,
                ),
            })),
            _ => Err("incomplete account identity"),
        }
    }
}

/// Public credential binding returned to an edge revalidating a mailbox session.
#[derive(Debug, Serialize, Deserialize)]
pub struct LoginPrincipal {
    pub active: bool,
    pub identity: Option<AccountIdentity>,
}
