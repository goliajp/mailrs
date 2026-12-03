//! Agent-key scopes on the MCP surface.
//!
//! Every tool belongs to one [`ToolCategory`]; [`McpIdentity::check_tool`]
//! runs before every tool call (see `call_tool` in `mod.rs`) and refuses
//! a tool the caller's scopes do not cover. The same vocabulary as REST:
//! `admin` → every tool, `mail:write` → read + write + mock, `mail:read` →
//! read + reading mock mail, `mock` → mock tools, `mock:{ns}` → mock tools on namespace `ns` only.
//! Browser sessions use mailbox permissions. Keys also need an explicit scope.

use rmcp::ErrorData as McpError;
use rmcp::model::JsonObject;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolCategory {
    Read,
    Write,
    Admin,
    Mock,
}

use ToolCategory::{Admin, Read, Write};

/// Every tool whose name does not start with `mock_`. Tools named `mock_*`
/// are [`ToolCategory::Mock`] without an entry here.
const TOOL_CATEGORIES: &[(&str, ToolCategory)] = &[
    ("accept_senders", Write),
    ("add_account_to_group", Admin),
    ("add_alias", Admin),
    ("add_domain", Admin),
    ("add_email_group_member", Admin),
    ("apply_rule", Write),
    ("archive_thread", Write),
    ("audit_list_conversations", Admin),
    ("audit_read_thread", Admin),
    ("cancel_scheduled", Write),
    ("create_account", Admin),
    ("create_email_group", Admin),
    ("create_label", Write),
    ("create_rule", Write),
    ("create_webhook", Admin),
    ("delete_draft", Write),
    ("delete_email_group", Admin),
    ("delete_encryption_key", Write),
    ("delete_label", Write),
    ("delete_rule", Write),
    ("delete_sender_rule", Write),
    ("delete_signature", Write),
    ("delete_template", Write),
    ("delete_thread", Write),
    ("delete_thread_forever", Write),
    ("delete_webhook", Admin),
    ("end_ops_silence", Admin),
    ("get_account_forwards", Admin),
    ("get_account_permissions", Admin),
    ("get_account_send_as", Admin),
    ("get_audit_log", Admin),
    ("get_categories", Read),
    ("get_email_group_members", Admin),
    ("get_fraud_verdict", Read),
    ("get_inbox_metrics", Read),
    ("get_my_permissions", Read),
    ("get_notify_settings", Read),
    ("get_ops_history", Admin),
    ("get_ops_state", Admin),
    ("get_public_key_of", Read),
    ("get_queue", Read),
    ("get_server_info", Read),
    ("get_system_config", Admin),
    ("get_thread_summary", Read),
    ("greylist_local_add", Admin),
    ("greylist_local_remove", Admin),
    ("label_thread", Write),
    ("list_account_agent_keys", Admin),
    ("list_accounts", Admin),
    ("list_admin_queue", Admin),
    ("list_aliases_admin", Admin),
    ("list_auth_events", Admin),
    ("list_callback_numbers", Read),
    ("list_conversations", Read),
    ("list_domains", Admin),
    ("list_drafts", Read),
    ("list_email_groups", Admin),
    ("list_failed_outbound", Admin),
    ("list_greylist_local", Admin),
    ("list_groups", Admin),
    ("list_important_contacts", Read),
    ("list_labels", Read),
    ("list_mailboxes", Read),
    ("list_outbound_paused", Admin),
    ("list_own_encryption_keys", Read),
    ("list_own_scheduled", Read),
    ("list_quarantined", Read),
    ("list_rules", Read),
    ("list_scheduled_outbound", Admin),
    ("list_sender_rules", Read),
    ("list_signatures", Read),
    ("list_templates", Read),
    ("list_webhooks", Admin),
    ("mark_all_read", Write),
    ("mark_thread_read", Write),
    ("mark_thread_unread", Write),
    ("notify_stats", Read),
    ("pin_thread", Write),
    ("preview_rule", Read),
    ("read_thread", Read),
    ("reclassify_sender", Write),
    ("reconcile_maildir", Admin),
    ("release_quarantined", Write),
    ("remove_account", Admin),
    ("remove_account_from_group", Admin),
    ("remove_alias", Admin),
    ("remove_domain", Admin),
    ("remove_email_group_member", Admin),
    ("reply_email", Write),
    ("reschedule_scheduled", Write),
    ("reset_system_config", Admin),
    ("restore_account", Admin),
    ("restore_thread", Write),
    ("resume_outbound_paused", Admin),
    ("retry_queue_message", Admin),
    ("save_draft", Write),
    ("save_signature", Write),
    ("save_template", Write),
    ("search_contacts", Read),
    ("search_conversations", Read),
    ("send_email", Write),
    ("send_scheduled_email", Write),
    ("set_account_forwards", Admin),
    ("set_account_password", Admin),
    ("set_account_send_as", Admin),
    ("set_encryption_key", Write),
    ("set_important_contact", Write),
    ("set_notify_settings", Write),
    ("set_ops_maintenance", Admin),
    ("set_ops_silence", Admin),
    ("set_sender_notify", Write),
    ("set_sender_rule", Write),
    ("set_system_config", Admin),
    ("set_thread_notify", Write),
    ("snooze_thread", Write),
    ("star_thread", Write),
    ("unarchive_thread", Write),
    ("undo_rule_run", Write),
    ("undo_sender_correction", Write),
    ("unlabel_thread", Write),
    ("unpin_thread", Write),
    ("unsnooze_thread", Write),
    ("unstar_thread", Write),
    ("update_label", Write),
];

