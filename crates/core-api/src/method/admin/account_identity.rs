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
#[serde(try_from = "IdentityFields")]
pub struct AccountIdentity {
    pub principal_id: UserPrincipalId,
    pub mailbox_id: MailboxResourceId,
}

#[derive(Deserialize)]
struct IdentityFields {
    principal_id: UserPrincipalId,
    mailbox_id: MailboxResourceId,
}

impl TryFrom<IdentityFields> for AccountIdentity {
    type Error = &'static str;

    fn try_from(fields: IdentityFields) -> Result<Self, Self::Error> {
        let user = fields.principal_id.0;
        let resource = fields.mailbox_id.0;
        if user.is_nil() || resource.is_nil() || user == resource {
            return Err("user and mailbox require distinct nonzero IDs");
        }
        Ok(Self {
            principal_id: fields.principal_id,
            mailbox_id: fields.mailbox_id,
        })
    }
}

impl AccountIdentity {
    /// Stable principal and mailbox UUIDs recorded by a protocol credential.
    pub fn credential_owner(self) -> [String; 2] {
        [
            self.principal_id.0.to_string(),
            self.mailbox_id.0.to_string(),
        ]
    }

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
            (Some(user), Some(resource)) => IdentityFields {
                principal_id: UserPrincipalId(
                    Uuid::parse_str(user).map_err(|_| "invalid user principal ID")?,
                ),
                mailbox_id: MailboxResourceId(
                    Uuid::parse_str(resource).map_err(|_| "invalid mailbox resource ID")?,
                ),
            }
            .try_into()
            .map(Some),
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

pub const PATH_ENSURE_ACCOUNT_IDENTITY: &str = "/v1/admin/accounts/{address}/identity";

/// The distinct response field makes an older core ignoring the inventory query fail closed.
#[derive(Serialize, Deserialize)]
pub struct MigrationInventory {
    pub accounts: Vec<super::AccountWire>,
}

pub const PATH_IMPORT_ACCOUNT: &str = "/v1/admin/accounts:import";

#[derive(Serialize, Deserialize)]
pub struct ImportAccount {
    pub active: bool,
    pub address: String,
    pub display_name: String,
    pub password_hash: String,
    pub identity: AccountIdentity,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stored_and_wire_identity_pairs_obey_the_same_constraints() {
        let id = AccountIdentity::generate();
        let user = id.principal_id.0.to_string();
        let mailbox = id.mailbox_id.0.to_string();
        assert_eq!(
            AccountIdentity::from_columns(Some(&user), Some(&mailbox)).unwrap(),
            Some(id)
        );
        assert_eq!(AccountIdentity::from_columns(None, None).unwrap(), None);
        assert!(AccountIdentity::from_columns(Some(&user), None).is_err());
        for invalid in [Uuid::nil().to_string(), user.clone(), "invalid".into()] {
            assert!(AccountIdentity::from_columns(Some(&user), Some(&invalid)).is_err());
            assert!(
                serde_json::from_value::<AccountIdentity>(serde_json::json!({
                    "principal_id": user, "mailbox_id": invalid
                }))
                .is_err()
            );
        }
    }
}
