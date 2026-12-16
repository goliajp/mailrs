//! Commands run on the host with `docker exec`, for what no HTTP route
//! may do.
//!
//! `agent-key create` makes a send-only or read-only key for any account,
//! `agent-key list` shows an account's keys, and `agent-key revoke`
//! removes one. A route that mints keys for other accounts is what a
//! leaked admin key would reach for, so this exists only here, behind
//! access to the host.

use std::process::ExitCode;

const USAGE: &str = "usage: mailrs-webapi agent-key create --owner <address> --scope mail:send|mail:read --name <name>
       mailrs-webapi agent-key list --owner <address>
       mailrs-webapi agent-key revoke --owner <address> --id <id>";

/// The scopes this command grants: neither reaches `/api/admin`, and
/// neither can be turned into a sign-in.
const SCOPES: [&str; 2] = ["mail:send", "mail:read"];

/// `Some` when `args` (without the program name) is a command, with how it
/// ended; `None` when the server should start.
pub async fn run(args: &[String]) -> Option<ExitCode> {
    match args.first().map(String::as_str) {
        Some("agent-key") => Some(agent_key(&args[1..]).await),
        Some("forwards") => Some(super::cli_account::forwards(&args[1..]).await),
        Some("send-limit") => Some(super::cli_account::send_limit(&args[1..]).await),
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Create {
        owner: String,
        name: String,
        scope: &'static str,
    },
    List {
        owner: String,
    },
    Revoke {
        owner: String,
        id: i64,
    },
}

fn parse(args: &[String]) -> Result<Command, String> {
    let Some((verb, flags)) = args.split_first() else {
        return Err(USAGE.into());
    };
    let names: &[&str] = match verb.as_str() {
        "create" => &["--owner", "--scope", "--name"],
        "list" => &["--owner"],
        "revoke" => &["--owner", "--id"],
        _ => return Err(USAGE.into()),
    };
    let mut given: Vec<(&str, String)> = Vec::new();
    let mut it = flags.iter();
    while let Some(flag) = it.next() {
        let Some(name) = names.iter().find(|n| **n == flag.as_str()) else {
            return Err(format!("unknown argument {flag}\n{USAGE}"));
        };
        let Some(value) = it.next() else {
            return Err(format!("{flag} needs a value\n{USAGE}"));
        };
        if given.iter().any(|(n, _)| n == name) {
            return Err(format!("{flag} given twice"));
        }
        given.push((name, value.trim().to_string()));
    }
    let get = |name: &str| {
        given
            .iter()
            .find(|(n, v)| *n == name && !v.is_empty())
            .map(|(_, v)| v.clone())
    };
    let owner = get("--owner").ok_or(USAGE)?.to_ascii_lowercase();
    match verb.as_str() {
        "create" => {
            let scope = match get("--scope") {
                Some(given) => match SCOPES.iter().find(|s| **s == given) {
                    Some(s) => *s,
                    None => {
                        return Err(format!(
                            "scope {given} is not granted here; only {}",
                            SCOPES.join(" or ")
                        ));
                    }
                },
                None => return Err(format!("--scope is required\n{USAGE}")),
            };
            let name = get("--name").ok_or(USAGE)?;
            Ok(Command::Create { owner, name, scope })
        }
        "list" => Ok(Command::List { owner }),
        _ => {
            let id = get("--id")
                .and_then(|v| v.parse::<i64>().ok())
                .ok_or(format!("--id must be a key id\n{USAGE}"))?;
            Ok(Command::Revoke { owner, id })
        }
    }
}

async fn agent_key(args: &[String]) -> ExitCode {
    let command = match parse(args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let outcome = match command {
        Command::Create { owner, name, scope } => create_key(&owner, &name, scope)
            .await
            .map(|secret| println!("{secret}")),
        Command::List { owner } => list_keys(&owner).map(|rows| {
            for row in rows {
                println!("{row}");
            }
        }),
        Command::Revoke { owner, id } => revoke_key(&owner, id).await,
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// Revoke `owner`'s key `id` and record it in the audit log. An unknown
/// key is an error, so a typo does not read as done.
pub async fn revoke_key(owner: &str, id: i64) -> Result<(), String> {
    let owner = owner.to_ascii_lowercase();
    let o = owner.clone();
    let record = crate::handlers::kevy_util::with_kevy(move |c| {
        crate::handlers::apps_keys::revoke_agent_key(c, &o, id)
    })
    .map_err(|_| "could not revoke the key".to_string())?
    .ok_or(format!("{owner} has no key {id}"))?;
    let record: serde_json::Value = serde_json::from_slice(&record).unwrap_or_default();
    let detail = format!(
        "id={id} prefix={} name={}",
        record["prefix"].as_str().unwrap_or(""),
        record["name"].as_str().unwrap_or("")
    );
    crate::handlers::audit::record_required("host", "agent_key.revoke", &owner, &detail)
        .map_err(|_| format!("key {id} was revoked, but the audit line could not be written"))?;
    eprintln!("revoked key {id} of {owner}");
    Ok(())
}

/// `owner`'s keys, one line each: id, name, prefix, scopes, when made.
/// Never the secret, which is not stored.
pub fn list_keys(owner: &str) -> Result<Vec<String>, String> {
    let key = mailrs_core_sidestate::keys::credentials::agent_keys_key(&owner.to_ascii_lowercase());
    let mut rows: Vec<serde_json::Value> = crate::handlers::kevy_util::with_kevy(move |c| {
        crate::handlers::complete::hgetall_values(c, &key)
    })
    .map_err(|_| "could not read the keys".to_string())?
    .into_iter()
    .filter_map(|v| serde_json::from_slice(&v).ok())
    .collect();
    rows.sort_by_key(|r| r["id"].as_i64());
    Ok(rows.iter().map(key_line).collect())
}

fn key_line(r: &serde_json::Value) -> String {
    let made = r["created_at"]
        .as_i64()
        .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
        .map(|t| t.to_rfc3339())
        .unwrap_or_default();
    let scopes: Vec<&str> = r["scopes"]
        .as_array()
        .map(|a| a.iter().filter_map(|s| s.as_str()).collect())
        .unwrap_or_default();
    format!(
        "id={} name={} prefix={} scopes={} created={made}",
        r["id"],
        r["name"].as_str().unwrap_or(""),
        r["prefix"].as_str().unwrap_or(""),
        scopes.join(","),
    )
}

/// Make a `scope` key for `owner`, an account, and record it in the audit
/// log; the secret. Reads the core and kevy addresses from the
/// environment, as the server does.
pub async fn create_key(owner: &str, name: &str, scope: &str) -> Result<String, String> {
    let owner = owner.to_ascii_lowercase();
    let state = crate::WebState::from_env();
    let identity = match state.core.login_principal(&owner).await {
        Ok(p) if p.active => p.identity,
        Ok(_)
        | Err(
            mailrs_core_api::error::CoreApiError::Forbidden
            | mailrs_core_api::error::CoreApiError::NotFound(_),
        ) => return Err(format!("{owner} is not an active account")),
        Err(e) => return Err(format!("could not check account: {e}")),
    };
    let (o, n) = (owner.clone(), name.to_string());
    let (id, secret) = crate::handlers::kevy_util::with_kevy(move |c| {
        crate::handlers::apps_keys::mint_agent_key(c, &o, identity, &n, &[scope.to_string()], None)
    })
    .map_err(|_| "could not write the key".to_string())?;
    let detail = format!("id={id} prefix={} name={name} scope={scope}", &secret[..8]);
    if crate::handlers::audit::record_required("host", "agent_key.create", &owner, &detail).is_err()
    {
        // unrecorded, so it must not work
        let o = owner.clone();
        let revoked = crate::handlers::kevy_util::with_kevy(move |c| {
            crate::handlers::apps_keys::revoke_agent_key(c, &o, id)
        });
        return Err(format!(
            "the audit line could not be written; key {id} {}",
            match revoked {
                Ok(_) => "was revoked",
                Err(_) => "could NOT be revoked, remove it from the key list",
            }
        ));
    }
    eprintln!("created key {id} ({}) for {owner}", &secret[..8]);
    Ok(secret)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn create_takes_an_owner_a_name_and_the_send_or_read_scope() {
        assert_eq!(
            parse(&args(&[
                "create",
                "--owner",
                "LiHao@golia.jp",
                "--scope",
                "mail:send",
                "--name",
                "weekly report",
            ])),
            Ok(Command::Create {
                owner: "lihao@golia.jp".into(),
                name: "weekly report".into(),
                scope: "mail:send",
            })
        );
        assert_eq!(
            parse(&args(&[
                "create",
                "--owner",
                "a@x",
                "--scope",
                "mail:read",
                "--name",
                "reader",
            ])),
            Ok(Command::Create {
                owner: "a@x".into(),
                name: "reader".into(),
                scope: "mail:read",
            })
        );
        for refused in [
            args(&[
                "create",
                "--owner",
                "a@x",
                "--scope",
                "mail:write",
                "--name",
                "n",
            ]),
            args(&[
                "create", "--owner", "a@x", "--scope", "admin", "--name", "n",
            ]),
            args(&[
                "create",
                "--owner",
                "a@x",
                "--scope",
                "mail:read,mail:send",
                "--name",
                "n",
            ]),
            args(&["create", "--owner", "a@x", "--name", "n"]),
            args(&["create", "--owner", "a@x", "--scope", "mail:send"]),
            args(&["create", "--scope", "mail:send", "--name", "n"]),
            args(&["create", "--owner", "a@x", "--scope", "mail:send", "--name"]),
            args(&[
                "create",
                "--owner",
                "a@x",
                "--owner",
                "b@x",
                "--scope",
                "mail:send",
                "--name",
                "n",
            ]),
            args(&[
                "create",
                "--owner",
                "a@x",
                "--scope",
                "mail:send",
                "--name",
                "n",
                "--x",
            ]),
            args(&[
                "create",
                "--owner",
                "a@x",
                "--scope",
                "mail:send",
                "--id",
                "1",
            ]),
            args(&["delete", "--owner", "a@x"]),
            args(&[]),
        ] {
            assert!(parse(&refused).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn list_takes_only_an_owner() {
        assert_eq!(
            parse(&args(&["list", "--owner", "A@x"])),
            Ok(Command::List {
                owner: "a@x".into()
            })
        );
        for refused in [
            args(&["list"]),
            args(&["list", "--owner", "a@x", "--id", "1"]),
        ] {
            assert!(parse(&refused).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn a_key_line_never_carries_more_than_the_prefix() {
        let line = key_line(&serde_json::json!({
            "id": 7,
            "name": "devops-read",
            "credential_id": "c-0b1f",
            "prefix": "mk_ab12c",
            "scopes": ["mail:read"],
            "created_at": 0,
        }));
        assert_eq!(
            line,
            "id=7 name=devops-read prefix=mk_ab12c scopes=mail:read created=1970-01-01T00:00:00+00:00"
        );
    }

    #[test]
    fn revoke_takes_an_owner_and_a_numeric_id() {
        assert_eq!(
            parse(&args(&[
                "revoke",
                "--owner",
                "Insight-Report@golia.jp",
                "--id",
                "1"
            ])),
            Ok(Command::Revoke {
                owner: "insight-report@golia.jp".into(),
                id: 1,
            })
        );
        for refused in [
            args(&["revoke", "--owner", "a@x"]),
            args(&["revoke", "--id", "1"]),
            args(&["revoke", "--owner", "a@x", "--id", "mk_cf27c"]),
            args(&["revoke", "--owner", "a@x", "--id", "1", "--name", "n"]),
            args(&["revoke", "--owner", "a@x", "--id", "1", "--id", "2"]),
        ] {
            assert!(parse(&refused).is_err(), "{refused:?}");
        }
    }
}
