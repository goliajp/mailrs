# Install Mailrs with Docker Compose

This installation serves a single email domain. The web client, SMTP receiver, mailbox core, outgoing sender, image fetcher and shared kevy service run in separate containers. The core stores mailbox metadata in embedded kevy and messages in Maildir. Both live in the `mailbox` volume. The `shared` volume holds sessions, queued deliveries and shared account state.

## Prepare the host

Use Linux with Docker Compose, a domain you control, and a mail host with a public address. The published Mailrs 2.264.0 tag contains a Linux ARM64 image. The installation and upgrade exercises used Linux ARM64. Check the image architecture available for your chosen release before provisioning the host. Ask your provider to enable inbound and outbound TCP 25 and set reverse DNS to your mail hostname. Point that hostname's A record at the server. Publish an AAAA record only after testing IPv6 connectivity. Keep the existing MX in place until you have verified delivery.

For releases that include a self-host installation kit, download the matching `mailrs-self-host-VERSION.tar.gz` and `.tar.gz.sha256` files from the project's GitHub release. Verify and unpack them in a new directory. For example, after setting `version` to the downloaded release number:

```sh
sha256sum -c "mailrs-self-host-${version}.tar.gz.sha256" &&
  tar -xzf "mailrs-self-host-${version}.tar.gz" &&
  cd "mailrs-self-host-${version}/deploy/self-host"
```

For a source checkout, work in `deploy/self-host`. Keep `../kevy.toml` in place. Put the certificate chain and corresponding private key for your hostname in `certs/fullchain.pem` and `certs/privkey.pem`. The Mailrs container user (UID/GID 10001) needs read access to the keys. Restrict private keys to their owner and the service group.

Create a dedicated signing key for this installation.

```sh
mkdir -p dkim
(umask 077 && openssl genrsa -out dkim/mail.key 2048)
sudo chgrp 10001 certs dkim certs/fullchain.pem certs/privkey.pem dkim/mail.key
sudo chmod 750 certs dkim
sudo chmod 640 certs/fullchain.pem certs/privkey.pem dkim/mail.key
openssl pkey -in dkim/mail.key -pubout -outform DER | openssl base64 -A
```

At `mail._domainkey` in your email domain, publish a TXT record with `v=DKIM1; k=rsa; p=` followed by the public key printed above. Some DNS editors split a long TXT value into quoted strings. Those strings must form one record and concatenate to the original value. Query the record after publication:

```sh
dig +short TXT mail._domainkey.example.org
```

Replace `example.org` with your mail domain. Compare the full `p=` value with the OpenSSL output above. Configure SPF for all legitimate senders and DMARC for the domain.

## Start the server

Create a private `.env` file in this directory. Set the image version to a release you have obtained from the registry. Replace the two example names with your own values. In an extracted kit, run `version=$(cat VERSION)`. From a source tree, set the desired version explicitly, for example `version=2.264.0`. Run the following once in a new installation.

```sh
(umask 077 && set -C && {
  printf 'MAILRS_VERSION=%s\n' "${version:?set version to the Mailrs image release}"
  echo 'MAILRS_HOSTNAME=mail.example.org'
  echo 'MAILRS_DOMAIN=example.org'
  printf 'MAILRS_CORE_API_SECRET=%s\n' "$(openssl rand -hex 32)"
} > .env)
docker compose config --quiet
docker compose up -d --wait
docker compose ps
curl --fail http://127.0.0.1:3100/api/health
```

Configure your HTTPS reverse proxy to forward the public mail hostname to `127.0.0.1:3100`, including WebSocket upgrades. Keep the core RPC service and kevy on the Compose network. Use submission on 587 with STARTTLS or 465 with implicit TLS. IMAP over TLS listens on 993. Apply host firewall rules for the mail protocols you intend to offer.

