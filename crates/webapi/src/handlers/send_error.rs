//! A failed send as JSON, so a client can tell an oversized form from a
//! core that could not file the copy instead of reading an empty body.

use axum::Json;
use axum::extract::multipart::MultipartError;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use mailrs_core_sidestate::families::outbound::send_limit;

/// The largest request body the web tier takes. Axum's default is 2 MiB,
/// which turns away any form with a sizeable attachment. The message
/// built from a full form, attachments in base64, stays under the SMTP
/// limit the core files sent copies to. The same number bounds a draft's
/// files, so a draft that can be saved can be sent.
pub const MAX_MULTIPART_BODY: usize =
    mailrs_core_sidestate::families::uploads::MAX_ATTACHMENT_BYTES as usize;

#[derive(Debug)]
pub struct SendError {
    status: StatusCode,
    body: serde_json::Value,
    /// Seconds for a `Retry-After` header.
    retry_after: Option<i64>,
}

impl SendError {
    pub fn new(status: StatusCode, error: &str) -> Self {
        Self {
            status,
            body: serde_json::json!({ "error": error }),
            retry_after: None,
        }
    }

    /// A refusal that carries its own JSON body.
    pub fn with_body(status: StatusCode, body: serde_json::Value) -> Self {
        Self {
            status,
            body,
            retry_after: None,
        }
    }

    pub fn retry_after(&self) -> Option<i64> {
        self.retry_after
    }

    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn body(&self) -> &serde_json::Value {
        &self.body
    }

    /// A To, Cc, Bcc, Subject or In-Reply-To with a line break in it.
    pub fn header_line_break() -> Self {
        Self::new(StatusCode::BAD_REQUEST, "header_line_break")
    }

    pub fn too_large() -> Self {
        Self {
            status: StatusCode::PAYLOAD_TOO_LARGE,
            body: serde_json::json!({
                "error": format!(
                    "the message is larger than the {} MiB limit",
                    MAX_MULTIPART_BODY / (1024 * 1024)
                ),
                "limit_bytes": MAX_MULTIPART_BODY,
            }),
            retry_after: None,
        }
    }

    /// 423 `outbound_paused`: the account's outbound mail is paused, and
    /// the message says whom to ask.
    pub fn paused() -> Self {
        Self {
            status: StatusCode::LOCKED,
            body: serde_json::json!({
                "error": "outbound_paused",
                "message": mailrs_auth_guard::password::outbound_paused_notice(),
            }),
            retry_after: None,
        }
    }

    /// 400 `too_many_recipients`: more than one message may carry, the
    /// same ceiling an SMTP session sets.
    pub fn too_many_recipients() -> Self {
        let max = send_limit::MAX_RECIPIENTS_PER_MESSAGE;
        Self::with_body(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": "too_many_recipients",
                "message": format!("a message may have at most {max} recipients (To, Cc and Bcc together)"),
                "limit": max,
            }),
        )
    }

    /// 429 `send_limit_reached`: the account has sent its 24 hours'
    /// worth. `Retry-After` says when this message would fit; a message
    /// with more recipients than the whole ceiling gets none.
    pub fn send_limit(refused: &send_limit::Refused) -> Self {
        let send_limit::Refused {
            exceeded,
            limits,
            retry_after,
        } = *refused;
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            body: serde_json::json!({
                "error": "send_limit_reached",
                "message": format!(
                    "this account may send {} messages to {} recipients in any 24 hours",
                    limits.messages, limits.recipients
                ),
                "exceeded": exceeded.as_str(),
                "limit_messages": limits.messages,
                "limit_recipients": limits.recipients,
                "retry_after": retry_after,
            }),
            retry_after,
        }
    }

    /// A form field that could not be read: too large, or malformed.
    pub fn form(e: MultipartError) -> Self {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
            return Self::too_large();
        }
        Self::new(StatusCode::BAD_REQUEST, &e.body_text())
    }
}

impl From<StatusCode> for SendError {
    fn from(status: StatusCode) -> Self {
        Self::new(status, status.canonical_reason().unwrap_or("error"))
    }
}

impl IntoResponse for SendError {
    fn into_response(self) -> Response {
        let mut response = (self.status, Json(self.body)).into_response();
        if let Some(secs) = self.retry_after {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(secs));
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mailrs_core_api::method::sent;

    #[test]
    fn every_hop_after_the_form_takes_what_a_full_form_becomes() {
        assert_eq!(
            sent::MAX_MESSAGE_BYTES as u64,
            mailrs_smtp_proto::MAX_MESSAGE_SIZE,
            "the core files copies up to the size the SMTP side announces"
        );
        // attachments go into the message in base64, lines of 76 + CRLF
        let message = MAX_MULTIPART_BODY / 57 * 78 + 64 * 1024;
        assert!(message < sent::MAX_MESSAGE_BYTES, "{message}");
        assert!(sent::MAX_REQUEST_BYTES >= sent::MAX_MESSAGE_BYTES.div_ceil(3) * 4);
    }

    #[test]
    fn an_oversized_form_names_the_limit() {
        let e = SendError::too_large();
        assert_eq!(e.status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(e.body["limit_bytes"], MAX_MULTIPART_BODY);
        assert_eq!(
            e.body["error"],
            "the message is larger than the 25 MiB limit"
        );
    }
}
