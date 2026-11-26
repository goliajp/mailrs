# Install Mailrs with Docker Compose

This installation serves a single email domain. The web client, SMTP receiver, mailbox core, outgoing sender, image fetcher and shared kevy service run in separate containers. The core stores mailbox metadata in embedded kevy and messages in Maildir. Both live in the `mailbox` volume. The `shared` volume holds sessions, queued deliveries and shared account state.

## Prepare the host

Use Linux with Docker Compose, a domain you control, and a mail host with a public address. The installation exercise used the ARM64 Mailrs image. Check the image architecture available for your chosen release before provisioning the host. Ask your provider to enable inbound and outbound TCP 25 and set reverse DNS to your mail hostname. Point that hostname's A record at the server. Publish an AAAA record only after testing IPv6 connectivity. Keep the existing MX in place until you have verified delivery.

Work in `deploy/self-host` from the release source tree. Keep `../kevy.toml` in place. Put the certificate chain and corresponding private key for your hostname in `certs/fullchain.pem` and `certs/privkey.pem`. The Mailrs container user (UID/GID 10001) needs read access to the keys. Restrict private keys to their owner and the service group.

Create a dedicated signing key for this installation.

```sh
mkdir -p dkim
(umask 077 && openssl genrsa -out dkim/mail.key 2048)
sudo chgrp 10001 certs/privkey.pem dkim/mail.key
sudo chmod 640 certs/privkey.pem dkim/mail.key
openssl pkey -in dkim/mail.key -pubout -outform DER | openssl base64 -A
```

At `mail._domainkey` in your email domain, publish a TXT record with `v=DKIM1; k=rsa; p=` followed by the public key printed above. Configure SPF for all legitimate senders and DMARC for the domain.

## Start the server

Create a private `.env` file in this directory. Set the image version to a release you have obtained from the registry. Replace the two example names with your own values. Run this once in a new installation.

```sh
(umask 077 && set -C && {
  echo 'MAILRS_VERSION=2.264.0'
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

## Create and check a mailbox

Use Python 3 on the Docker host. The command prompts for the password and creates a regular mailbox.

```sh
python3 create-mailbox.py reader@example.org --name Reader
```

Sign in at your HTTPS hostname. On the mobile apps, open the server selector and add the same HTTPS address. Test sending to and receiving from a separate mailbox. Check the delivered message's SPF and DKIM alignment, and verify that a message you move or mark read on one device updates on the other. After these checks, publish an MX record pointing to the mail hostname.

## Backup and recovery

Keep a copy of the deployment files, private configuration, TLS and DKIM keys, plus **both** named volumes. Store backups encrypted and keep a recovery copy off the mail host. For a consistent cold backup, stop the stack with `docker compose stop`, archive both volumes with file ownership and permissions intact, and start it again. The mailbox volume includes messages, pending spool files and embedded kevy. A backup of that volume alone omits the shared queue and sessions.

Restore to a separate Compose project with fresh volumes and the same image versions and configuration. Keep it isolated from public mail delivery while verifying recovered accounts, messages and attachments. The repository includes an isolated recovery exercise using synthetic mail. With both release images available locally, run `python3 scripts/test-self-host.py 2.264.0` from the source root.

For upgrades, take and test a backup first, retain the configuration and project name, then change the image pin and recreate the services. If a storage upgrade changes the on-disk format, recover using the previous images **and** the matching pre-upgrade volumes.

## PostgreSQL

The optional PostgreSQL 18 core uses the reference deployment and its `deploy/docker-compose.pg-core.yml` override. That override targets different service names from this installation. Its database requires a separate PostgreSQL backup in addition to Maildir, shared state and keys.