Before moving your MX or giving users credentials, verify the certificate on the mail ports from another machine. Set `host` to your public hostname. Check inbound SMTP, IMAPS, and both submission ports. Each connection must pass hostname and chain verification.

```sh
host=mail.example.org
openssl s_client -brief -starttls smtp -connect "$host:25" -servername "$host" -verify_hostname "$host" -verify_return_error </dev/null
openssl s_client -brief -connect "$host:993" -servername "$host" -verify_hostname "$host" -verify_return_error </dev/null
openssl s_client -brief -connect "$host:465" -servername "$host" -verify_hostname "$host" -verify_return_error </dev/null
openssl s_client -brief -starttls smtp -connect "$host:587" -servername "$host" -verify_hostname "$host" -verify_return_error </dev/null
```

If any check fails, inspect the core and receiver logs and check the permissions of both certificate files and their directory before enabling client traffic.

For Caddy running on the Docker host, add this site to the Caddyfile. Replace the hostname with `MAILRS_HOSTNAME` and use absolute paths to your certificate and key that the Caddy service can read.

```caddyfile
mail.example.org {
    tls /srv/mailrs/certs/fullchain.pem /srv/mailrs/certs/privkey.pem
    reverse_proxy 127.0.0.1:3100
}
```

Validate and reload the proxy configuration, then run `curl --fail https://mail.example.org/api/health` using your public hostname. Use that same HTTPS address for the web client. [Caddy reverse proxy](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy) · [Caddy certificate configuration](https://caddyserver.com/docs/caddyfile/directives/tls)

Open `/docs.html` on your mail hostname for the interactive REST reference. Its requests go to that installation. The same host serves the OpenAPI document at `/openapi.json` and a text reference at `/llm-full.txt`. Use an API key issued by that installation for authenticated calls.

### Renew the mail certificate

Before the current certificate expires, obtain a new full chain and matching private key for the public hostname. Check the renewed files before replacing the current pair. From the directory containing the renewed files, run the following with your public hostname. Both public-key fingerprints must match.

```sh
openssl x509 -in fullchain.pem -noout -checkhost "$host" -enddate
openssl x509 -in fullchain.pem -noout -pubkey | openssl pkey -pubin -outform DER | openssl dgst -sha256
openssl pkey -in privkey.pem -pubout -outform DER | openssl dgst -sha256
```

Keep a protected copy of the current pair for rollback. Install both renewed files in `certs/` with the same ownership and permissions as the working files. Check that UID/GID 10001 can read them. Schedule a short interruption for active mail connections, then restart the two mail services from the installation directory.

```sh
docker compose restart core receiver
docker compose up -d --wait
```

Repeat the four TLS checks above from another machine. Compare the SHA-256 fingerprint and expiry date served on port 993 with the renewed certificate. If you use the Caddy configuration above, run `caddy reload --force --config /etc/caddy/Caddyfile` on the proxy host (adjust the path for your installation), then repeat the fingerprint check on port 443. If verification fails, restore the saved pair, repeat the restart and proxy reload, and check again.

```sh
openssl x509 -in certs/fullchain.pem -noout -enddate -fingerprint -sha256
openssl s_client -connect "$host:993" -servername "$host" -verify_hostname "$host" -verify_return_error </dev/null |
  openssl x509 -noout -enddate -fingerprint -sha256
```

## Create and check a mailbox

Use Python 3 on the Docker host. The command prompts for the password and creates a regular mailbox.

```sh
python3 create-mailbox.py reader@example.org --name Reader
```

Sign in at your HTTPS hostname. On the mobile apps, open the server selector and add the same HTTPS address. Send to a mailbox at another provider and inspect the delivered message's authentication results for SPF and DKIM alignment. To test incoming delivery before changing an existing MX, have a test SMTP peer deliver directly to the new host. Once ready, publish the domain's MX record, reply from the external mailbox, and confirm the reply arrives. Move it or mark it read and check that the change appears on another device.

### Bring existing mail into a mailbox

Sign in to the destination mailbox in the web client. Under **Settings → Account → Import mail**, choose an MBOX file exported from your old provider or mail app. Keep the original export until you have checked the results.

Mailrs recognizes the standard read marker, Mailrs folder headers and Gmail Takeout labels for Inbox, Sent, archived mail, Spam and Trash. Custom Gmail labels do not create folders. Check the import report for skipped, oversized or failed messages. If the upload stops or the mailbox reaches its quota, resolve the cause and upload the same file again. Mailrs skips messages whose Message-ID already exists in that mailbox. Entries without a Message-ID can be imported again.

Open a few messages from the old mailbox and compare the body, attachments and read state. Check Sent and archived mail separately before switching the domain's MX.

### Connect Thunderbird

For an address such as `reader@example.org`, Thunderbird looks for settings under the email domain `example.org`. Mailrs serves the settings on the webmail host. If the two hosts differ, publish the settings on the email domain as well. For example, add this route inside the existing Caddy site for `example.org` when it runs on the Docker host.

```caddyfile
reverse_proxy /.well-known/autoconfig/mail/config-v1.1.xml 127.0.0.1:3100
```

If the domain website runs elsewhere, copy the XML from the mail host and publish it as a static file at the same path on the domain website. Refresh the copy when the mail hostname or connection settings change. Check the public URL from another machine.

```sh
curl -fsS https://example.org/.well-known/autoconfig/mail/config-v1.1.xml
```

The XML should advertise your public mail hostname for both incoming IMAP on 993 and outgoing SMTP on 465, each with SSL/TLS. To configure an account manually, enter those settings, choose normal password authentication, and use the full email address as the username for both servers. [Thunderbird manual account configuration](https://support.mozilla.org/en-US/kb/manual-account-configuration)

## Set up the first administrator

Use a mailbox controlled by the person who will administer the installation. Create it with `create-mailbox.py`, sign in and confirm the address. The following commands apply to releases that include `mailrs-bootstrap-admin`. The 2.264.0 image predates this command. Check that the executable is present before stopping any services:

```sh
docker compose exec -T core sh -ec 'command -v mailrs-bootstrap-admin'
```

During a maintenance window, leave shared kevy running and stop the services that receive user traffic and own the mailbox store. Replace the sample address with the exact mailbox address:

```sh
docker compose stop web receiver core &&
  docker compose run --rm --no-deps -T --entrypoint mailrs-bootstrap-admin core admin@example.org
docker compose up -d --wait
```

Check that setup reported success, then sign in as that mailbox and open the administration area. Check the account directory and the audit log for `account.permissions_set` with actor `host` and the selected address. Repeating setup for the same administrator leaves its permissions and audit history intact. The command refuses a second administrator. For delegated access, assign the required permissions through the administration area.

To create another mailbox, open **Admin → Accounts → Add account**. Enter the username (the part before `@`), your mail domain and a password. You can also enter a display name. Select **Save** and confirm your administrator password when prompted. The new user can sign in with the full email address and password.

For the disposable installation and recovery exercise, run these commands from the kit root. Use the activated test environment for the upgrade exercise below as well.

```sh
python3 -m venv .mailrs-check
. .mailrs-check/bin/activate
python -m pip install -r scripts/self-host-requirements.txt
python scripts/test-self-host.py "$version" --pull --check-admin
```

The test recipient verifies the original outgoing message using the installation's DKIM public key and a local TXT lookup. Public DNS is checked separately by sending to another provider. The recovery exercise checks administrator access, ordinary account restrictions and the audit record again after a cold restore. It also creates a mailbox through the admin API and checks that its password works before and after recovery.

From a source checkout on a Mac with Xcode and the iOS simulator, add `--check-ios` to the installation exercise to sign in from an iPhone simulator, read the incoming message and send to the isolated SMTP peer. For Android, use `--check-android` from a source checkout with the Android SDK and the project’s `sim-mailrs-android` emulator. From a source checkout, use `--check-browser` to follow the emailed HTTPS recovery link in Chromium, set a password and reopen the mailbox. This option includes administrator setup and requires Caddy, Node.js, the web dependencies and Playwright Chromium on the test host. These client checks use the disposable installation. The peer checks the received message and its DKIM signature.

## Help a user recover their mailbox

To enable administrator-assisted password resets, choose an existing mailbox whose owner will issue codes and a contact the user can reach while signed out. In the installation’s private `.env`, set the following values for your domain:

```dotenv
MAILRS_RESET_ISSUERS=admin@example.org
MAILRS_RESET_CONTACT_NAME=Mail administrator
MAILRS_RESET_CONTACT=help@example.org
```

Generate the signing key with `openssl rand -hex 32` and store the result as `MAILRS_RESET_CODE_KEY` in the same file. Keep it with the installation backup. Replacing it invalidates outstanding codes. Apply the configuration with `docker compose up -d --wait`. The issuer can open **Settings → Reset codes** after signing in.

1. In **Admin → Clear passwords**, enter the mailbox address, preview the affected account and confirm. This ends its existing sessions.
2. The designated issuer verifies the user’s identity through your organization’s recovery channel and selects **Issue a code** for that address. Give the user the code through that channel.
3. At the sign-in screen, the user enters the mailbox address, the code and a new password. Confirm that the user can sign in and open existing mail.

## Review a paused sender

When an account exceeds its outbound limits, open **Admin → Queues** as a super administrator. The paused senders panel shows the address, the reason for the pause, when it started and how many messages are held. While the pause is active, SMTP submission from this account returns `550 5.7.1`. Incoming mail still reaches its inbox. Check the activity with the mailbox owner before releasing it.

- **Release and send** returns the held messages to the delivery queue. Use the queue status or the receiving mailbox to confirm delivery.
- **Release and discard** deletes the held messages and restores the account's ability to send. Confirm this choice only when the held mail should be removed.

The queue lifetime runs from the time Mailrs first accepted the message. The default is five days, including time spent on hold. Review held mail before that deadline. When a held message expires, the sender queues a delivery failure notice for the original sender and records `outbound.pause_expired`.

Both actions appear in the administrator audit log under `outbound.resume`. The account's sending limits still apply to new messages.

## Backup and recovery

Back up the deployment directory (including `.env`, certificates and DKIM keys), `../kevy.toml`, reverse proxy configuration and both Docker data volumes. The mailbox volume contains Maildir, pending spool files and embedded kevy. The shared volume contains queued deliveries and sessions. Keep the exact images for the release with your recovery materials. Encrypt the backup and keep a copy off the mail host. To retain the container images for offline recovery, run this from the installation directory and copy the resulting archive off-host as well.

```sh
docker compose config --images | sort -u | xargs docker image save -o mailrs-images.tar
```

From the installation directory, choose a new backup directory on a filesystem with room for both volumes. Use a private, encrypted destination. The tar files contain readable mail, account records and sessions. Schedule downtime, stop the services and leave them stopped until the backup finishes. The command writes two tar files with ownership and modes intact and a manifest with checksums, image IDs, the source project, configured email domains and the UTC backup start time.

```sh
backup="/mnt/backups/mailrs-$(date -u +%Y%m%dT%H%M%SZ)"
docker compose stop && python3 volume-backup.py backup "$backup"
docker compose up -d --wait
```

Confirm the command printed `backup complete` before transferring the directory. If it fails, bring the source services back up, resolve the error and retry with a new directory.

After copying the backup, check both transferred archives against the manifest on the destination. This check needs Python 3 and read access to the backup. It can run before Docker is installed.

```sh
python3 volume-backup.py verify /mnt/backups/REPLACE_WITH_BACKUP_NAME --expect-domain example.org
```

Replace `example.org` with the email domain you intend to recover. Check the printed source project and backup time against your recovery target. For older backups that predate source metadata, confirm their origin using your backup records and omit `--expect-domain`.

On an isolated recovery host, restore the saved configuration and keys to the same relative locations and load the original Mailrs and kevy images with `docker image load -i mailrs-images.tar`. Use a host that supports their CPU architecture. Block outbound SMTP and public inbound traffic on the recovery host while testing, so a recovered queue cannot deliver a second copy. From the restored installation directory, choose a fresh Compose project name and run:

```sh
export COMPOSE_PROJECT_NAME=mailrs-recovery
docker compose create --pull never &&
  python3 volume-backup.py restore /mnt/backups/REPLACE_WITH_BACKUP_NAME --expect-domain example.org &&
  docker compose up -d --wait
```

The restore verifies both checksums and image IDs before writing either volume and requires newly created containers and volumes without files. If extraction is interrupted, leave that recovery project stopped and retry with a fresh project. Check the restored accounts, a saved message and its attachments, and an existing session before directing traffic to the recovered instance. While the recovery host is isolated, deliver a new message from a test SMTP peer, open it in the recovered inbox, and reply to the peer. Check the reply's sender, content and DKIM signature using the public key from before the backup. Keep queued production mail isolated during this exercise.

The release exercise creates two temporary installations and an independent SMTP peer. It delivers a synthetic message, reads it over IMAP, submits a signed reply to the peer, and verifies the stored bytes and session after recovery. The exercise also stops the sender, submits a reply, and takes a backup while the reply is pending. After recovery, the peer checks that reply and exchanges a fresh message with the recovered mailbox. To reproduce it, activate the Python test environment described above, then run from the root of the installation kit or source checkout:

```sh
docker pull ghcr.io/goliajp/mailrs:2.264.0
docker pull ghcr.io/goliajp/kevy:7.0.0
docker pull axllent/mailpit@sha256:9b3a463be15354c0f0eba91697d80e3e0d8a5623ef0e627cacc836bc17fd5231
python3 scripts/test-self-host.py 2.264.0
```

## Upgrade and roll back

1. Rehearse the exact version change on a recovered copy. Read the release notes for required configuration and data migrations. Save the current deployment files, keys and images. Pull the target image before the maintenance window.
2. At the start of the window, restrict public mail and client traffic. Let pending outbound deliveries finish. Stop the stack and take a fresh cold backup of both volumes as described above. Leave the stack stopped after `backup complete`.
3. Set `MAILRS_VERSION` in `.env` to the target release. Apply its configuration changes, keeping the existing Compose project name and volume mappings. Start the upgraded services:

   ```sh
   docker compose config --quiet &&
     docker compose up -d --pull never --wait
   docker compose images
   curl --fail http://127.0.0.1:3100/api/health
   ```

4. Using a test mailbox, open an existing session, sign in again, read an older email and download its attachment. Send and receive fresh test messages through a controlled peer. Reopen public traffic when those checks pass.
5. To roll back, stop the upgraded stack and retain its volumes. Follow the recovery procedure with the saved configuration, original images and pre-upgrade backup in a fresh project. Keep public traffic restricted until the recovered instance passes the same checks. Recovery returns the mailbox and queue to the backup time. Reconcile mail accepted or delivered since then before reopening traffic.

To exercise the upgrade from 2.263.0 to 2.264.0 and back on disposable volumes, pull the images listed above plus the starting image, then run from the source root:

```sh
docker pull ghcr.io/goliajp/mailrs:2.263.0
python3 scripts/test-self-host.py 2.263.0 --upgrade-to 2.264.0
```

## PostgreSQL

The optional PostgreSQL 18 core uses the reference deployment and its `deploy/docker-compose.pg-core.yml` override. That override targets different service names from this installation. Its database requires a separate PostgreSQL backup in addition to Maildir, shared state and keys.
