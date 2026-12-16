//! Host commands for one account's settings that an operator changes
//! without a passkey session, each written to the audit log as `host`:
//!
//! - `forwards show|set`: the account's local forwards, through the same
//!   function as `PUT /api/admin/accounts/{address}/forwards`
//! - `send-limit show|set|clear`: the account's 24-hour send limit

use std::process::ExitCode;

use mailrs_core_sidestate::families::outbound::send_limit;

use crate::handlers::admin_directory::{LocalForwards, read_targets, write_targets};
use crate::handlers::kevy_util::with_kevy;

const FORWARDS_USAGE: &str = "usage: mailrs-webapi forwards show --owner <address>
       mailrs-webapi forwards set --owner <address> [--to <address>]...   (no --to removes them all)";

const LIMIT_USAGE: &str = "usage: mailrs-webapi send-limit show --owner <address>
       mailrs-webapi send-limit set --owner <address> --messages <n> --recipients <n>
       mailrs-webapi send-limit clear --owner <address>";

/// `--flag value` pairs; a flag in `repeat` may come more than once.
fn flags<'a>(
    args: &'a [String],
    allowed: &[&str],
    repeat: &[&str],
) -> Result<Vec<(&'a str, String)>, String> {
    let mut given: Vec<(&str, String)> = Vec::new();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        if !allowed.contains(&flag.as_str()) {
            return Err(format!("unknown argument {flag}"));
        }
        let value = it.next().ok_or(format!("{flag} needs a value"))?;
        if !repeat.contains(&flag.as_str()) && given.iter().any(|(n, _)| *n == flag) {
            return Err(format!("{flag} given twice"));
        }
        given.push((flag.as_str(), value.trim().to_ascii_lowercase()));
    }
    Ok(given)
}

fn one(given: &[(&str, String)], name: &str) -> Option<String> {
    given
        .iter()
        .find(|(n, v)| *n == name && !v.is_empty())
        .map(|(_, v)| v.clone())
}

fn ended(outcome: Result<(), String>, usage: &str) -> ExitCode {
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}\n{usage}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Forwards {
    Show { owner: String },
    Set { owner: String, to: Vec<String> },
}

fn parse_forwards(args: &[String]) -> Result<Forwards, String> {
    let (verb, rest) = args.split_first().ok_or("no command")?;
    match verb.as_str() {
        "show" => {
            let given = flags(rest, &["--owner"], &[])?;
            let owner = one(&given, "--owner").ok_or("--owner is required")?;
            Ok(Forwards::Show { owner })
        }
        "set" => {
            let given = flags(rest, &["--owner", "--to"], &["--to"])?;
            let owner = one(&given, "--owner").ok_or("--owner is required")?;
            let to = given
                .into_iter()
                .filter(|(n, v)| *n == "--to" && !v.is_empty())
                .map(|(_, v)| v)
                .collect();
            Ok(Forwards::Set { owner, to })
        }
        other => Err(format!("unknown command {other}")),
    }
}

pub(crate) async fn forwards(args: &[String]) -> ExitCode {
    let outcome = async {
        match parse_forwards(args)? {
            Forwards::Show { owner } => {
                let list = read_targets(&owner).map_err(|s| format!("could not read: {s}"))?;
                for t in list.forward_to {
                    println!("{t}");
                }
                Ok(())
            }
            Forwards::Set { owner, to } => {
                let state = crate::WebState::from_env();
                let detail = to.join(",");
                write_targets(&state, "host", &owner, LocalForwards { forward_to: to })
                    .await
                    .map_err(|s| match s.as_u16() {
                        404 => format!("{owner} is not an account"),
                        400 => "every --to must be another account here".to_string(),
                        _ => format!("not written: {s}"),
                    })?;
                eprintln!("forwards of {owner}: [{detail}]");
                Ok(())
            }
        }
    }
    .await;
    ended(outcome, FORWARDS_USAGE)
}

#[derive(Debug, PartialEq, Eq)]
enum Limit {
    Show {
        owner: String,
    },
    Set {
        owner: String,
        limits: send_limit::Limits,
    },
    Clear {
        owner: String,
    },
}

fn parse_limit(args: &[String]) -> Result<Limit, String> {
    let (verb, rest) = args.split_first().ok_or("no command")?;
    let names: &[&str] = match verb.as_str() {
        "set" => &["--owner", "--messages", "--recipients"],
        "show" | "clear" => &["--owner"],
        other => return Err(format!("unknown command {other}")),
    };
    let given = flags(rest, names, &[])?;
    let owner = one(&given, "--owner").ok_or("--owner is required")?;
    let positive = |name: &str| {
        one(&given, name)
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|n| *n > 0)
            .ok_or(format!("{name} must be a positive number"))
    };
    match verb.as_str() {
        "show" => Ok(Limit::Show { owner }),
        "clear" => Ok(Limit::Clear { owner }),
        _ => Ok(Limit::Set {
            owner,
            limits: send_limit::Limits {
                messages: positive("--messages")?,
                recipients: positive("--recipients")?,
            },
        }),
    }
}

