//! The signed-in account's 24-hour send limit, counted when a submitted
//! message is accepted: the same count web, API and JMAP sends use
//! (`send_limit`). Over the limit the message is refused with a 4xx, so
//! the mail client keeps it and tries again; nothing is queued.

use mailrs_core_sidestate::families::outbound::send_limit;
use mailrs_smtp_proto::response::Response;

use super::super::super::ConnectionContext;
use super::code;

/// `Some(reply)` when `user` may not send this message to `forward_paths`.
pub(super) async fn check(
    user: &str,
    forward_paths: &[String],
    ctx: &ConnectionContext,
    conn_id: u64,
) -> Option<Response> {
    let client = ctx.spam_lists_client.clone()?;
    let mut distinct: Vec<String> = Vec::new();
    for r in forward_paths {
        let r = r.trim().trim_matches(['<', '>']).to_ascii_lowercase();
        if !r.is_empty() && !distinct.contains(&r) {
            distinct.push(r);
        }
    }
    let account = user.to_ascii_lowercase();
    let n = distinct.len() as u64;
    let now = chrono::Utc::now();
    // one message per connection at a time: the connection and the
    // instant keep two entries of the same second apart
    let nonce = format!("smtp{conn_id}.{}", now.timestamp_subsec_nanos());
    let now = now.timestamp();
    let account_c = account.clone();
    let reserved = tokio::task::spawn_blocking(move || {
        client.with_conn(|c| send_limit::reserve(c, &account_c, n, now, &nonce))
    })
    .await;
    let refused = match reserved {
        Ok(Ok(Err(refused))) => refused,
        Ok(Ok(Ok(()))) => return None,
        Ok(Err(e)) => {
            tracing::warn!(event = "send_limit_unreadable", user = %account, error = %e);
            return None;
        }
        Err(e) => {
            tracing::warn!(event = "send_limit_unreadable", user = %account, error = %e);
            return None;
        }
    };
    tracing::warn!(
        event = "send_limit_reached",
        user = %account,
        exceeded = refused.exceeded.as_str(),
        recipients = n,
    );
    Some(reply(&refused))
}

fn reply(refused: &send_limit::Refused) -> Response {
    let limits = refused.limits;
    match refused.retry_after {
        Some(secs) => Response::new(
            451,
            Some(code(4, 7, 1)),
            format!(
                "daily sending limit reached ({} messages, {} recipients in 24 hours), try again in {secs} seconds",
                limits.messages, limits.recipients
            ),
        ),
        None => Response::new(
            552,
            Some(code(5, 5, 3)),
            format!(
                "more recipients than this account may send to in 24 hours ({})",
                limits.recipients
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_with_a_wait_is_temporary_and_one_that_never_fits_is_not() {
        let limits = send_limit::Limits {
            messages: 2,
            recipients: 3,
        };
        let later = reply(&send_limit::Refused {
            exceeded: send_limit::Exceeded::Messages,
            limits,
            retry_after: Some(90),
        });
        assert_eq!(later.code, 451);
        assert!(later.format().contains("try again in 90 seconds"));
        let never = reply(&send_limit::Refused {
            exceeded: send_limit::Exceeded::Recipients,
            limits,
            retry_after: None,
        });
        assert_eq!(never.code, 552);
    }
}