/// Mock tools a `mock:{ns}` key may not call at all.
const NAMESPACE_MANAGEMENT_TOOLS: &[&str] = &["mock_create_namespace", "mock_delete_namespace"];

/// Mock tool a `mock:{ns}` key may call without a `namespace` argument;
/// the tool itself filters with [`McpIdentity::mock_namespace_allowed`].
const NAMESPACE_LISTING_TOOL: &str = "mock_list_namespaces";

pub(crate) fn tool_category(name: &str) -> Option<ToolCategory> {
    if name.starts_with("mock_") {
        return Some(ToolCategory::Mock);
    }
    TOOL_CATEGORIES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, c)| *c)
}

/// Who an MCP session acts as. `scopes: None` = a browser session; an
/// agent key always has scopes, one without is refused before it gets here.
#[derive(Debug, Clone, Default)]
pub struct McpIdentity {
    pub user: String,
    pub scopes: Option<Vec<String>>,
    /// The session's hash, for the tools that need a recent confirmation;
    /// `None` for an agent key.
    pub session: Option<crate::session::confirm::SessionRef>,
}

impl McpIdentity {
    /// The single scope gate, run before every tool call.
    pub(crate) fn check_tool(&self, name: &str, args: Option<&JsonObject>) -> Result<(), McpError> {
        if self.user.is_empty() {
            return Err(McpError::invalid_request("not authenticated", None));
        }
        let Some(scopes) = &self.scopes else {
            return Ok(());
        };
        let allowed = tool_category(name)
            .is_some_and(|category| scopes.iter().any(|s| scope_allows(s, category, name, args)));
        match allowed {
            true => Ok(()),
            false => Err(McpError::invalid_request(
                "scope does not allow this tool",
                None,
            )),
        }
    }

    /// Whether this caller may touch mock namespace `ns`. Mock tools that
    /// take a namespace other than through a `namespace` argument, or that
    /// list namespaces, must call this.
    pub fn mock_namespace_allowed(&self, ns: &str) -> bool {
        match self.mock_ns_restriction() {
            None => true,
            Some(list) => list.iter().any(|n| n == ns),
        }
    }

    /// Whether this caller may create or delete namespaces.
    pub fn can_manage_namespaces(&self) -> bool {
        self.mock_ns_restriction().is_none()
    }

    fn mock_ns_restriction(&self) -> Option<Vec<String>> {
        match self.scopes.as_deref() {
            Some([]) => Some(Vec::new()),
            Some(scopes) => crate::session::mock_ns_restriction(scopes),
            None if self.user.is_empty() => Some(Vec::new()),
            None => None,
        }
    }
}

fn scope_allows(
    scope: &str,
    category: ToolCategory,
    name: &str,
    args: Option<&JsonObject>,
) -> bool {
    match (scope, category) {
        ("admin", _) => true,
        ("mail:write", Read | Write) => true,
        ("mail:read", Read) => true,
        // as on REST: mail scopes cover the owner's mock mail too
        ("mock" | "mail:write", ToolCategory::Mock) => true,
        ("mail:read", ToolCategory::Mock) => MOCK_READ_TOOLS.contains(&name),
        (_, ToolCategory::Mock) => match scope.strip_prefix("mock:") {
            Some(ns) => mock_ns_tool_allowed(ns, name, args),
            None => false,
        },
        _ => false,
    }
}