pub(crate) async fn send_limit(args: &[String]) -> ExitCode {
    let outcome = async {
        match parse_limit(args)? {
            Limit::Show { owner } => {
                let now = chrono::Utc::now().timestamp();
                let o = owner.clone();
                let (own, limits, (messages, recipients)) = with_kevy(move |c| {
                    Ok((
                        send_limit::override_of(c, &o)?.is_some(),
                        send_limit::limits(c, &o)?,
                        send_limit::used(c, &o, now)?,
                    ))
                })
                .map_err(|s| format!("could not read: {s}"))?;
                println!(
                    "{owner} limit={} messages / {} recipients ({}) used_24h={messages} messages / {recipients} recipients",
                    limits.messages,
                    limits.recipients,
                    if own { "own" } else { "default" },
                );
                Ok(())
            }
            Limit::Set { owner, limits } => {
                ensure_account(&owner).await?;
                let detail = format!(
                    "messages={} recipients={}",
                    limits.messages, limits.recipients
                );
                crate::handlers::audit::record_required("host", "send_limit.set", &owner, &detail)
                    .map_err(|_| "the audit line could not be written; nothing changed".to_string())?;
                let o = owner.clone();
                with_kevy(move |c| send_limit::set_override(c, &o, limits))
                    .map_err(|s| format!("not written: {s}"))?;
                eprintln!("send limit of {owner}: {detail}");
                Ok(())
            }
            Limit::Clear { owner } => {
                crate::handlers::audit::record_required("host", "send_limit.clear", &owner, "")
                    .map_err(|_| "the audit line could not be written; nothing changed".to_string())?;
                let o = owner.clone();
                with_kevy(move |c| send_limit::clear_override(c, &o))
                    .map_err(|s| format!("not written: {s}"))?;
                eprintln!("send limit of {owner}: default");
                Ok(())
            }
        }
    }
    .await;
    ended(outcome, LIMIT_USAGE)
}

async fn ensure_account(owner: &str) -> Result<(), String> {
    let state = crate::WebState::from_env();
    match state.core.get_account_with_hash(owner).await {
        Ok(_) => Ok(()),
        Err(mailrs_core_api::error::CoreApiError::NotFound(_)) => {
            Err(format!("{owner} is not an account"))
        }
        Err(e) => Err(format!("could not check account: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn forwards_set_takes_any_number_of_targets_and_none_clears() {
        assert_eq!(
            parse_forwards(&args(&[
                "set",
                "--owner",
                "Docs@X.test",
                "--to",
                "a@x.test",
                "--to",
                "b@x.test"
            ])),
            Ok(Forwards::Set {
                owner: "docs@x.test".into(),
                to: vec!["a@x.test".into(), "b@x.test".into()],
            })
        );
        assert_eq!(
            parse_forwards(&args(&["set", "--owner", "docs@x.test"])),
            Ok(Forwards::Set {
                owner: "docs@x.test".into(),
                to: vec![]
            })
        );
        assert!(parse_forwards(&args(&["set", "--to", "a@x.test"])).is_err());
        assert!(
            parse_forwards(&args(&[
                "set", "--owner", "a@x.test", "--owner", "b@x.test"
            ]))
            .is_err()
        );
    }

    #[test]
    fn send_limit_set_needs_two_positive_numbers() {
        assert_eq!(
            parse_limit(&args(&[
                "set",
                "--owner",
                "a@x.test",
                "--messages",
                "10",
                "--recipients",
                "50"
            ])),
            Ok(Limit::Set {
                owner: "a@x.test".into(),
                limits: send_limit::Limits {
                    messages: 10,
                    recipients: 50
                },
            })
        );
        assert!(
            parse_limit(&args(&[
                "set",
                "--owner",
                "a@x.test",
                "--messages",
                "0",
                "--recipients",
                "5"
            ]))
            .is_err()
        );
        assert!(parse_limit(&args(&["set", "--owner", "a@x.test", "--messages", "5"])).is_err());
        assert!(parse_limit(&args(&["show", "--owner", "a@x.test", "--messages", "5"])).is_err());
        assert_eq!(
            parse_limit(&args(&["clear", "--owner", "a@x.test"])),
            Ok(Limit::Clear {
                owner: "a@x.test".into()
            })
        );
    }
}
