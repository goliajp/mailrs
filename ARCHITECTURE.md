# Architecture

Mailrs is a Rust workspace that provides SMTP, IMAP, POP3, JMAP,
ManageSieve, CalDAV/CardDAV, REST and MCP APIs, and a web client.
The hosted deployment runs seven Mailrs processes from one image alongside
a shared Kevy server. Its mailbox core stores metadata in embedded Kevy
and message bodies in Maildir.

Self-hosted installations use the same mailbox storage by default. An
administrator can select PostgreSQL 18 for mailbox metadata during setup.
Both configurations use Maildir for message bodies and shared Kevy for
sessions and outbound queues.
[PostgreSQL installation and recovery guide](deploy/self-host/README.md#optional-postgresql-18-mailbox-storage).

## The running system

```
                 :25 :465 :587                       :143 :993 :110 :995 :4190
                       │                                        │
 internet ──► receiver ──spool files──► fastcore ◄──── IMAP / POP3 / ManageSieve clients
                 │   "spooled" event ──►   │  ▲
                 │                         │  │ core-api (HTTP :3301)
                 │                         │  │
                 ▼                         ▼  │
            ┌──────────────── kevy-server ────┴─────────┐         webapi ◄── browser, apps,
            │ sessions, queues, side state, change feed │◄────────┘          MCP agents (:3100)
            └───────────────────────────────────────────┘
                                ▲
                       fastcore-sender ──► remote MX (DKIM-signed)
```

All the mailrs processes are the same image (`Dockerfile`) started with a
different entrypoint (`deploy/docker-compose.prod.yml`).

| process | binary | crate | what it does |
|---|---|---|---|
| receiver | `mailrs-receiver` | `crates/receiver` | Accepts SMTP on 25 (STARTTLS), 465 (implicit TLS) and 587 (submission). Runs the inbound pipeline — rate limits, PTR, DNSBL, greylisting, SPF/DKIM/DMARC/ARC, Bayes, scripted fraud rules, content scan, and the screening rules over reputation and attachment facts (reported, not yet acted on) — and refuses unknown local recipients at RCPT by asking fastcore. Accepted mail is written to the spool with its envelope; nothing else. Every ten seconds it publishes its counters, including the DANE check of its own port 25: the `3 1 1` record of the certificate it serves and of the key due to replace it, against what DNS publishes. |
| fastcore | `mailrs-fastcore` | `crates/fastcore` | Owns the mailbox. Drains the spool (alias and group resolution, Sieve, delivery into Maildir), threads and indexes every message, serves the core-api to the other processes, and runs IMAP, POP3 and ManageSieve. Also the background work: maildir self-heal, bounce filing, attachment text and OCR, remote image prefetch, snooze, the Trash purge, sender retention rules, push notifications (APNs and Web Push), report ingestion, re-judging stored mail when a reputation observation or the rules change, sealing the audit log into a hash chain, AOF compaction. |
| webapi | `mailrs-webapi` | `crates/webapi` | The HTTP surface: REST for the web client and the iOS/Android apps, JMAP, CalDAV/CardDAV, OIDC sign-in, the MCP server, and the `/api/events` WebSocket. Serves the web client's static files. Holds no mailbox state of its own; it asks fastcore over core-api. |
| fastcore-sender | `mailrs-fastcore-sender` | `crates/fastcore` (bin) | Takes outbound jobs off a kevy queue, DKIM-signs, delivers over MX with STARTTLS and MTA-STS, retries with backoff for up to five days, and queues a DSN back for fastcore to file when delivery fails for good. |
| backup | `mailrs-backup` | `crates/backup` | Once a day, a tar of fastcore's kevy, the maildir, kevy-server's data and the DKIM keys, zstd-compressed and encrypted to an age public key, into a host directory; two are kept, and `last.json` records each run. Reads every store read-only and opens none of them: an AOF is copied as the prefix it had when the run began. `mailrs-backup restore` unpacks one with the private key. |
| fetch | `mailrs-fetch` | `crates/fetch` | Fetches the remote images of arriving mail for fastcore, which keeps them per user under `/data/image-cache` for webapi to serve; the web client never loads an image from where a message points. Refuses every non-public address, resolves once and connects to the address it checked, follows at most three redirects, and re-encodes what it brings back. Holds no secret but its own ops report key, and shares a network with fastcore only, whose relay passes its ops reports on. |
| ops | `mailrs-ops` | `crates/ops` | The operations daemon. Reads fastcore's and webapi's health over HTTP every minute, takes the signed start, ready and heartbeat reports the other processes push (`crates/ops-report`), and keeps a state per alert rule in its own SQLite file on its own volume: ok, pending, firing, recovering, or unknown when a source cannot be read. Notifies by webhook, an ntfy-style push and an external SMTP relay, never through this server's own outbound queue, and sends a heartbeat to an outside "alert when silent" check after every completed round. It never connects to kevy-server and mounts no mail data. `mailrs-ops status` inside its container shows the alerts. |
| kevy-server | — | `ghcr.io/goliajp/kevy` | The network key-value store the others share. |

fastcore (and the SQL core, which runs the same attachment-text worker
from `mailrs-intake`) starts `mailrs-fastcore-ocr` as a short-lived child
process per attachment that needs OCR, with its own memory and CPU limits.
The receiver keeps one `mailrs-parse-worker` child, fastcore and the SQL
core two each (`crates/parse-worker`), and they read untrusted message bytes
in them:
HTML to text, what attachments hold, Bayes tokens, report decompression,
Office and PDF text (the last two in a worker started per attachment). A
worker that dies, loops past its time limit or answers nonsense costs the
message those readings, never the message: it is delivered, and on the
receive path the failure is a scored fact for the fraud rules.
`mailrs-fraud-check` (from `crates/fraud-lua`) is a command-line tool in
the same image for validating and comparing fraud rule files before they
are swapped in.

## Where state lives

| state | where | written by |
|---|---|---|
| Mail bodies | Maildir files under `MAILRS_MAILDIR`, one directory per mailbox, Maildir++ subfolders for Sent, Drafts, Junk… | fastcore: delivery, and the Sent copy of what a user sends |
| Threads, messages, per-user rows, UIDs, flags, the search index | fastcore's embedded kevy store (`MAILRS_KEVY_DATA_DIR`), AOF + snapshots | fastcore only; every other process goes through core-api |
| Sessions, outbound queue, bounce queue, aliases, Sieve scripts, contacts, calendars and address books, drafts, audit log, Bayes and triage corpora, greylist and rate-limit state, sender lists | `kevy-server` | whichever process owns the feature; most keys more than one process touches are defined in `crates/core-sidestate` |
| Inbound spool | `MAILRS_SPOOL_ROOT/incoming/` | receiver writes, fastcore drains |
| What the drain was doing with each spool file (attempts, recipients served), and files it set aside: `attempts/` and `quarantine/` (a file the process died on three times, with a `.json` record; move it back to `incoming/new/` to deliver it), `unresolved/` (no recipient for a week) | beside `incoming/` under `MAILRS_SPOOL_ROOT` | the drain of either core |
| Per-mailbox files beside the mail: `dovecot-uidlist`, `dovecot-keywords`, a thread-state log | the mailbox's Maildir directory | fastcore |
| The fact ledger: per recipient and message, where it came from, the hosts it links to, the attachments it carries, the verdict it got and the rules behind it; correspondence per pair of addresses | fastcore's embedded kevy (`ledger_*` tables, `L:v:` and `L:r:` keys) | fastcore: at delivery, and again when stored mail is re-judged |
| Team inboxes: which members' conversations are one team conversation, assignments, internal notes, reply claims | `kevy-server`, `shared:{group}:*` | webapi and fastcore |
| Audit log and its hash chain | `kevy-server`; a copy of the chain in `MAILRS_AUDIT_REPLICA_DIR` when set | every process appends; fastcore alone seals |
| Reputation observations and screening reports | `kevy-server`, `screening:*` | receiver, and webapi (failed sign-ins, an operator recording an incident) |
| The payment accounts (IBANs, Japanese bank accounts) each sender has given each reader. Only a hash of each account is kept: that keeps account numbers out of plain text, but does not stop someone who can read kevy and is willing to try every 7-digit number | `kevy-server`, `mailrs:payacct:*` | delivery (the message's text) and fastcore (the attachments' text) |

The two kevy stores are not interchangeable. Mailbox data is in fastcore's
embedded store and nothing else opens it; a handler that needs it calls
core-api. The network store is for state several processes share.

## How mail moves

**Inbound.** The receiver runs the pipeline during the SMTP transaction, so
a rejection is an SMTP reply rather than a bounce. An accepted message is
written atomically to `incoming/new/` with its envelope (sender, recipients,
target folder, fraud verdict) in a header, and the receiver publishes a
`SpoolDelivered` event on kevy-server. fastcore wakes on that event (and on
a 15-second timer, for when the subscription is down), resolves each
recipient to a mailbox, an email group's members or an alias target,
applies the recipient's Sieve script, writes the file into the Maildir,
and indexes it: thread resolution, the per-user row, the text index,
importance, attachment text. Only then does it announce the message.
Everything in that sequence except the writes to the store is
`mailrs-intake`, which the SQL core runs as well.

**Realtime.** fastcore writes a `NewMessage` event under
`mailrs:events:notify:` in kevy-server. webapi reads those keys off kevy's
change feed and sends each to the WebSocket connections of the user it is
for, and no others. IMAP IDLE sessions in fastcore watch the embedded
store's own change feed.

**Outbound.** webapi validates a send and hands the bytes to fastcore
(`POST /v1/users/{user}/sent`), which writes the Sent copy into the
sender's Maildir and indexes it as the user's own message, the same steps
an arriving message the user wrote takes, usage and contacts included.
webapi then writes a job to the outbound queue in kevy-server, and a Send
row naming the conversation and the file. fastcore-sender delivers the
job. A permanent failure
becomes a DSN on the bounce queue, which fastcore files into the sender's
inbox like any other message. Mail submitted over SMTP AUTH (587/465) goes
through the spool instead: the drain queues the remote recipients and
files the Sent copy for the account that signed in, the same copy a web
send files, unless that account already holds the Message-ID, and marks
it in kevy-server (`mailrs:submitted:{user}`, a week). An IMAP APPEND to
Sent of a message the account already has there replaces the marked copy
with the client's own, once, since only the client's holds what it did
not submit (a Bcc); any other copy answers the APPEND, so a client that
saves its own copy after submitting keeps one.

**Reading.** Lists, threads, search and flag changes are core-api calls
from webapi to fastcore. Search runs on kevy's built-in text index over
subjects, senders and previews, message bodies (first 8 KiB) and attachment
text; CJK text is indexed as character bigrams, so Japanese and Chinese
need no dictionary. webapi reads and parses message bodies from the Maildir
itself, resolving a message's `blob_ref` (`.Sent/<file>` for a subfolder)
with `mailrs_message_store::locate`.

## Crates

Libraries own one RFC or one concept each and do no I/O of their own where
they parse; the process crates own all async I/O and the wiring. Most
libraries are published on [crates.io](https://crates.io/users/golia-jp).

### Processes and their contract

| crate | role |
|---|---|
| `mailrs-receiver` | The receiver process |
| `mailrs-fastcore` | fastcore, fastcore-sender, the OCR child and maintenance tools |
| `mailrs-webapi` | The webapi process |
| `mailrs-backup` | The backup process and its restore |
| `mailrs-fetch` | The image fetcher and its SSRF checks |
| `mailrs-ops` | The operations daemon: alert rules and their state machine, notification channels, its store and its CLI |
| `mailrs-ops-report` | The reports every process pushes to the ops daemon: format, per-process keys, start counter, sender |
| `mailrs-core-api` | The core-api: request and response types, paths, client and server stubs |
| `mailrs-core-sidestate` | Network-kevy state shared by more than one process — key names and the functions that read and write them |
| `mailrs-core` | The SMTP event bus and spool envelope shared by the receiver and fastcore |
| `mailrs-intake` | The spool drain both cores run: recipient routing, groups, mock addresses, Sieve, report ingestion, what a message says about itself, the network-kevy side effects of an arrival, and the workers that read attachment text and prefetch remote images; each core supplies its directory and its store writes |

### Mailbox storage

| crate | role |
|---|---|
| `mailrs-mailbox-kevy` | The mailbox store on embedded kevy: thread table, per-user rows, UIDs, flags, text index |
| `mailrs-mailbox` | Store-agnostic mailbox types, flag constants and threading helpers; the Postgres store behind its `pg` feature |
| `mailrs-maildir` (`crates/storage-maildir`) | Maildir primitives: atomic delivery, scans, flags |
| `mailrs-message-store` | Delivered-mail storage trait with a Maildir implementation, and `blob_ref` resolution |
| `mailrs-delivery-executor` | Group-commit delivery on top of Maildir batch writes |
| `mailrs-alias-store`, `mailrs-alias-store-net` | The alias table trait and its kevy-server implementation |
| `mailrs-uidlist`, `mailrs-keywords`, `mailrs-threadstate` | Dovecot-compatible UID and keyword files, and a per-thread decision log, kept beside the mail so a rebuilt index loses nothing |

### Inbound pipeline and classification

| crate | role |
|---|---|
| `mailrs-inbound` | Composable receive pipeline: stage trait, early-reject executor, RFC 8601 results |
| `mailrs-shield` | DNSBL queries, greylisting, PTR/FCrDNS |
| `mailrs-rate-limit`, `mailrs-auth-guard` | Token-bucket rate limits; failed-login counting with backoff lockout |
| `mailrs-bayes`, `mailrs-triage` | Bayesian spam classification; inbox / notification / promotion triage over kevy |
| `mailrs-fraud`, `mailrs-fraud-lua`, `mailrs-textguard` | Fraud signals authentication cannot see; scripted fraud rules in sandboxed Lua; deceptive characters in display names |
| `mailrs-reputation`, `mailrs-attachment-scan`, `mailrs-screening-lua` | Facts about where a message comes from and points, from the server's own observations; facts about the code an attachment carries, read from its structure; spam and attachment rules over both in sandboxed Lua |
| `mailrs-intelligence` | LLM-assisted extraction and scoring behind a provider trait (off unless configured) |
| `mailrs-clean` | HTML sanitising, tracking-pixel detection, quoted-reply splitting |
| `mailrs-attachment-extract`, `mailrs-ocr` | Text from PDF attachments; OCR of images and scanned pages (Chinese, Japanese, English) in pure Rust |
| `mailrs-parse-worker` | The child process untrusted message bytes are parsed in, its frame protocol, and the resident pool with time limits, restarts and failure counts |
| `mailrs-mock` | Disposable test mailboxes: address grammar and the parsed view of a captured message |

### Protocols and formats

| crate | role |
|---|---|
| `mailrs-smtp-proto`, `mailrs-smtp-codec` | SMTP parser, formatter and session state machine; Tokio codec (RFC 5321) |
| `mailrs-smtp-client` | Outbound SMTP: MX resolution, DANE/STARTTLS, response parsing |
| `mailrs-outbound-queue` | Outbound delivery logic: DKIM signing, DSN generation, MTA-STS lookup, the retry schedule, the queue store traits with an in-memory reference store, and a delivery worker over them |
| `mailrs-imap-proto`, `mailrs-imap-codec`, `mailrs-imap-format` | IMAP parser and formatter, Tokio codec, wire-format helpers (RFC 3501/9051) |
| `mailrs-mail-protocols` | The IMAP, POP3 and ManageSieve sessions and listeners both cores serve; each core supplies its storage through a trait |
| `mailrs-rfc5322`, `mailrs-rfc2047`, `mailrs-rfc2231`, `mailrs-mime` | Message headers, encoded words, MIME parameters, the MIME body tree |
| `mailrs-mail-builder` | Outbound message builder |
| `mailrs-ical` | iCalendar (RFC 5545) and iTIP |
| `mailrs-dav` | CalDAV (RFC 4791) and CardDAV (RFC 6352) handlers and routing; webapi serves them over the calendar and contact rows in `mailrs-core-sidestate` |
| `mailrs-jmap` | JMAP (RFC 8620/8621) dispatcher |
| `mailrs-sieve`, `mailrs-sieve-core` | Sieve (RFC 5228) delivery actions and interpreter |
| `mailrs-arf` | Abuse Reporting Format (RFC 5965) |

### Mail authentication and transport security

| crate | role |
|---|---|
| `mailrs-spf`, `mailrs-dkim`, `mailrs-dmarc`, `mailrs-arc` | SPF (RFC 7208), DKIM (RFC 6376), DMARC (RFC 7489) with aggregate reports, ARC (RFC 8617) |
| `mailrs-srs` | Sender Rewriting Scheme for forwarding |
| `mailrs-dnsbl` | DNS blocklist lookup (RFC 5782) |
| `mailrs-mta-sts`, `mailrs-tls-rpt` | MTA-STS (RFC 8461) and SMTP TLS reporting (RFC 8460) |
| `mailrs-tls-reload`, `mailrs-acme` | Hot-reloaded TLS certificates; ACME (RFC 8555) provisioning |

### Infrastructure

| crate | role |
|---|---|
| `mailrs-backoff` | Exponential backoff with jitter |
| `mailrs-webhook-signature` | HMAC-SHA256 webhook signing and verification |
| `mailrs-apns` | Apple push notifications over HTTP/2 |
| `mailrs-oauth-client` | OAuth 2.0 / OIDC relying-party primitives |

### The SQL core

The same core-api can be served by a SQL core instead of fastcore:
`mailrs-pg-core`, over PostgreSQL or the in-process spg engine. It runs
in fastcore's place beside the same receiver, webapi and fastcore-sender
(`deploy/docker-compose.pg-core.yml`): it serves the core-api, drains the
spool through `mailrs-intake`, and serves IMAP, POP3 and ManageSieve
through `mailrs-mail-protocols`. It is compiled and tested by the deploy
gate, with the core-api contract and the protocol conversations compared
against fastcore on both SQL engines. The hosted service uses fastcore.
For a self-hosted PostgreSQL deployment, the Compose installation adds
PostgreSQL 18, keeps message bodies in Maildir, and uses shared Kevy for
sessions and outbound queues. See the [PostgreSQL installation and recovery guide](deploy/self-host/README.md#optional-postgresql-18-mailbox-storage).

The internal `POST /v1/admin/maintenance:spoof-landing` report on the Kevy and PostgreSQL cores counts stored messages for which the local receiver recorded a DMARC failure. For messages claiming a hosted sender domain, it reports the category shown to each reader and up to 20 examples outside the spam and scam categories. The report requires the receiver hostname (`MAILRS_HOSTNAME`). The `file_unreadable` count identifies copies whose evidence could not be read.

The SQL core uses these crates:

| crate | role |
|---|---|
| `mailrs-server` | The SQL core, `mailrs-pg-core` |
| `mailrs-core-sync` | Sync between two cores over core-api, for switching between backends |
| `mailrs-pg-dump` | Export a Postgres catalog for import into fastcore |

The Postgres store in `mailrs-mailbox` sits behind a feature the
production binaries leave off, so no SQL driver is linked into them.
`mailrs-outbound-queue`, `mailrs-dmarc` and `mailrs-shield` ship only
their store traits, in-memory or in-process reference implementations,
and a contract check for other implementations.

### Test support

`mailrs-test-docker` serialises container start-up for tests that need
Postgres or Mailpit; `mailrs-perf-recipes` holds release-mode performance
budgets for compositions of crates.

## Conventions

- Crate names carry the `mailrs-` prefix; directory names do not
  (`crates/smtp-proto` is `mailrs-smtp-proto`). Workspace crates depend on
  each other by `path`.
- Configuration is environment variables only, all named `MAILRS_*`.
- The release version lives in git tags. `Cargo.toml` and
  `web/package.json` stay at `0.0.0` and the build injects the tag.
- Latency-sensitive crates carry `tests/perf_gate.rs` budgets, derived as
  described in each crate's `BUDGETS.md`; see [PERFORMANCE.md](./PERFORMANCE.md).
