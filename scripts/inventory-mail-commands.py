#!/usr/bin/env python3
"""Print the management review inventory for the four socket mail protocols."""
import csv
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
PROTOCOL = "crates/mail-protocols/src"
IMAP = f"{PROTOCOL}/imap"
POP3 = f"{PROTOCOL}/pop3"
SIEVE = f"{PROTOCOL}/managesieve/mod.rs"
SMTP = "crates/smtp-proto/src/session/mod.rs"


def command_arms(path, start, end):
    source = (ROOT / path).read_text()
    first = source.index(start)
    text = source[first:source.index(end, first + len(start))]
    arms = re.findall(r'^\s*((?:b?"[A-Z]+"(?:\s*\|\s*)?)+)(?:\s+if\b[^\n]*)?\s*=>', text, re.M)
    return set(re.findall(r'"([A-Z]+)"', ' '.join(arms)))


def entries(protocol, groups, expected):
    rows = {}
    for commands, context, resource, source in groups:
        if not (ROOT / source).is_file():
            raise ValueError(f"Missing {source}")
        for command in commands.split():
            if command in rows:
                raise ValueError(f"Duplicate {protocol} {command}")
            rows[command] = (protocol, command, context, resource, source)
    if set(rows) != expected:
        raise ValueError(f"{protocol} command mismatch: {sorted(set(rows) ^ expected)}")
    return [rows[key] for key in sorted(rows)]


def inventory():
    imap = command_arms("crates/imap-proto/src/command/parse.rs", "fn parse_command(", "fn parse_select_mailbox(")
    imap |= command_arms(f"{IMAP}/auth.rs", "match verb.to_ascii_uppercase()", "async fn authenticate")
    yield from entries("IMAP", [
        ("CAPABILITY NAMESPACE", "connection", "static capabilities or personal namespace", f"{IMAP}/auth.rs"),
        ("STARTTLS", "upgradeable connection", "TLS transport", f"{IMAP}/auth.rs"),
        ("LOGIN AUTHENTICATE", "login permitted on transport", "primary mailbox or bound device credential", f"{IMAP}/commands.rs"),
        ("NOOP LOGOUT ENABLE", "connection", "connection state and enabled extensions", f"{IMAP}/commands.rs"),
        ("LIST LSUB", "authenticated", "account folder catalog and subscriptions", f"{IMAP}/mailbox.rs"),
        ("CREATE DELETE RENAME", "authenticated", "folder in the account", f"{IMAP}/folders.rs"),
        ("SUBSCRIBE UNSUBSCRIBE", "authenticated", "account folder subscription", f"{IMAP}/folders.rs"),
        ("STATUS", "authenticated", "named folder status", f"{IMAP}/status.rs"),
        ("SELECT EXAMINE", "authenticated", "folder selection and access mode", f"{IMAP}/mailbox.rs"),
        ("GETQUOTA GETQUOTAROOT", "authenticated", "account quota or named folder quota root", f"{IMAP}/query.rs"),
        ("APPEND", "authenticated", "message in named destination folder", f"{IMAP}/append.rs"),
        ("IDLE", "authenticated", "connection; selected folder updates when selected", f"{IMAP}/idle.rs"),
        ("UNSELECT CLOSE", "selected", "selection; CLOSE also expunges in writable mode", f"{IMAP}/mailbox.rs"),
        ("FETCH", "selected", "message content, metadata and implied seen flag", f"{IMAP}/fetch.rs"),
        ("STORE EXPUNGE", "selected", "message flags or deletion from selected folder", f"{IMAP}/store.rs"),
        ("COPY MOVE", "selected", "source messages and destination folder in account", f"{IMAP}/moves.rs"),
        ("SEARCH SORT", "selected", "selected folder message index", f"{IMAP}/query.rs"),
        ("UID", "selected", "UID form of FETCH STORE SEARCH SORT COPY MOVE EXPUNGE", f"{IMAP}/commands.rs"),
    ], imap)
    pop = command_arms(f"{POP3}/mod.rs", "match verb.as_str()", "async fn pass")
    pop |= command_arms(f"{POP3}/maildrop.rs", "match verb", "async fn list")
    yield from entries("POP3", [
        ("CAPA NOOP", "connection", "capabilities or connection liveness", f"{POP3}/mod.rs"),
        ("STLS", "upgradeable connection", "TLS transport", f"{POP3}/mod.rs"),
        ("USER PASS", "login permitted on transport", "primary mailbox or bound device credential", f"{POP3}/mod.rs"),
        ("APOP AUTH", "unsupported", "transport refusal before STLS; otherwise unrecognized", f"{POP3}/mod.rs"),
        ("STAT LIST UIDL", "authenticated", "current maildrop count, sizes and identifiers", f"{POP3}/maildrop.rs"),
        ("RETR TOP", "authenticated", "selected maildrop message or headers and initial lines", f"{POP3}/maildrop.rs"),
        ("DELE", "authenticated", "session-local pending deletion of a maildrop message", f"{POP3}/maildrop.rs"),
        ("RSET QUIT", "connection", "reset pending deletions or commit them on transaction-state QUIT", f"{POP3}/mod.rs"),
    ], pop)
    sieve = command_arms(SIEVE, "match cmd.as_str()", "async fn authenticate")
    yield from entries("ManageSieve", [
        ("CAPABILITY NOOP LOGOUT", "connection", "capabilities or connection state", SIEVE),
        ("STARTTLS", "upgradeable connection", "TLS transport", SIEVE),
        ("AUTHENTICATE", "login permitted on transport", "SASL PLAIN mailbox credential", SIEVE),
        ("CHECKSCRIPT HAVESPACE", "connection", "supplied script syntax or proposed size", SIEVE),
        ("GETSCRIPT LISTSCRIPTS", "authenticated", "account delivery script", SIEVE),
        ("PUTSCRIPT", "authenticated", "validate and store the account delivery script", SIEVE),
        ("SETACTIVE", "authenticated", "acknowledge the current script; empty name clears it", SIEVE),
        ("DELETESCRIPT", "authenticated", "remove account delivery script", SIEVE),
    ], sieve)
    smtp = command_arms("crates/smtp-proto/src/parse/mod.rs", "fn parse_command(", "fn parse_ehlo(")
    yield from entries("SMTP", [
        ("EHLO HELO", "connection", "greeting and transaction state", SMTP),
        ("HELP VRFY NOOP QUIT RSET", "connection", "protocol response or transaction state", SMTP),
        ("STARTTLS", "upgradeable connection", "TLS transport", SMTP),
        ("AUTH", "greeted; login permitted on transport", "submission mailbox or bound device credential", "crates/receiver/src/smtp_session/auth.rs"),
        ("MAIL", "greeted or authenticated", "envelope sender and transaction", SMTP),
        ("RCPT", "open transaction", "envelope recipient in the current transaction", SMTP),
        ("DATA", "accepted recipients", "message delivery or authorized submission", "crates/receiver/src/smtp_session/events/data/mod.rs"),
    ], smtp)


if __name__ == "__main__":
    rows = list(inventory())
    writer = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
    writer.writerow(["protocol", "command", "session_context", "resource_or_effect", "source"])
    writer.writerows(rows)
