# mailrs

A mail server written in Rust, with a React web client and iOS and Android
apps. It handles SMTP in and out, IMAP, POP3, JMAP, ManageSieve and
CalDAV/CardDAV, and exposes a REST API and an MCP server for agents.

Sign in to [Mailrs](https://mail.golia.ai/) with your hosted account, or
[install Mailrs on your own domain](deploy/self-host/README.md). The
default installation uses Kevy for mailbox metadata and shared state.
Self-hosted installations can also use PostgreSQL 18 for mailbox metadata.

## Connect a mail app to your hosted mailbox

Sign in to [webmail](https://mail.golia.ai/), open **Settings → Security → App passwords**,
and create a password named for your device. Copy it when it appears.

In your mail app, add an IMAP account and choose manual setup if prompted.
Use your full email address and the device’s app password for both servers.
Enable authentication for outgoing mail.

| Service | Server | Port | Connection security |
|---|---|---:|---|
| Incoming IMAP | `mail.golia.ai` | 993 | SSL/TLS |
| Outgoing SMTP | `mail.golia.ai` | 465 | SSL/TLS |
| Outgoing SMTP (alternate) | `mail.golia.ai` | 587 | STARTTLS |

Send a message to another mailbox and reply from there to check both directions.
When you stop using the device, revoke its app password in webmail.

## Architecture

Four processes handle the mail path alongside a `kevy-server`:

| process | role |
|---|---|
| `mailrs-receiver` | SMTP on 25, 465 and 587; the inbound pipeline (rate limits, DNSBL, greylisting, SPF/DKIM/DMARC/ARC, Bayes, fraud rules); writes accepted mail to a spool |
| `mailrs-fastcore` | Owns the mailbox: drains the spool, applies Sieve, delivers to Maildir, threads and indexes; IMAP, POP3 and ManageSieve; the core API the others call |
| `mailrs-webapi` | REST, JMAP, CalDAV/CardDAV, OIDC sign-in, MCP and the realtime WebSocket; serves the web client |
| `mailrs-fastcore-sender` | Outbound delivery: DKIM signing, MX and STARTTLS, MTA-STS, retries and DSNs |

In the default installation, fastcore stores mailbox metadata in embedded
[Kevy](https://github.com/goliajp/kevy). The PostgreSQL 18 installation
stores mailbox metadata in PostgreSQL. Both configurations keep shared
state in `kevy-server` and mail bodies in Maildir files.

The reference deployment also runs backup, operations monitoring and an
isolated remote-image fetcher. Most workspace crates are libraries that each own one
RFC or one concept — SMTP, IMAP, MIME, SPF, DKIM, DMARC, ARC, Sieve,
iCalendar, JMAP, MTA-STS and more — published on
[crates.io](https://crates.io/users/golia-jp) and usable on their own.
Protocol parsers do no I/O; the process crates own all networking.

[ARCHITECTURE.md](./ARCHITECTURE.md) describes the processes, where each
kind of state lives, how mail moves between them, and every crate.

### Performance

Measured head to head against other implementations (full ledger in
[PERFORMANCE.md](./PERFORMANCE.md), cross-language runners in
`bench-harness/`):

| scenario | mailrs | other | |
|---|---:|---:|---|
| RFC 5322 message scan + Subject + From | 46 ns | Go `net/mail`: 1440 ns | 31× |
| iCalendar parse | 1.76 µs | C `libical` 4.0: 7.03 µs | 4× |
| SMTP `EHLO` parse | 18 ns | Rust `smtp-codec`: 126 ns | 7× |
| DKIM-Signature parse | 405 ns | Rust `mail-auth` 0.9: 423 ns | +4% |
| Rate-limit hot-key check | 13–16 ns | Rust `governor` 0.10: 14–18 ns | tied |

Latency-sensitive crates carry `tests/perf_gate.rs` budgets that fail the
test suite on regression. Parsers of untrusted input have libFuzzer
targets in their `fuzz/` directories.

## Features

- **SMTP** — inbound and outbound, STARTTLS and implicit TLS, DKIM signing, SPF/DKIM/DMARC/ARC verification, DSNs; reads incoming DMARC aggregate and TLS-RPT reports and sends TLS-RPT reports
- **IMAP** — with IDLE, CONDSTORE and Dovecot-compatible UID and keyword files
- **POP3**, **JMAP** (RFC 8620/8621), **ManageSieve** (RFC 5804), **CalDAV/CardDAV** — calendar and contacts apps connect to `https://<host>/dav/` with the full mailbox address and a device-specific app password; events and contacts are the same ones the web client shows
- **Sieve** — server-side filtering
- **Anti-abuse** — greylisting, DNSBL, rate limits, login lockout, Bayesian spam filtering, inbox/notification/promotion triage, scripted fraud rules that can change without a release
- **Search** — full text over headers, bodies and attachment text, including OCR of images and scanned PDFs; Chinese and Japanese searchable without a dictionary
- **Web client** — conversation view with realtime updates; React 19, TypeScript, Vite, Tailwind CSS 4, TanStack Query
- **Apps** — native iOS and Android clients; new mail is announced through APNs on iOS, and on Android through a [UnifiedPush](https://unifiedpush.org) distributor the reader installs (see below), or else by a check about every 15 minutes while the app is closed
- **MCP** — agents can read conversations, organize mail and send messages according to the permissions on their agent key
- **Mail audit** — in the v3 server console, an instance administrator signs in with a passkey and records a reason to open one thread for five minutes. Downloading an original message requires a separate authorization for that message. The management MCP endpoint at `/api/management/mcp` supports the same reads with the same session and grant. See the grant endpoints and required headers in the [OpenAPI specification](web/public/openapi.json).
- **Test mailboxes** — on servers with a mock mail domain, use **Mock mail** to create disposable addresses and inspect incoming messages. Administrators can review storage use and adjust retention under **Mail flow → Mock mail**.
- **Accounts** — Argon2 passwords, TOTP two-factor sign-in, OIDC
- **AI assistance** — optional, off unless an OpenAI-compatible endpoint is configured (`MAILRS_AI_ANALYSIS_ENABLED`, `MAILRS_LLM_URL`)

## Running it

### Install on your own domain

Start with the [Docker Compose installation guide](deploy/self-host/README.md#prepare-the-host). It covers host requirements, DNS and TLS, creating a mailbox and checking delivery. Kevy is the default. To use PostgreSQL, choose the [PostgreSQL 18 configuration](deploy/self-host/README.md#optional-postgresql-18-mailbox-storage) during setup. For either backend, you can initialize the installation owner on the host before creating the first domain or mailbox. Use the administrator’s HTTPS origin to enroll a passkey when the web service is ready. [Set up the first administrator](deploy/self-host/README.md#set-up-the-first-administrator).

For ongoing operations, follow the [backup and recovery procedure](deploy/self-host/README.md#backup-and-recovery) and [rehearse an upgrade and rollback](deploy/self-host/README.md#upgrade-and-roll-back) before changing the running version.

### Hosted service topology

The hosted service at `mail.golia.ai` runs seven roles from the same Mailrs
image: receiver, core, web API, outbound sender, backup, image fetcher and
operations monitor. Shared Kevy runs from its own image. The release workflow
installs [the production Compose file](deploy/docker-compose.prod.yml) as
`/apps/mailrs/docker-compose.yml` with the project name `mailrs`.

The host provides:

- `.env` with the verified `MAILRS_VERSION` image reference, shared `MAILRS_CORE_API_SECRET`, public `MAILRS_BACKUP_AGE_RECIPIENT` for encrypted backups, and the deployment’s DKIM and SRS settings;
- `/apps/mailrs/certs` — the TLS certificate and key for SMTP, IMAP and POP3;
- `/apps/mailrs/dkim` — DKIM private keys;
- `/apps/mailrs/secrets` — the APNs key, if iOS push is used;
- `/apps/mailrs/vapid/vapid-private.pem` — the Web Push key (PEM PKCS#8 P-256), if browser or Android push is used;
- `/apps/mailrs/fraud-rules/active.lua` — the fraud rule set;
- `/apps/mailrs/web` — the built web client (`cd web && bun run build`);
- `/apps/mailrs/kevy.toml` — the `kevy-server` configuration (`deploy/kevy.toml`).

The hosted backup service’s default encrypted archive contains the embedded
Kevy store, Maildir, shared Kevy data and DKIM keys. During recovery, also
account for accepted mail awaiting delivery in `/data/.spool` and JMAP
uploads in `/data/jmap-uploads`. Both are outside the default archive.

To include those directories in the scheduled archive, first verify both exist
on the mailbox volume. Add the following line to `/apps/mailrs/ops/backup.env`,
preserving any existing settings. The list replaces all default sources.
Recreate the backup service during the deployment window, then restore a
new archive in isolation and check sample files from both directories.

```dotenv
MAILRS_BACKUP_SOURCES=kevy-fastcore=kevy:/data/kevy-fastcore,maildir=maildir:/data/maildir,kevy-server=kevy:/kevy-server,dkim=files:/dkim,spool=files:/data/.spool,jmap-uploads=files:/data/jmap-uploads
```

Before a hosted upgrade, retain a consistent snapshot of the complete data
volumes and the host configuration listed above. Keep the age decryption
identity available on the recovery machine.

Verify the encrypted archive against its saved SHA-256 before restoring.
Run `mailrs-backup restore ARCHIVE IDENTITY EMPTY_DIRECTORY` in an isolated
location and wait for a successful exit before using any recovered files.
If the command rejects a truncated archive, verify a replacement archive
and check the destination, including hidden files. You can reuse the
directory if it is empty. Older restore tools or a process terminated
during extraction may leave files behind. In that case, keep the failed
output separate and retry in a fresh empty directory.

For iOS notifications, the core defaults to the APNs sandbox used by Xcode
development builds. For TestFlight or App Store builds, set
`MAILRS_APNS_ENDPOINT=https://api.push.apple.com` in the host’s `.env`
and recreate the core during the deployment window. Each core uses one
gateway. Verify delivery on a device running the distributed build by
sending a new message while Mailrs is in the background.

The HTTPS proxy for `mail.golia.ai` connects to `127.0.0.1:3103`. The
websites serving `golia.ai` and `golia.jp` also participate in mail client
setup. On each email domain, forward these two requests to `https://mail.golia.ai`:

| Client | Request to forward |
|---|---|
| Thunderbird | GET `/.well-known/autoconfig/mail/config-v1.1.xml`, including the original query string |
| Outlook | POST `/autodiscover/autodiscover.xml`, including the XML body. Match the incoming path regardless of case and use the lowercase path upstream. |

Keep the existing website handler for other paths. The installation guide includes
[proxy examples for a separate website and mail host](deploy/self-host/README.md#connect-outlook).
On the mail host itself, forward DAV discovery requests with their original
`PROPFIND` method. Both `/.well-known/caldav` and `/.well-known/carddav`
should return HTTP 308 to `/dav/`.

After deploying, run `bash scripts/check-hosted-discovery.sh` from outside the
server network. It checks both email domains, Apple Mail profiles, JMAP and DAV.

| port | service |
|---|---|
| 25 | SMTP |
| 465 | SMTPS |
| 587 | SMTP submission |
| 143 / 993 | IMAP / IMAPS |
| 110 / 995 | POP3 / POP3S |
| 127.0.0.1:4190 | ManageSieve on the host |
| 127.0.0.1:3103 | web client, REST, JMAP, DAV and MCP (container port 3100) |

### Development

Run the Rust checks from the repository root with Docker running. Integration
tests start disposable PostgreSQL, Kevy and SMTP services. The attachment
search tests use OCR models. Fetch them once per checkout before running the
suite. To share verified models across checkouts, export `MAILRS_OCR_MODEL_DIR`
to the same absolute path for the download and the tests. The download script
verifies checksums and reuses matching files.

```sh
sh scripts/fetch-ocr-models.sh
cargo test --workspace --no-fail-fast
```

To run the web client with Bun:

```sh
cd web
bun install --frozen-lockfile
bun run dev
```

`./scripts/local-fastcore-smoke.sh` boots `mailrs-fastcore` against a
scratch kevy directory, imports a small sample and probes its routes — the
production shape without Docker.

### Test the native clients

Run the following commands from the repository root. The Apple clients use
Xcode and XcodeGen with `ios/project.yml`. The Android client uses the
Gradle wrapper in `android/`.

| Client | Test command | Coverage |
|---|---|---|
| iPhone | `./scripts/ios-build.sh test` | iPhone simulator, unit and interface tests |
| iPad | `./scripts/ios-build.sh ipad` | iPad layout and navigation |
| Mac | `./scripts/mac-build.sh test` | Desktop sign-in, windows, keyboard and mail actions |
| Android | `./scripts/android-build.sh check` | Unit tests and Android lint |
| Android emulator | `./scripts/android-build.sh test` | Instrumented mail and interface tests |

The Mac interface suite needs a logged-in desktop session that permits
Xcode UI automation. The iPhone and iPad targets require iOS or iPadOS 18
or later. The Mac target requires macOS 26 or later.

The iPhone and Android suites skip the installed-server test when run on their
own. To verify delivery against a running Mailrs installation, follow
[Rehearse an installation](deploy/self-host/README.md#rehearse-an-installation)
from a source checkout. Add `--check-ios` or `--check-android` to the
installation exercise. The app signs in to a temporary mailbox over HTTPS,
reads mail delivered by an SMTP peer and sends mail back to that peer.
Run the exercise with each storage backend you intend to ship.

## Configuration

Every setting is a `MAILRS_*` environment variable. The ones a deployment
sets first:

| variable | meaning |
|---|---|
| `MAILRS_HOSTNAME` | The server's hostname (its MX name) |
| `MAILRS_LOCAL_DOMAINS` | Comma-separated domains this server receives mail for |
| `MAILRS_KEVY_URL` | The shared `kevy-server`, e.g. `kevy://kevy-server:6379` |
| `MAILRS_KEVY_DATA_DIR` | fastcore's embedded store |
| `MAILRS_MAILDIR` | Root of the Maildir tree |
| `MAILRS_SPOOL_ROOT` | The inbound spool shared by receiver and fastcore |
| `MAILRS_CORE_RPC_BASE`, `MAILRS_CORE_API_SECRET` | Where the other processes reach fastcore, and the secret they share |
| `MAILRS_TLS_CERT`, `MAILRS_TLS_KEY` | TLS certificate and key, reloaded when the files change |
| `MAILRS_DKIM_DOMAIN`, `MAILRS_DKIM_SELECTOR`, `MAILRS_DKIM_KEYS` | Outbound DKIM signing |

### Notifications on Android

The Android app has no Google push. For notifications as mail arrives,
install a [UnifiedPush](https://unifiedpush.org) distributor app on the
phone (for example ntfy, pointed at a ntfy server you trust), then turn it
on in the app under Settings → Instant notifications. The server needs a
Web Push key (`MAILRS_VAPID_PRIVATE_KEY_PATH`); the same key signs browser
pushes.

What reaches the distributor's server is only that something arrived: no
sender, subject or count, encrypted to the phone. The app then fetches the
details from your mail server over its own connection and shows the
notification. The reader's notification settings (which mail rings, quiet
hours, muted conversations) apply as on the other devices; Junk and held
mail never push.

A phone is pushed at most once every 5 seconds. When several messages
arrive in that time, one more push follows when the 5 seconds are up, so
the app always looks again after the last of them.

Without a distributor, the app checks for new mail about every 15 minutes
while it is closed, and Android may wait longer when the phone is idle.

An account keeps at most 10 devices for push notifications: iPhones,
browsers and Android phones together. Registering one more removes the
device that least recently received a push; a device that has never
received one counts from when it was registered. The same device
registering again does not count twice.

A phone removed from another device's push settings stays removed for 30
days: it does not register itself back, shows that it was removed, and
pushes resume only when they are turned on again on that phone. Removing a
phone does not sign it out; to sign out a lost phone, end its session under
signed-in devices, which also stops its pushes. Signing out, and changing
or resetting the password, stop pushes to the devices those sessions
registered.

The distributor's endpoint must be `https` on port 443, and every address
its host resolves to must be public; endpoints on private or loopback
addresses are refused.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.

© 2026 GOLIA K.K.
