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

Open `/docs.html` on your mail hostname for the interactive REST reference. Its requests go to that installation. The same host serves the OpenAPI document at `/openapi.json` and a text reference at `/llm-full.txt`. Use an API key issued by that installation for authenticated calls.

## Create and check a mailbox

Use Python 3 on the Docker host. The command prompts for the password and creates a regular mailbox.

```sh
python3 create-mailbox.py reader@example.org --name Reader
```

Sign in at your HTTPS hostname. On the mobile apps, open the server selector and add the same HTTPS address. Send to a mailbox at another provider and inspect the delivered message's authentication results for SPF and DKIM alignment. To test incoming delivery before changing an existing MX, have a test SMTP peer deliver directly to the new host. Once ready, publish the domain's MX record, reply from the external mailbox, and confirm the reply arrives. Move it or mark it read and check that the change appears on another device.

## Backup and recovery

Back up the deployment directory (including `.env`, certificates and DKIM keys), `../kevy.toml`, reverse proxy configuration and both Docker data volumes. The mailbox volume contains Maildir, pending spool files and embedded kevy. The shared volume contains queued deliveries and sessions. Keep the exact images for the release with your recovery materials. Encrypt the backup and keep a copy off the mail host. To retain the container images for offline recovery, run this from the installation directory and copy the resulting archive off-host as well.

```sh
docker compose config --images | sort -u | xargs docker image save -o mailrs-images.tar
```

From the installation directory, choose a new backup directory on a filesystem with room for both volumes. Use a private, encrypted destination. The tar files contain readable mail, account records and sessions. Schedule downtime, stop the services and leave them stopped until the backup finishes. The command writes two tar files with ownership and modes intact and a manifest with checksums and image IDs.

```sh
backup="/mnt/backups/mailrs-$(date -u +%Y%m%dT%H%M%SZ)"
docker compose stop && python3 volume-backup.py backup "$backup"
docker compose up -d --wait
```

Confirm the command printed `backup complete` before transferring the directory. If it fails, bring the source services back up, resolve the error and retry with a new directory.

On an isolated recovery host, restore the saved configuration and keys to the same relative locations and load the original Mailrs and kevy images with `docker image load -i mailrs-images.tar`. Use a host that supports their CPU architecture. Block outbound SMTP and public inbound traffic on the recovery host while testing, so a recovered queue cannot deliver a second copy. From the restored installation directory, choose a fresh Compose project name and run:

```sh
export COMPOSE_PROJECT_NAME=mailrs-recovery
docker compose create --pull never &&
  python3 volume-backup.py restore /mnt/backups/REPLACE_WITH_BACKUP_NAME &&
  docker compose up -d --wait
```

The restore verifies both checksums and image IDs before writing either volume and requires newly created containers and volumes without files. If extraction is interrupted, leave that recovery project stopped and retry with a fresh project. Check the restored accounts, a saved message and its attachments, and an existing session before directing traffic to the recovered instance.

The release exercise creates two temporary installations and an independent SMTP peer. It delivers a synthetic message, reads it over IMAP, submits a signed reply to the peer, and verifies the stored bytes and session after recovery. To reproduce it, pull the test images, then run from the source root:

```sh
docker pull ghcr.io/goliajp/mailrs:2.264.0
docker pull ghcr.io/goliajp/kevy:7.0.0
docker pull axllent/mailpit@sha256:9b3a463be15354c0f0eba91697d80e3e0d8a5623ef0e627cacc836bc17fd5231
python3 scripts/test-self-host.py 2.264.0
```

For upgrades, take and test a backup first, retain the configuration and project name, then change the image pin and recreate the services. If a storage upgrade changes the on-disk format, recover using the previous images **and** the matching pre-upgrade volumes.

## PostgreSQL

The optional PostgreSQL 18 core uses the reference deployment and its `deploy/docker-compose.pg-core.yml` override. That override targets different service names from this installation. Its database requires a separate PostgreSQL backup in addition to Maildir, shared state and keys.
