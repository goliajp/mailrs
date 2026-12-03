//! The machine-to-machine surface: webhook subscriptions.

use crate::types::UserAddress;
use serde::{Deserialize, Serialize};

// ════════════════════════════════════════════════════════════════════
// Wire types — webhook subscriptions
// ════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookSubWire {
    pub id: i64,
    pub account_address: UserAddress,
    pub url: String,
    pub event_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter_sender: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter_thread_id: Option<String>,
    pub signing_secret: String,
    pub active: bool,
    pub created_at: i64,
}

/// Subscription metadata available to inventory callers. The delivery signing
/// key is stored in WebhookSubWire and is returned once at registration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookInventoryItem {
    pub id: i64,
    pub account_address: UserAddress,
    pub url: String,
    pub event_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter_sender: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter_thread_id: Option<String>,
    pub active: bool,
    pub created_at: i64,
}

impl From<WebhookSubWire> for WebhookInventoryItem {
    fn from(row: WebhookSubWire) -> Self {
        Self {
            id: row.id,
            account_address: row.account_address,
            url: row.url,
            event_type: row.event_type,
            filter_sender: row.filter_sender,
            filter_thread_id: row.filter_thread_id,
            active: row.active,
            created_at: row.created_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateWebhookRequest {
    pub account_address: UserAddress,
    pub url: String,
    pub event_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter_sender: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter_thread_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateWebhookResponse {
    pub id: i64,
    pub signing_secret: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookListResponse {
    pub items: Vec<WebhookInventoryItem>,
}

// ════════════════════════════════════════════════════════════════════
// Tests