const MOCK_READ_TOOLS: &[&str] = &[
    "mock_list_namespaces",
    "mock_list_messages",
    "mock_wait_for_message",
    "mock_read_message",
];

fn mock_ns_tool_allowed(ns: &str, name: &str, args: Option<&JsonObject>) -> bool {
    if NAMESPACE_MANAGEMENT_TOOLS.contains(&name) {
        return false;
    }
    let arg = args
        .and_then(|a| a.get("namespace"))
        .and_then(|v| v.as_str());
    match arg {
        Some(given) => given == ns,
        None => name == NAMESPACE_LISTING_TOOL,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handlers::mcp::MailrsMcpService;

    fn id(scopes: &[&str]) -> McpIdentity {
        McpIdentity {
            user: "u@example.com".into(),
            scopes: Some(scopes.iter().map(|s| s.to_string()).collect()),
            session: None,
        }
    }

    fn ns_args(ns: &str) -> JsonObject {
        let mut m = JsonObject::new();
        m.insert("namespace".into(), ns.into());
        m
    }

    #[test]
    fn every_registered_tool_has_a_category_and_no_entry_is_stale() {
        let registered: std::collections::BTreeSet<String> = MailrsMcpService::tool_router()
            .list_all()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        assert!(registered.len() >= TOOL_CATEGORIES.len());
        for name in &registered {
            assert!(
                tool_category(name).is_some(),
                "{name} has no scope category"
            );
        }
        for (name, _) in TOOL_CATEGORIES {
            assert!(
                registered.contains(*name),
                "{name} is not a registered tool"
            );
            assert!(
                !name.starts_with("mock_"),
                "{name} is covered by the prefix rule"
            );
        }
        assert!(
            TOOL_CATEGORIES.windows(2).all(|w| w[0].0 < w[1].0),
            "table must be sorted and free of duplicates"
        );
    }

    #[test]
    fn only_authenticated_browser_sessions_skip_the_key_scope_gate() {
        let session = McpIdentity {
            user: "u@example.com".into(),
            ..Default::default()
        };
        assert!(session.can_manage_namespaces());
        assert!(!id(&[]).can_manage_namespaces());
        assert!(!McpIdentity::default().can_manage_namespaces());
        for name in ["send_email", "create_account", "mock_create_namespace"] {
            assert!(session.check_tool(name, None).is_ok());
            assert!(id(&[]).check_tool(name, None).is_err());
            assert!(McpIdentity::default().check_tool(name, None).is_err());
        }
    }

    #[test]
    fn category_matrix() {
        let cases: &[(&[&str], &str, bool)] = &[
            (&["mail:read"], "list_conversations", true),
            (&["mail:read"], "send_email", false),
            (&["mail:read"], "list_accounts", false),
            (&["mail:read"], "mock_list_messages", true),
            (&["mail:read"], "mock_send", false),
            (&["mail:write"], "list_conversations", true),
            (&["mail:write"], "send_email", true),
            (&["mail:write"], "create_account", false),
            (&["mail:write"], "mock_send", true),
            (&["admin"], "create_account", true),
            (&["admin"], "send_email", true),
            (&["admin"], "mock_create_namespace", true),
            (&["mock"], "mock_create_namespace", true),
            (&["mock"], "list_conversations", false),
            (&["mock"], "send_email", false),
            (&["mail:read", "mock"], "list_conversations", true),
            (&["mail:read", "mock"], "mock_list_messages", true),
            (&["bogus"], "list_conversations", false),
        ];
        for (scopes, tool, want) in cases {
            let got = id(scopes).check_tool(tool, None).is_ok();
            assert_eq!(got, *want, "{scopes:?} calling {tool}");
        }
    }

    #[test]
    fn mail_read_identity_is_refused_a_write_tool() {
        let err = id(&["mail:read"])
            .check_tool("delete_thread", None)
            .unwrap_err();
        assert_eq!(err.message, "scope does not allow this tool");
        assert_eq!(err.code, rmcp::model::ErrorCode::INVALID_REQUEST);
    }

    #[test]
    fn scoped_identity_is_refused_an_unlisted_tool() {
        assert!(id(&["mail:write"]).check_tool("not_a_tool", None).is_err());
        assert!(id(&["admin"]).check_tool("not_a_tool", None).is_err());
    }

    #[test]
    fn mock_ns_scope_is_held_to_its_namespace() {
        let i = id(&["mock:acme"]);
        let own = ns_args("acme");
        let other = ns_args("other");
        assert!(i.check_tool("mock_list_messages", Some(&own)).is_ok());
        assert!(i.check_tool("mock_list_messages", Some(&other)).is_err());
        assert!(i.check_tool("mock_list_messages", None).is_err());
        assert!(i.check_tool("mock_list_namespaces", None).is_ok());
        assert!(i.check_tool("mock_create_namespace", Some(&own)).is_err());
        assert!(i.check_tool("mock_delete_namespace", Some(&own)).is_err());
        assert!(i.check_tool("list_conversations", None).is_err());
        assert!(i.mock_namespace_allowed("acme"));
        assert!(!i.mock_namespace_allowed("other"));
        assert!(!i.can_manage_namespaces());
    }

    #[test]
    fn mock_scope_reaches_every_namespace() {
        let i = id(&["mock"]);
        assert!(
            i.check_tool("mock_list_messages", Some(&ns_args("x")))
                .is_ok()
        );
        assert!(i.mock_namespace_allowed("anything"));
        assert!(i.can_manage_namespaces());
    }

    /// An MCP admin tool asks what its REST twin asks, from the same table:
    /// every route it names is a declared admin route, and none falls back
    /// to "any admin.* will do".
    #[test]
    fn admin_tools_take_their_permission_from_the_route_table() {
        use crate::handlers::route_permissions::ADMIN_ROUTES;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/handlers/mcp");
        // These tools still authorize their callers against a legacy route.
        // The three personal webhook tools have separate mailbox-ownership tests.
        let expected = std::collections::BTreeMap::from([
            ("add_account_to_group", "/api/admin/groups/{id}/members"),
            ("add_alias", "/api/admin/aliases"),
            ("add_domain", "/api/admin/domains"),
            (
                "add_email_group_member",
                "/api/admin/email-groups/{id}/members",
            ),
            ("create_email_group", "/api/admin/email-groups"),
            ("delete_email_group", "/api/admin/email-groups/{id}"),
            (
                "get_account_permissions",
                "/api/admin/accounts/{address}/groups",
            ),
            (
                "get_email_group_members",
                "/api/admin/email-groups/{id}/members",
            ),
            ("get_system_config", "/api/admin/system-config"),
            ("greylist_local_add", "/api/admin/greylist/local-lists"),
            (
                "greylist_local_remove",
                "/api/admin/greylist/local-lists/{id}",
            ),
            ("list_accounts", "/api/admin/accounts"),
            ("list_aliases_admin", "/api/admin/aliases"),
            ("list_domains", "/api/admin/domains"),
            ("list_email_groups", "/api/admin/email-groups"),
            ("list_greylist_local", "/api/admin/greylist/local-lists"),
            ("list_groups", "/api/admin/groups"),
            ("reconcile_maildir", "/api/admin/reconcile-maildir"),
            (
                "remove_account_from_group",
                "/api/admin/groups/{id}/members",
            ),
            ("remove_alias", "/api/admin/aliases/{id}"),
            ("remove_domain", "/api/admin/domains/{name}"),
            (
                "remove_email_group_member",
                "/api/admin/email-groups/{id}/members",
            ),
            ("reset_system_config", "/api/admin/system-config"),
            ("restore_account", "/api/admin/accounts/{address}/restore"),
            ("retry_queue_message", "/api/admin/queues"),
            ("set_system_config", "/api/admin/system-config"),
        ]);
        let mut found = std::collections::BTreeMap::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if !path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("tools")
            {
                continue;
            }
            let code = std::fs::read_to_string(path).unwrap();
            for function in code.split("async fn ").skip(1) {
                let name = function.split_once('(').unwrap().0.trim();
                for (index, prefix) in function.match_indices("self.require_route(") {
                    let start = index + prefix.len();
                    let args = function[start..].split_once(')').unwrap().0;
                    let template = args.split_once('"').unwrap().1.split_once('"').unwrap().0;
                    assert!(
                        ADMIN_ROUTES.iter().any(|(t, _)| *t == template),
                        "{name}: {template}"
                    );
                    assert!(found.insert(name.to_owned(), template.to_owned()).is_none());
                }
            }
        }
        assert_eq!(
            found
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect::<std::collections::BTreeMap<_, _>>(),
            expected
        );
    }
}
