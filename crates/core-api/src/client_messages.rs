//! Message, mailbox and analysis RPCs.

use crate::client::Client;
use crate::error::{ApiResult, CoreApiError};
use crate::method;

impl Client {
    /// POST /v1/users/{user}/threads/{thread_id}/messages — deliver a
    /// message whose metadata is given rather than read from its bytes.
    pub async fn deliver_message(
        &self,
        user: &str,
        thread_id: &str,
        req: &method::thread::DeliverMessageRequest,
    ) -> ApiResult<method::thread::DeliverMessageResponse> {
        let path = format!(
            "/v1/users/{}/threads/{}/messages",
            Self::enc(user),
            Self::enc(thread_id)
        );
        self.post_authed_json(path, req, "deliver_message").await
    }

    /// POST /v1/users/{user}/sent — file the user's own copy of a message
    /// just queued for sending.
    pub async fn file_sent(
        &self,
        user: &str,
        message: &[u8],
        recipients: &[String],
    ) -> ApiResult<method::sent::FileSentResponse> {
        let path = format!("/v1/users/{}/sent", Self::enc(user));
        let req = method::sent::FileSentRequest::new(message, recipients);
        self.post_authed_json(path, &req, "file_sent").await
    }

    /// POST /v1/users/{user}/sent with `imported` — file a Sent message an
    /// import brings over; unlike a send, it stops at the quota (507).
    pub async fn file_imported_sent(
        &self,
        user: &str,
        message: &[u8],
        recipients: &[String],
    ) -> ApiResult<method::sent::FileSentResponse> {
        let path = format!("/v1/users/{}/sent", Self::enc(user));
        let req = method::sent::FileSentRequest::imported(message, recipients);
        self.post_authed_json(path, &req, "file_imported_sent")
            .await
    }

    /// POST /v1/users/{user}/import — file a message brought over from
    /// another mailbox into INBOX, unread, without running delivery.
    pub async fn import_message(
        &self,
        user: &str,
        message: &[u8],
        fraud_verdict: Option<String>,
    ) -> ApiResult<method::sent::FileSentResponse> {
        let path = format!("/v1/users/{}/import", Self::enc(user));
        let req = method::import::ImportMessageRequest::new(message, fraud_verdict);
        self.post_authed_json(path, &req, "import_message").await
    }

    /// POST /v1/users/{user}/senders:accept — accept first contacts.
    pub async fn accept_senders(
        &self,
        user: &str,
        req: &method::senders::AcceptSendersRequest,
    ) -> ApiResult<method::senders::AcceptSendersResponse> {
        let path = format!("/v1/users/{}/senders:accept", Self::enc(user));
        self.post_authed_json(path, req, "accept_senders").await
    }

    /// GET /v1/users/{user}/mailboxes
    pub async fn list_mailboxes(
        &self,
        user: &str,
    ) -> ApiResult<method::mailbox::ListMailboxesResponse> {
        let path = format!("/v1/users/{}/mailboxes", Self::enc(user));
        self.get_authed(path, "list_mailboxes").await
    }

    pub async fn folder_status(&self, user: &str) -> ApiResult<Vec<method::mailbox::FolderStatus>> {
        let path = format!("/v1/users/{}/folder-status", Self::enc(user));
        self.get_authed(path, "folder_status").await
    }

    /// Mailbox listing with the number of stored messages across folders.
    pub async fn mailbox_totals(
        &self,
        user: &str,
    ) -> ApiResult<method::mailbox::ListMailboxesResponse> {
        let path = format!(
            "/v1/users/{}/mailboxes?count_messages=true",
            Self::enc(user)
        );
        self.get_authed(path, "mailbox_totals").await
    }

    /// GET /v1/users/{user}/messages/by-uid/{uid} — fastcore-native
    /// variant. Resolves through the per-user uid index instead of a
    /// per-mailbox scan. Preferred when the caller already knows the
    /// user (webapi does).
    pub async fn get_message_by_uid_for_user(
        &self,
        user: &str,
        uid: u32,
    ) -> ApiResult<method::message::MessageWire> {
        let path = format!("/v1/users/{}/messages/by-uid/{uid}", Self::enc(user));
        self.get_authed(path, "get_message_by_uid_for_user").await
    }

    /// GET /v1/users/{user}/messages/by-uid/{uid}/invite — the typed
    /// invitation this message carries, as JSON, or 404 when it carries
    /// none.
    ///
    /// Returned untyped because the shape is `mailrs_ical::ParsedInvite`
    /// and the caller hands it straight to the browser; re-declaring it
    /// here would buy nothing and add a second place for it to drift.
    pub async fn get_invite(&self, user: &str, uid: u32) -> ApiResult<serde_json::Value> {
        let path = format!("/v1/users/{}/messages/by-uid/{uid}/invite", Self::enc(user));
        self.get_authed(path, "get_invite").await
    }

    /// GET /v1/users/{user}/messages/by-message-id/{message_id} —
    /// resolve a MessageWire from its RFC 5322 Message-ID. Used by
    /// webapi's `/api/mail/send` when the compose request carries
    /// `forward_message_id` and needs to read the original .eml to
    /// inline its body into the forward.
    pub async fn find_by_message_id_for_user(
        &self,
        user: &str,
        message_id: &str,
    ) -> ApiResult<method::message::MessageWire> {
        let path = format!(
            "/v1/users/{}/messages/by-message-id/{}",
            Self::enc(user),
            Self::enc(message_id),
        );
        self.get_authed(path, "find_by_message_id_for_user").await
    }

    /// POST /v1/users/{user}/messages/{uid}/flags — patch a message's
    /// flag bitmask. Fastcore reconciles the thread's has_unread zset
    /// when `\Seen` toggles.
    pub async fn set_message_flags(
        &self,
        user: &str,
        uid: u32,
        req: &method::admin::SetMessageFlagsRequest,
    ) -> ApiResult<()> {
        let path = format!("/v1/users/{}/messages/{}/flags", Self::enc(user), uid);
        self.post_authed_json(path, req, "set_message_flags").await
    }

    /// GET /v1/users/{user}/messages/index — every message of the user's,
    /// compactly. With `known` (the ETag of an index the caller holds),
    /// `Ok(None)` means it is still current and nothing was sent.
    pub async fn message_index(
        &self,
        user: &str,
        known: Option<&str>,
    ) -> ApiResult<Option<(String, method::message_index::MessageIndex)>> {
        const CONTEXT: &str = "message_index";
        let path = format!("/v1/users/{}/messages/index", Self::enc(user));
        let mut req = self
            .inner
            .get(self.url(&path))
            .bearer_auth(&self.auth_bearer);
        if let Some(tag) = known {
            req = req.header(reqwest::header::IF_NONE_MATCH, format!("\"{tag}\""));
        }
        let resp = req
            .send()
            .await
            .map_err(|e| crate::client::transport(CONTEXT, e))?;
        if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Self::map_status_unit(resp, CONTEXT).await.map(|()| None);
        }
        let body = resp
            .bytes()
            .await
            .map_err(|e| CoreApiError::Internal(format!("{CONTEXT} read: {e}")))?;
        let index = method::message_index::MessageIndex::decode(&body)
            .ok_or_else(|| CoreApiError::Internal(format!("{CONTEXT} decode")))?;
        Ok(Some((method::message_index::etag(&body), index)))
    }
}
