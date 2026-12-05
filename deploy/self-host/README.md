# Install Mailrs with Docker Compose

This installation serves a single email domain. The web client, SMTP receiver, mailbox core, outgoing sender, image fetcher and shared kevy service run in separate containers. By default the core stores mailbox metadata in embedded kevy and messages in Maildir. Both live in the `mailbox` volume. The `shared` volume holds sessions, queued deliveries and shared account state.

For a new v3 server, [prepare the host](#prepare-the-host) and [reserve the installation administrator’s username](#set-up-the-first-administrator). After you [start the services](#start-the-server), enroll the administrator’s passkey at the HTTPS management origin. You can then [create a mailbox and check delivery](#create-and-check-a-mailbox). Once delivery and administration work, [connect your mail clients](#connect-mail-clients). Choose the [PostgreSQL 18 configuration](#optional-postgresql-18-mailbox-storage) during setup if you want to use it for mailbox metadata.

For an existing installation, follow [Upgrade and roll back](#upgrade-and-roll-back) to keep the current configuration and mailbox volumes. To move a backup to another host, start with [Backup and recovery](#backup-and-recovery).

## Prepare the host

Use a Linux host with persistent storage, a public address and a domain you control. Install Docker with the Compose plugin, Python 3.9 or later, OpenSSL, curl and the DNS utility `dig`. From the account that will manage this installation, check that Docker can reach its daemon and that the Compose plugin is available.

```sh
docker version --format '{{.Server.Version}}' &&
  docker compose version
```

Before provisioning the host, check that the image for your chosen release and backend lists its Linux architecture. Ask your provider to enable inbound and outbound TCP 25 and set reverse DNS to your mail hostname. For a new hostname, point its A record at the server and publish an AAAA record after testing IPv6 connectivity. If the hostname already serves mail, keep its current address records and load balancer in place during setup. Test the replacement server by IP before switching traffic. Keep the existing MX in place until you have verified delivery.

For releases that include a self-host installation kit, download the matching `mailrs-self-host-VERSION.tar.gz` and `.tar.gz.sha256` files from the [Mailrs releases page](https://github.com/goliajp/mailrs/releases). Put that one release’s archive and checksum in an empty directory. In that directory, run:

```sh
sha256sum mailrs-self-host-*.tar.gz |
  cmp - mailrs-self-host-*.tar.gz.sha256 &&
  tar -xzf mailrs-self-host-*.tar.gz &&
  cd mailrs-self-host-*/deploy/self-host
```

The kit’s `release-images.txt` lists the application image first and the optional PostgreSQL core second. To see the platforms available for each, run the following from `deploy/self-host` on a machine with Docker Buildx and registry access.

```sh
xargs -n 1 docker buildx imagetools inspect < release-images.txt
```

When replacing a mail server, check a message it recently sent to an external mailbox. In its `DKIM-Signature` header, find the signing domain (`d=`) and selector (`s=`). The installation kit signs with your email domain and selector `mail`. If the old server uses a different selector, keep its DNS record and use the new selector alongside it. Check whether `mail._domainkey` already points to a TXT record or a provider’s CNAME before publishing.

If the old server already uses `mail` for this domain, replacing that record with a different key can invalidate mail still in transit. To keep signing with the same key, install a private copy of the existing key at `dkim/mail.key` **before** running setup. If the old provider manages the key and you cannot export it, coordinate a selector change with that provider. Keep the old DNS record until messages signed with the old key have cleared its delivery queue and have had time to reach recipients. Verify a message from each active sender at an external mailbox during the transition.

Work in `deploy/self-host` and keep the adjacent `../kevy.toml` in place. Run the setup command with your email domain and the public mail hostname. The kit reads the image tag from its `VERSION` file. From a source checkout, add `--version` with the image tag you intend to run.

```sh
python3 configure.py --domain example.org --hostname mail.example.org
```

Release kits containing `release-images.txt` automatically select the exact published Mailrs images. Add `--postgres` to the setup command for PostgreSQL. The installer checks that both image references belong to the kit’s version before creating keys or configuration. For an older kit with a separate image list, download the matching image list beside the archive and add `--release-images "../../../mailrs-images-VERSION.txt"` (replace `VERSION` with the release number) if the installer supports that option. The bundled image list pins the application image by digest and, for PostgreSQL, the SQL core image as well. Supplying `--version` explicitly bypasses the bundled list; a plain tag can change in the registry. The Compose files specify the versions of shared Kevy and PostgreSQL separately.

Setup writes a private `.env` with a new core secret and creates a 2048-bit RSA signing key in PKCS#8 PEM format at `dkim/mail.key`. It reuses a key already present at that path. An imported key must be an unencrypted 2048–8192-bit RSA private key in PEM format that supports PKCS#1 v1.5 signing. A key restricted to RSA-PSS requires rotation. If an older server uses a smaller key, arrange a DKIM key rotation and verify the new public record before switching outbound traffic. If setup rejects it, keep the original safe, export a PEM copy of the same key to the installation path and rerun setup. The existing key is preserved and no new configuration is written on this error. When migrating an existing key, verify a signed message at a separate mailbox before switching your MX. Older sender images require PKCS#8 PEM and can reject a traditional PKCS#1 key that produces the correct DNS record. If the installation already has a `.env`, edit that file to change settings. Keep both files with your encrypted installation backup.

If the sender reports that it cannot read or parse the configured key, correct the file or its mount and restart the sender before reopening traffic. Submit a test message and verify its signature at the receiving mailbox.

If an older sender rejects a traditional PKCS#1 key, keep the original and create a PKCS#8 copy in a private directory. For example, run the following in a new directory, substituting the path to your existing key. Both encodings use the same public DNS record.

```sh
umask 077
openssl pkcs8 -topk8 -nocrypt -in /path/to/existing/mail.key -out mail.pkcs8.pem
```

Install the converted copy at `dkim/mail.key` with the key permissions below. Check the public record and restart the sender if it is already running.

Publish the printed DKIM record at `mail._domainkey` in your email domain. The quoted strings are pieces of **one TXT record**. In a DNS editor with separate name and value fields, select type `TXT`. If the editor appends your domain to the name, enter `mail._domainkey`. For the value field, paste the single line printed by `python3 check-dkim.py example.org --print-value`, substituting your domain. To display the record again after setup or recovery, run `python3 check-dkim.py example.org --print-record` in the installation directory. It derives the public record from the installed key. Once DNS has updated, run the check from your installation directory. It uses OpenSSL and the DNS utility `dig` on the mail host:

```sh
python3 check-dkim.py example.org
```

Replace `example.org` with your mail domain. An `OK` confirms that the TXT record seen by the host’s resolver matches the local signing key and permits email signatures using RSA with SHA-256. If your DNS provider adds an `h=` or `s=` restriction, check that it includes `sha256` and `email` (or the wildcard service), respectively. If the value differs, check the record name and the published key before switching mail traffic. [DKIM key record fields](https://www.rfc-editor.org/rfc/rfc6376.html#section-3.6.1)

If your mail host uses private DNS, check what a resolver outside that network sees as well. Run the first command on an external machine. Copy the resulting DNS response to the installation directory, then run the second command there. Keep the signing key on the mail host.

```sh
dig +noall +comments +answer TXT mail._domainkey.example.org. > dkim-answer.txt
```

```sh
python3 check-dkim.py example.org --stdin < dkim-answer.txt
```

### Set up sender authentication

For a new domain whose only outbound server sends from the addresses of `mail.example.org`, the following DNS zone entries authorize that host and request DMARC aggregate reports. Replace the names with your own. Create the reporting mailbox or alias before publishing the DMARC record.

```dns
example.org.        IN TXT "v=spf1 a:mail.example.org -all"
_dmarc.example.org. IN TXT "v=DMARC1; p=none; rua=mailto:dmarc-reports@example.org"
```

For a domain already sending mail, add the new sender to the existing SPF record and retain the entries for every provider still in use. A domain must have a single SPF policy. Preserve any existing DMARC enforcement policy during migration. For a new policy, review the aggregate reports to identify legitimate senders before moving to quarantine or reject. [SPF](https://www.rfc-editor.org/rfc/rfc7208.html) · [DMARC deployment](https://www.rfc-editor.org/rfc/rfc9989.html#section-5.1)

Check the records visible to a resolver. For the reverse lookup, substitute the actual outbound IP. Its PTR should name your mail host, and the host's A or AAAA record should resolve back to that address.

```sh
dig +short TXT example.org
dig +short TXT _dmarc.example.org
dig +short -x 192.0.2.25
```

### Install the TLS certificate

Use a certificate that lists the public mail hostname in its Subject Alternative Name (SAN). Install the TLS certificate chain in `certs/fullchain.pem` and its private key in `certs/privkey.pem`. The default Compose files mount only the installation’s `certs/` directory at `/certs`. If your certificate manager provides symlinks to an archive elsewhere on the host, copy the files those links point to. For a new installation, replace the source paths below with the paths from your certificate manager. The installer account retains read access for the local TLS check.

```sh
sudo install -o "$(id -un)" -g 10001 -m 640 /path/to/issued/fullchain.pem certs/fullchain.pem
sudo install -o "$(id -un)" -g 10001 -m 640 /path/to/issued/privkey.pem certs/privkey.pem
```

Grant the Mailrs service group access to the directories and key files.

```sh
sudo chgrp 10001 certs dkim certs/fullchain.pem certs/privkey.pem dkim/mail.key
sudo chmod 750 certs dkim
sudo chmod 640 certs/fullchain.pem certs/privkey.pem dkim/mail.key
```

From the installation directory, check the certificate files before starting the containers. Use the hostname that mail clients will connect to. The check uses the machine’s trusted roots and works before DNS changes. For a private installation, add `--ca-file /path/to/trusted-root.pem` to select your organization’s trusted roots.

```sh
python3 check-tls.py mail.example.org
```

### Resume an interrupted setup

In the same `deploy/self-host` directory, check whether `.env` exists. If it is absent, correct the error and repeat the original configuration command with the same domain, hostname and storage choice. Setup reuses a valid `dkim/mail.key` left by the first attempt.

If `.env` exists, keep it in place. Check the saved mail domain, hostname and storage selection without printing credentials:

```sh
grep -E '^(MAILRS_DOMAIN|MAILRS_HOSTNAME|COMPOSE_FILE)=' .env
```

A fresh Kevy configuration omits `COMPOSE_FILE`. PostgreSQL setup writes `COMPOSE_FILE=compose.yml:compose.pg.yml`. Confirm these settings match the intended installation. To recover the public DNS record, run `python3 check-dkim.py example.org --print-record` with the saved mail domain. If the key is missing from an existing deployment, recover it from the installation backup before continuing. Once the DNS and certificate checks above pass, [start the server](#start-the-server).

## Start the server

From a release kit with bundled image digests, run the check for the storage you selected. For default Kevy, use `python3 check-release.py --expect-backend kevy --check-configured-volumes`. For PostgreSQL 18, use `python3 check-release.py --expect-backend postgres --check-configured-volumes`. Resolve any mismatch before starting the services. If the wrong backend appears, check whether the shell overrides the kit’s `COMPOSE_FILE`.

The pre-start release check printed by setup verifies the configured data volumes. If it reports a mount mismatch, check the named service in your Compose overrides. The core, receiver, sender and web services must use the same writable mailbox volume and subdirectory. Shared Kevy and PostgreSQL each need their own writable volume. Run the check again before creating containers.

```sh
docker compose config --quiet
docker compose up -d --wait
docker compose ps
curl -fsS http://127.0.0.1:3100/api/readiness |
  python3 -c 'import json, sys; sys.exit(0 if json.load(sys.stdin).get("status") == "ready" else "Mailbox core is not ready")'
```

For an installation using the kit’s bundled image digests, run `python3 check-release.py --running` from this directory to confirm each Mailrs container starts the expected service from the release image and all required containers are healthy. The check also compares each container with the current Compose service settings. If it reports a difference after an edit to the installation, review the changed settings, run `docker compose up -d --wait` to apply them and repeat the check. Restarting an existing container retains the settings it was created with. The check reads the version and storage health from the running web service. If the kit contains `COMMIT`, it also compares the reported source revision. The receiver prepares the incoming queue before opening its SMTP ports. The release check fails if the core cannot report the recovery count and prints a warning if messages await recovery.

Both Mailrs images include the project licenses, the attribution for the Japanese financial institution names used in fraud checks, and the source URLs and checksums of the OCR models in `/usr/share/doc/mailrs/`. In the installation archive, see the root license files, `crates/fraud/data/jp-bank-names.NOTICE` and `crates/ocr/models.tsv`.

The readiness endpoint returns HTTP 503 when the mailbox core cannot serve requests. Run `curl -fsS http://127.0.0.1:3100/api/health` on the mail host to check the storage services. A healthy installation reports `ok: true` and `kevy: true`. With the default Kevy mailbox, `pg` is null. With PostgreSQL 18, `pg` is true. When the mailbox core is down, `pg` can also be null on a PostgreSQL installation because the web service cannot identify the backend. Check readiness and the core logs first. If the core is ready and `pg` is still null on a PostgreSQL installation, check whether `docker compose config --services` lists `postgres`. Run the command from the installation directory using the Compose files selected by setup. If `pg` is false, inspect `docker compose logs postgres`. If readiness returns HTTP 503, inspect `docker compose logs core`.

If web sign-in fails while the core reports ready, check the `kevy` field in `/api/health`. Both mailbox backends use shared Kevy for authenticator settings. If `kevy` is false, run `docker compose ps --all kevy` and `docker compose logs --since 10m kevy web` from the installation directory. If the service stopped, start it with `docker compose up -d --wait kevy`, keeping its existing data volume. Check that `ok` and `kevy` are both true, then sign in from a private browser window with an enrolled account and confirm that its authenticator code opens the inbox.

If the core is ready but receiver or sender stays unhealthy, inspect `docker compose logs receiver sender`. If the receiver reports `cannot prepare incoming spool`, check that its service user can write to `/data/.spool/incoming/tmp` and `/data/.spool/incoming/new`. A cross-device error means those directories are on different mounts. Put them on the same writable mailbox volume, preserving queued files. After correcting the mount or its permissions, run `docker compose up -d --wait` and repeat the release check.

If the logs report a permission error writing the liveness file, check the service identity and ownership of its shared volume:

```sh
docker compose exec -T receiver sh -c 'id; ls -ldn /data'
docker compose exec -T core sh -c 'id; ls -ldn /data'
```

On an older PostgreSQL installation, a root-owned mailbox volume can prevent the service account from writing under `/data/ops`. Verify the images match your kit. For a migration from a root-running SQL core, follow the cold-backup and ownership steps in [Upgrade and roll back](#upgrade-and-roll-back).

If an IMAP client can sign in but cannot list or open a mailbox on a Kevy installation, inspect `docker compose logs core` and check the mailbox volume. The core must be able to read its configured Maildir root and both the `new` and `cur` directories of a populated mailbox. If an IMAP copy or move fails, also inspect the destination folder’s `new`, `cur` and `tmp` directories. A mailbox that has signed in can report a storage error even before it receives its first message. If an attachment indexing run pauses at the same time, keep its checkpoint. Reconnect the original volume or correct its permissions, reopen the mailbox in the client, then resume the indexing run. Confirm the message is still in its source folder before retrying a move. Creating empty replacement directories over a missing volume can hide the original mail.

Configure your HTTPS reverse proxy to forward the public mail hostname to `127.0.0.1:3100`, including WebSocket upgrades. Keep the core RPC service and kevy on the Compose network. Use submission on 587 with STARTTLS or 465 with implicit TLS. IMAP over TLS listens on 993. Apply host firewall rules for the mail protocols you intend to offer.

Before moving your MX or giving users credentials, copy `check-mail-ports.py` to another machine with Python 3 and run it there. Use the public mail hostname. The check connects to every IPv4 and IPv6 address the machine resolves, verifies the hostname and certificate chain, and checks the SMTP or IMAP service on each port. On ports 25 and 587 it checks that the server waits for TLS before advertising PLAIN or LOGIN. On submission ports it also checks that the server offers password authentication over TLS. It runs without mailbox credentials. If you offer POP3, add `--check-pop3` to check port 995. The probe checks the certificate and confirms that the server advertises stable message identifiers (UIDL).

```sh
host=mail.example.org
python3 check-mail-ports.py "$host"
```

To check a planned address before publishing its A or AAAA record, add `--address` for each IP. Use your public hostname so TLS still checks the certificate your users will see.

```sh
python3 check-mail-ports.py mail.example.org --address 192.0.2.10 --address 2001:db8::10
```

If the mail hostname also serves webmail, add `--check-https` to verify the proxy on port 443 at each address. The probe sends the mail hostname as TLS SNI and the HTTP Host and requires `/api/readiness` to return HTTP 200 with `"status":"ready"`. An HTML response can indicate that the proxy routed the request to another site.

After publishing DNS, repeat the check without `--address` to verify the addresses that resolve. The IMAPS check sends a CAPABILITY command and verifies the reply.

Expect an `OK` for inbound SMTP (25), implicit TLS submission (465), STARTTLS submission (587), and IMAPS (993) on each address. A failure names the address and port and makes the command exit with an error. If just one address fails, check its routing, firewall and DNS record. If only port 25 times out, repeat the check from another network. Some providers restrict outbound SMTP on the machine running the check. For TLS errors, check the certificate chain, hostname and file permissions and inspect the core and receiver logs. Use a machine with IPv6 connectivity to verify a published AAAA record.

For Caddy running on the Docker host, add this site to the Caddyfile. Replace the hostname with `MAILRS_HOSTNAME` and use absolute paths to your certificate and key that the Caddy service can read.

```caddyfile
mail.example.org {
    tls /srv/mailrs/certs/fullchain.pem /srv/mailrs/certs/privkey.pem
    reverse_proxy 127.0.0.1:3100
}
```

When the HTTPS proxy runs on the Docker host, the web container usually sees the Compose network gateway as its peer. Inspect the network used by the web service:

```sh
docker inspect --format '{{range $name, $net := .NetworkSettings.Networks}}{{println $name $net.Gateway}}{{end}}' "$(docker compose ps -q web)"
```

Set `MAILRS_TRUSTED_PROXIES` in the installation’s `.env` to the proxy’s actual peer address, using `/32` for IPv4 or `/128` for IPv6. For example, if Caddy connects from `172.19.0.1`, set `MAILRS_TRUSTED_PROXIES=172.19.0.1/32`. A proxy in its own container uses its own address. Trust only addresses controlled by the proxy and recheck the address after recreating the network. Apply the setting with `docker compose up -d --wait web`. Mailrs uses it to recognize HTTPS for JMAP password sign-in and to attribute login attempts to the client IP.

### Repeated password failures

The login guard shares failures across webmail, JMAP, DAV, SMTP submission, IMAP, POP3 and ManageSieve when the services use the same network Kevy. Failures against five distinct mailbox addresses within a rolling hour block new password authentication from that source for an hour. Repeated blocks can last up to 24 hours. IPv4 uses one address and IPv6 uses a /64. A shared office or carrier address therefore shares the source limit.

Five consecutive failures against a mailbox within 24 hours require administrator approval for a new password login. Open webmail and enter the mailbox password. The page asks for a code even when the password is wrong. With an enrolled authenticator, use its code or a backup recovery code. For accounts without an authenticator a correct password queues a ten-minute code for active super administrators. Before sharing it, confirm the owner and the IP in the message through a known channel. The code works once for that mailbox and IP. Completing the web login clears the account challenge. For a client without an administrator-code field, complete that web login and retry the client. A source block takes precedence.

An ordinary delivery alias receives mail in its target mailbox. Sign in using the account address. Creating an alias grants no sender identity. To send from a specific alias, grant that address to the originating account under Send As. Before upgrading, inventory integrations that sent from an alias and authorize the ones you intend to retain. Update the core before the web API and receiver so principal status checks are available.

Established sessions continue to work. Outside a blocked source, previously issued app passwords can keep mail clients connected during account approval. Keep a reachable super-administrator mailbox, including when the challenged mailbox belongs to the administrator. Check the sign-in records and the outbound queue if approval mail is delayed.


Validate and reload the proxy configuration. From another machine, run the same readiness check through your public HTTPS hostname.

```sh
curl -fsS https://mail.example.org/api/readiness |
  python3 -c 'import json, sys; sys.exit(0 if json.load(sys.stdin).get("status") == "ready" else "Mailbox core is not ready")'
```

If the hostname still routes to your existing server, test the replacement proxy directly from an external machine. Replace the example hostname and IP with yours. This keeps the hostname for certificate verification and connects to the specified IP. Check for `"status":"ready"` and repeat the public DNS check above after cutover.

```sh
curl --disable --noproxy '*' --resolve mail.example.org:443:192.0.2.25 \
  -fsS https://mail.example.org/api/readiness
```

If the local check succeeds and the public one returns HTML or redirects to a login page, check which proxy route handles `/api/readiness`. Once the public check succeeds, open the same HTTPS hostname in your browser. [Caddy reverse proxy](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy) · [Caddy certificate configuration](https://caddyserver.com/docs/caddyfile/directives/tls)

Open `/docs.html` on your mail hostname for the interactive REST reference. Its requests go to that installation. The same host serves the OpenAPI document at `/openapi.json` and a text reference at `/llm-full.txt`. Use an API key issued by that installation for authenticated calls.

### Publish an inbound MTA-STS policy

Other mail servers can use MTA-STS to verify TLS when delivering to your domain. Start in testing mode. For the example domain, point `mta-sts.example.org` at the HTTPS host and create `tlsrpt@example.org` to receive TLS reports. Use the actual MX hostnames for the domain, including every backup MX that should receive mail.

Create the policy file with CRLF line endings, replacing the MX hostname. Give Caddy read access to the file.

```sh
sudo install -d -m 755 /srv/mailrs/policy/.well-known
printf '%s\r\n' 'version: STSv1' 'mode: testing' 'mx: mail.example.org' 'max_age: 86400' |
  sudo tee /srv/mailrs/policy/.well-known/mta-sts.txt >/dev/null
```

Add a separate site to the Caddyfile. Allow Caddy to obtain a publicly trusted certificate for the policy hostname, or configure one that covers that name.

```caddyfile
mta-sts.example.org {
    handle /.well-known/mta-sts.txt {
        root * /srv/mailrs/policy
        header Content-Type "text/plain"
        file_server
    }
    respond 404
}
```

Reload Caddy and confirm that `curl --fail https://mta-sts.example.org/.well-known/mta-sts.txt` returns the policy directly with HTTP 200. Then publish the two TXT records below. Use a new alphanumeric policy ID whenever you change the policy.

```dns
_mta-sts.example.org.   IN TXT "v=STSv1; id=2026112701"
_smtp._tls.example.org. IN TXT "v=TLSRPTv1; rua=mailto:tlsrpt@example.org"
```

Review reports and verify that each MX offers STARTTLS on port 25 with a trusted certificate for its name. Switch to `mode: enforce` and change the DNS policy ID when every MX passes. A sender using a cached enforcing policy can defer delivery while a server or certificate is misconfigured. To withdraw enforcement, serve `mode: none`, update the ID, and keep the HTTPS endpoint and TXT record available through the previous policy's cache lifetime. [MTA-STS](https://www.rfc-editor.org/rfc/rfc8461.html) · [SMTP TLS reporting](https://www.rfc-editor.org/rfc/rfc8460.html)

### Renew the mail certificate

Before the current certificate expires, obtain a new full chain and matching private key for the public hostname. Check the renewed files before replacing the current pair. From the installation directory, use your public hostname and the paths to the staged files. An `OK` confirms the key pair, hostname, validity dates and trust chain.

```sh
python3 check-tls.py "$host" --cert /path/to/renewed/fullchain.pem --key /path/to/renewed/privkey.pem
```

Keep a protected copy of the current pair for rollback. Stage the renewed files in `certs/` with the ownership and permissions of the working pair. Check that UID/GID 10001 can read both, then rename each staged file over its configured name. Replace the files inside the mounted directory so the containers see the change. If you copied the files from a certificate manager, configure its renewal hook to repeat the staging and checks after each renewal.

The receiver and mailbox core in this release check their files once a minute. They keep the last usable pair while a replacement is incomplete. Existing connections continue on their established TLS sessions. Allow both services to complete a check before verifying new connections.

Copy the renewed public full chain to the external probe machine. Run the following check to compare the leaf certificate served on every IPv4 and IPv6 address on ports 25, 465, 587 and 993. Add `--check-pop3` if port 995 is enabled. A listener still serving the previous, unexpired certificate reports a fingerprint mismatch.

```sh
python3 check-mail-ports.py "$host" --expect-cert fullchain.pem
```

Each successful check prints the leaf certificate’s expiration in UTC. For monitoring, add `--min-valid-days 7` to return a failure if any mail port has less than seven days remaining. Adjust the interval to your renewal schedule.

For a Caddy HTTPS proxy using the same certificate, run `caddy reload --force --config /etc/caddy/Caddyfile` on the proxy host (adjust the path for your installation). On the external probe machine, include HTTPS to check the renewed leaf and webmail readiness on every address:

```sh
python3 check-mail-ports.py "$host" --expect-cert fullchain.pem --check-https
```

If the proxy manages its certificate separately, run the mail fingerprint check above, then run the probe with `--check-https` and omit `--expect-cert` to check trust, hostname and readiness across the services.

If a mail port still presents the old certificate after two minutes, check the file paths and permissions and inspect `docker compose logs core receiver`. For an older installation without automatic renewal, schedule a brief mail interruption and run `docker compose restart core receiver` followed by `docker compose up -d --wait`. To roll back, reinstall the saved pair, allow the mail listeners to reload (or restart the older services), reload the HTTPS proxy and verify against the saved public certificate.

## Create and check a mailbox

Use Python 3 on the Docker host. The command prompts twice for a password of 12 to 1024 characters and creates a regular mailbox. It checks the same common-password list as the web app.

```sh
python3 create-mailbox.py reader@example.org --name Reader
```

Use an address on the configured email domain. If the command reports that the domain is not served, compare the address with `MAILRS_DOMAIN` in your installation. An address already in use or awaiting deletion is reserved. Repeating the command preserves the existing mailbox and password. If the service times out or returns HTTP 503, check the core service with `docker compose ps` and `docker compose logs core`. Once it is healthy, try signing in with the address and password you entered. If creation still needs to finish, repeat the command with the same details.

If this is the domain’s first mail server, start with the [direct inbound delivery check](#test-incoming-mail-before-switching-mx) below. Once the message arrives, publish an MX at the domain itself, for example `example.org. IN MX 10 mail.example.org.`. If the domain publishes `0 .` (null MX), replace it with the new MX in one DNS change. From another network, run `dig +short MX example.org` with your domain and confirm the answer names your mail host. Then test outbound delivery and reply from the external account. [Null MX in RFC 7505](https://www.rfc-editor.org/rfc/rfc7505.html#section-3)

If you are replacing an existing mail server, keep the current MX active for the following outbound and direct inbound checks.

Sign in to the new installation and send a message with a unique subject to an account you control at another provider. Open the received message’s original headers there. In the receiving provider’s authentication results, check for SPF and DKIM passes and a DMARC pass for your visible From domain. Verify the sending IP against the address you expect. Keep the message so you can test the reply once public DNS points to the new server.

If the web app says it could not confirm the send, leave the draft open. Open Sent in a second tab and look for the test subject, recipient and time. Check the external mailbox as well, including its spam folder. Mailrs saves the Sent copy before adding the message to the outgoing queue. Receipt at the other provider confirms delivery. If the message has not arrived, check for a delivery failure notice and have the administrator inspect the outgoing queue before deciding whether to send again.

### Test incoming mail before switching MX

On an external mail host you control that can send on TCP 25, deliver one message straight to the new hostname. Use an envelope sender belonging to your test domain, from a host authorized to send for that domain, and a recipient you have already created on Mailrs. The example uses curl with SMTP and TLS support. Set the address variable to the new server’s reachable IP. The probe connects there even if public DNS still points to the old host. Keep the public mail hostname in the URL so curl verifies the server certificate. For IPv6, enclose the address in square brackets.

```sh
host=mail.example.org
address=192.0.2.25
sender=operator@sender.example.net
recipient=reader@example.org
probe=$(python3 -c 'import uuid; print(uuid.uuid4().hex)')
printf '%s\r\n' "From: $sender" "To: $recipient" \
  "Date: $(LC_ALL=C date -u '+%a, %d %b %Y %H:%M:%S +0000')" \
  "Message-ID: <$probe@${sender#*@}>" "Subject: Mailrs delivery check $probe" \
  '' "Direct delivery to $host." |
  curl --disable --silent --show-error --verbose --ssl-reqd --max-time 60 \
    --noproxy '*' --resolve "$host:25:$address" \
    --url "smtp://$host:25" --mail-from "$sender" --mail-rcpt "$recipient" --upload-file -
```

Record the final SMTP reply after the message body. Open the mailbox on the new installation and look for the unique subject. If the webmail hostname still leads to the old installation, temporarily map it to the new address on your test device before signing in. Remove the override after the check so the device follows public DNS at cutover. If the sender sees a timeout after uploading the message, check the mailbox and receiver logs before repeating the test.

For an existing installation, switch public routing after confirming both directions. If the mail hostname changes, point the domain’s MX to the new hostname (for example, `example.org. IN MX 10 mail.example.org.`). If the MX already names the mail hostname you are keeping, update that hostname’s A and AAAA records or its load balancer. Check `dig +short MX example.org`, `dig +short A mail.example.org` and `dig +short AAAA mail.example.org` against the planned destinations. Reply from the external mailbox and confirm the reply arrives. Move it or mark it read and check that the change appears on another device.

If the test message does not arrive, ask the sending administrator for the final SMTP reply after the message body and its timestamp. Mailrs replies with `250 2.0.0 OK: queued as <id>` after writing the message to its incoming queue. To trace that acceptance in the installation directory, replace `QUEUE_ID` below with the ID from the reply. Take the `file` value from the matching receiver entry and use it in the second command.

```sh
docker compose logs --no-color --since 24h receiver | grep -F -- 'QUEUE_ID'
docker compose logs --no-color --since 24h core | grep -F -- 'SPOOL_FILENAME'
```

The core logs the completed delivery or the recipients still awaiting retry. Use the [local delivery recovery procedure](#recover-an-incomplete-local-delivery) if the message was set aside. A temporary `451` reply leaves the sending server responsible for retrying.

## Set up the first administrator

### Reserve the V3 installation identity (development builds)

From the installation kit, start the shared store and reserve the first administrator’s username. This works before configuring a mail domain. Choose an ASCII username starting with a letter. It can include digits, dots, underscores and hyphens, up to 64 characters.

```sh
docker compose up -d --wait kevy
python3 setup-admin.py --username operator
```

The command prints the immutable installation and founding administrator IDs. Retrying with the same username returns the original IDs. A different username is rejected. Both mailbox backends use the shared volume for this record.

To enroll the first passkey, choose a new private file on the installation host.

```sh
python3 setup-admin.py --username operator --enrollment-file ~/mailrs-admin-enrollment
```

Open `/admin/enroll` on the administrator’s HTTPS origin. Enter the username and the code from the file, then follow the browser’s passkey prompt. Setup creates the file with mode 0600 and refuses to overwrite an existing path. The code expires after ten minutes. Starting registration consumes it and gives the browser five minutes to finish. To restart an interrupted enrollment, issue a new code to a new file. Reissuing cancels the previous code and its pending registration. After successful enrollment, remove the local code file. A registered first passkey cannot be replaced using bootstrap.

### Add a backup passkey or an authenticator

Sign in at `/admin/login` with the administrator username and open `/admin/passkeys`. You can register another passkey there and label it by device. Keep at least one registered passkey available for sign-in.

To require an additional code, choose **Set up authenticator**. Enter the setup key in your authenticator app using time-based codes (SHA-1, six digits, 30 seconds). Enter its current code and choose **Confirm enrollment**. Save all eight backup codes before leaving the page. Enrollment ends your existing management sessions. At the next sign-in, enter a fresh authenticator code or one unused backup code and complete the passkey prompt. A successful sign-in consumes that code.

If you lose the authenticator app, use one backup code to sign in. On the passkeys page, enter a different unused backup code and choose **Disable authenticator**. Sign in again to enroll a replacement. If you have lost every sign-in factor for the installation owner, use the encrypted owner recovery kit below.

### Installation owner recovery kit

Run the following commands on the custodian's device with `age` installed. Use a separately held age identity. For a remote installation, put `--ssh user@host --installation /absolute/compose/directory` before the subcommand. The private age key stays on the custodian's device. The installation host needs access to the shared store and the core image while its Web and SMTP services can stay stopped.

```sh
python3 recovery-kit.py prepare --recipient "$AGE_RECIPIENT" --file owner-kit.age
python3 recovery-kit.py activate --identity owner.agekey --file owner-kit.age --generation "$GENERATION"
python3 recovery-kit.py status
python3 recovery-kit.py redeem --identity owner.agekey --file owner-kit.age --generation "$GENERATION" --number 1 --enrollment-file ./owner-enrollment
```

Use the generation printed by `prepare` as `GENERATION`. For DevOps SecretStore, replace `--file owner-kit.age` with `--secretstore` on each command. Preparation verifies the stored ciphertext by reading it back. Activation requires its successful decryption, invalidates outstanding management sessions, and records the new custodian's recipient fingerprint. To transfer custody, prepare a fresh kit for the new recipient and have the new custodian activate it. The earlier generation then expires. Remove the former custodian's host and SecretStore access as part of the handover.

Each kit holds eight numbered, single-use proofs. Redemption creates a new private enrollment file and authorizes it for ten minutes. Open `/admin/enroll` with the current owner's username and file contents. After a failed or interrupted command, check the remaining count and retain the private file until you establish whether that proof was consumed. Restoring a backup invalidates its kit. The installation owner must prepare and activate a fresh generation on the restored host. Host administrators retain the separate local rescue command.

### Hosted production installation

The hosted Compose file uses the service name `fastcore`. The administrator tools use the installed core image so host recovery can run during a registry or DNS outage. Keep that image on the host and keep the shared store running. On that host, run the v3 setup tool from the release checkout with `--installation /apps/mailrs --core-service fastcore`. For example, read the current installation identity before issuing an enrollment grant:

```sh
python3 deploy/self-host/setup-admin.py --installation /apps/mailrs --core-service fastcore --status
```

On the custodian’s device, pass `--ssh "$MAILRS_HOST" --installation /apps/mailrs --core-service fastcore` before each recovery subcommand. For example:

```sh
python3 deploy/self-host/recovery-kit.py --ssh "$MAILRS_HOST" --installation /apps/mailrs --core-service fastcore status
```

Use `--secretstore` for hosted kit preparation and activation. The hosted console defaults to `https://mail.golia.ai/admin/login`. If operators use a dedicated HTTPS origin, configure `MAILRS_ADMIN_ORIGIN` on the Web service before enrolling the first passkey.

### Transfer installation ownership to another administrator

The receiving administrator must first enroll their own passkey for an instance-wide administrator account. In **Server → Instance administrators**, the current owner selects that administrator and starts the transfer. Share the offer ID with the recipient and confirm their age public key. The offer expires after one hour. Either party can cancel it before acceptance.

On the new custodian's device, prepare a fresh kit using the offer ID and a different age recipient from the active kit. Use a new path for the proof file. The commands below use a local encrypted file. For DevOps SecretStore, substitute `--secretstore` for `--file successor.age` in both commands.

```sh
GENERATION=$(python3 recovery-kit.py prepare --handoff "$OFFER_ID" --recipient "$NEW_AGE_RECIPIENT" --file successor.age)
python3 recovery-kit.py stage-handoff --identity successor.agekey --generation "$GENERATION" --file successor.age --proof-file ./handoff-proof
```

The receiving administrator signs in with their own passkey, opens **Instance administrators**, checks the named recipient and enters the proof from the private file. Acceptance changes ownership, activates the new kit, expires the former kit and ends existing management sessions. Sign in again to confirm the new owner. The new custodian should retain the encrypted kit and its private age identity separately. Proof 1 was consumed at acceptance. Proofs 2 through 8 remain for recovery. Remove the temporary proof file after confirming acceptance. The former owner still has an instance administrator account until it is retired. Review their host and SecretStore access separately.

Run `python3 setup-admin.py --status` on the installation host to read its immutable identity, founding administrator ID, username, and creation time as JSON. A fresh installation reports `{"installation":null}`. The command needs the shared state store and works while Web, SMTP, and the mailbox core are stopped. Compare this record before and after restoring a backup. For v3 images that advertise the management restore hook, the volume tool starts only the restored shared store, rotates the management session epoch, records the change in the audit log, and stops the store. Existing administrator cookies and unfinished passkey logins then expire. A backup may contain a passkey retired after the backup date. The restore hook invalidates every restored administrator passkey. Use the host recovery command below for each enrolled administrator and register a fresh passkey before signing in.

The web API uses `https://` plus `MAILRS_HOSTNAME` for the administrator origin by default. To use a dedicated management hostname, set `MAILRS_ADMIN_ORIGIN` in the installation’s `.env` to the exact HTTPS origin, with an optional port and no trailing slash. Keep this origin stable so authenticators recognize the installation. After enrollment, open `/admin/login` at the same origin and enter the administrator username. Verify the passkey prompt to establish a 30-minute management session. Use **Sign out of administration** to end it immediately. Personal webmail keeps its own sign-in. In the management console, select **Domains** to list, add, check, or remove a hosted domain. This page works before you have a mailbox. A domain change or DNS check requires a passkey sign-in within the last ten minutes. After signing in again, review and submit the action. Domain administrators see only their delegated domains. Adding or removing a hosted domain requires an instance administrator.

In **Server → Recall batches**, an instance administrator can review a pending batch, confirm that the eligible conversations should be held, discard the proposed hold, or return a held batch to its readers. The confirmation dialog shows the affected count. Each decision requires a passkey sign-in within the last ten minutes. If another operator is processing the batch, refresh its state. A pending batch marked **Hold requested** or **Discard requested** has a recorded choice. If processing stopped, submit the available action again to finish that choice. If audit storage becomes unavailable during a decision, check the batch and its audit history before submitting it again.

Open **Server → Administrator passkeys** to add a backup authenticator. Give each key a short name that identifies its device. The table marks the key used for the current session. Removing a key ends sessions signed in with it and leaves other enrolled keys usable. Removing the last key requires the installation host's recovery procedure. Each administrator manages their own keys, including administrators delegated to a domain.

To provision another **instance-wide administrator**, choose a separate username and run the following from the installation host. Give the new enrollment file to its intended operator through a private channel. They register their own passkey at `/admin/enroll`. Repeat the command with a fresh file if their initial grant expires. Each administrator has a separate identity and session history.

```sh
python3 setup-admin.py --add-instance-admin second.operator --enrollment-file ~/mailrs-second-enrollment
```

To delegate individual hosted domains, sign in to **Instance administrators**, choose **Delegate domains**, enter a new username, and select the domains this operator manages. The console displays a ten-minute enrollment code once. Deliver it privately to its intended operator for use at `/admin/enroll`. A domain administrator can list the assigned domains and check their DNS. Adding and removing hosted domains and managing administrators require an instance administrator. The directory lists each operator’s current scope. Choose **Edit domains** to change an existing delegation. Clearing every selection removes all domain access on the operator’s next request, including in existing sessions. If another administrator saves first, reopen the editor and review the current assignment before saving.

To investigate failed passwords, open **Server → Sign-ins** at `/admin/sign-ins` with an instance administrator passkey. The service at `/api/admin/auth-events` lets you filter attempts by account, source address, protocol, outcome and time. It requires the same installation management session as the page.

Instance administrators can review the latest 200 events at `/admin/audit-log`. Filters apply within those events. Use the export for older retained records. Each export records the administrator ID and the number of rows returned. The HTTP export at `/api/admin/audit-log/export` requires a recent passkey sign-in. After signing in again, request the export again. A delegated domain administrator cannot read installation-wide audit events through these routes.

When upgrading an installation that ran an early 3.0 development build, stop its old Web API and administrative writers before starting the replacement. The new process copies the existing management directory on first access and preserves administrator IDs, scope revisions and passkeys. The factor revision stream moves to the audit shard on its first update. A factor recovery or session revocation requires its audit entry to commit with that revision. Take the shared store backup before the switch. Restore that backup as part of rolling back to the earlier development build.

To retire a named administrator, open **Instance administrators** and confirm the username and ID. On the installation host, substitute both values in the following command. Their management sessions and pending sign-ins lose access. Provisioning the same username later creates a new ID and requires a new passkey. The current owner must transfer ownership before their administrator identity can be retired.

```sh
docker compose run --rm --no-deps -T --entrypoint mailrs-bootstrap-admin core retire-instance-admin second.operator ADMIN_ID
```

In the management console, open the administrator sign-in page and choose **Sign out of administration on all devices**. If prompted for a fresh passkey sign-in, review the action and choose it again. To perform the same revocation from the installation host, run

```sh
docker compose run --rm --no-deps -T --entrypoint mailrs-bootstrap-admin core revoke-sessions operator
```

The next management request requires a new passkey sign-in. An assertion started before revocation also expires. Mailbox sessions stay usable. This command requires the shared store and works while Web and SMTP are stopped.

If an administrator loses their passkey, prepare a replacement on the installation host while the shared store is available. The web, SMTP and mailbox core processes may be stopped. Run this from the installation directory, using a new private filename:

```sh
python3 setup-admin.py --recover operator --enrollment-file ~/mailrs-recovery-enrollment
```

This retires the administrator's old passkey and sessions immediately. When web service resumes, use the new grant at `/admin/enroll` on the original management origin and register the replacement passkey. The grant expires after ten minutes. If the grant expires or registration is interrupted, run the following with the same administrator username and a new filename. This renews unfinished enrollment for an existing administrator of any scope. An already registered passkey is preserved.

```sh
python3 setup-admin.py --reissue operator --enrollment-file ~/mailrs-recovery-retry
```

If host execution was interrupted, try the saved grant first. Recovery preserves the administrator ID, ordinary mailboxes and their sign-ins.

Create aliases only for a source domain in the hosted directory or in `MAILRS_LOCAL_DOMAINS`. This also applies to catch-all aliases. Removing a domain from the directory keeps its accounts, mail, aliases and groups. A domain named in `MAILRS_LOCAL_DOMAINS` continues to receive mail. Add the domain again to resume directory-based hosting with its existing data.

The V3 SQL core marks existing domains as hosted at schema 76. Schema 77 adds separate identifiers for a user and the mailbox they own. Accounts created through either V3 core receive both identifiers. Existing SQL accounts keep their data and have empty identity columns until backfill. Record the schema version of your backup and rehearse restoring that exact version in an isolated installation. Before reopening a rolled-back installation to traffic, reconcile mail accepted since the snapshot, queue state, and intervening credential revocations.

On a quiescent, upgraded **copy** of the source, run `mailrs-core-sync --backfill-identities --from <core-rpc-url> --dry-run` with the source core RPC secret in `MAILRS_CORE_SYNC_SECRET_FROM`. The migration inventory checks the underlying Fastcore account records against the directory index and stops on unreadable rows or inconsistent addresses. On SQL it reads the account table directly. Compare the count with your source backup. Run the same command without `--dry-run` to assign missing IDs, then repeat the dry run. It should report zero unmapped accounts. Keep this updated copy and its mapping for retries. Applying the mapping invalidates old unbound mailbox sessions, API keys and mail-app passwords. Schedule user sign-in and replacement of service and device credentials around cutover. Existing V3 bindings survive a transfer that preserves both IDs.

Keep both cores offline to users and delivery while running the transfer. A V3 transfer copies the assigned identity pair across cores. A conflicting address, an ID belonging to a different address, or a directory without IDs requires reconciliation before copying. Independent backfills of two copies of a legacy database produce different identities. Use one mapped source snapshot for all retries. Compare source and destination inventories, including inactive accounts and pending purges, before reopening the installation.


### Review aliases before upgrading from 2.x

With writes stopped, save the full instance administrator response from `GET /api/admin/aliases` in a private file. Compare it with the shared store from the same isolated snapshot. From the installation directory run

```sh
(umask 077 && docker compose run --rm --no-deps -T --entrypoint mailrs-bootstrap-admin core review-legacy-aliases < aliases.json > legacy-alias-review.json)
```

The report counts matching, inactive and malformed legacy records. It lists the old source and destination of every active route missing from or differing from the current directory. A missing route may have been deliberately deleted. Confirm each discrepancy against the intended routing and resolve malformed rows before cutover. Create approved routes through **Server → Aliases** and verify delivery. V3 leaves both the legacy hash and the current routing table intact when Web starts or restarts.

### Inventory legacy agent keys before upgrading

For a single account, pipe its saved 2.x agent-key listing into `python3 inventory-agent-keys.py` from the installation directory. This counts listed keys by scope and prints no key names or prefixes.

For a store-wide check, restore the 2.x side-store snapshot into an isolated installation with writers stopped. Point the V3 bootstrap utility at this copy using `MAILRS_KEVY_URL`. Save the complete `GET /api/admin/accounts` JSON response from that same isolated snapshot in a private file. Both installation kits expose the same utility inside the core image. From the isolated installation directory run

```sh
docker compose run --rm --no-deps -T --entrypoint mailrs-bootstrap-admin core inventory-agent-keys < accounts.json
```


The JSON report counts persisted scope categories, malformed rows or index entries, older unhashed indexes, rows or indexes with a missing counterpart, and extra indexes that point to the same row. It emits counts only. A successful exit means the scan finished. Review every anomaly before migrating grants. The report also counts directory entries and key records whose exact owner address is absent from that directory. A store read error, including an unexpected storage type, fails the scan without a partial report.

### Inventory historical Web API permission overrides

Use the same isolated shared-store snapshot and account directory to inspect the documents written by the 2.x Web API.

```sh
docker compose run --rm --no-deps -T --entrypoint mailrs-bootstrap-admin core inventory-web-overrides < accounts.json
```

The report counts documents containing grants, denials, privileged grants, unrecognized formats, mixed-case addresses and addresses absent from the directory. Categories can overlap. Review these counts separately from effective PostgreSQL overrides, which are stored in SQL, and from permission groups. The Web API accepted arbitrary JSON, so treating its stored documents as approved authorizations during migration could activate previously ineffective privileges.

### Existing 2.x mailbox administrator

Create the administrator’s mailbox with `create-mailbox.py` and confirm that its owner can sign in. During a maintenance window, run the following command from the installation kit, using the mailbox address you used at creation. Both commands accept an internationalized domain in Unicode or ASCII form:

```sh
python3 setup-admin.py admin@example.org
```

The script checks the exact mailbox address with the running core before stopping any services. If it reports “Mailbox not found”, check the spelling or create the mailbox first. It records which of web, receiver and core are running and stops those services for the grant. Even if the grant fails, it restarts their existing containers and waits up to 180 seconds for their health checks. On Compose versions without `start --wait`, it reads health from `docker compose ps`. A web or receiver service you stopped for maintenance stays stopped. Shared Kevy and the optional PostgreSQL database stay online. If a service fails to recover, inspect `docker compose ps --all` and `docker compose logs core receiver web`. Correct the reported problem and start the affected service before retrying setup.

On v3 the address form grants legacy mailbox permissions. Sign in to webmail with the mailbox address to check access to its inbox. To verify the grant, sign in at `/admin/login` with an instance administrator’s username and passkey, open **Audit log**, and look for `account.permissions_set` with actor `host` and the selected address. Repeating setup for the same administrator leaves its permissions and audit history intact. The command refuses a second administrator. For delegated administration, open **Instance administrators** in the management console and select the hosted domains for the operator.

To create another mailbox, sign in to the management console and open **Accounts → Add account**. Enter the username (the part before `@`), your mail domain and a password. You can also enter a display name. Select **Save**. If the console requests fresh authentication, sign in again with your administrator passkey. The new user can sign in with the full email address and password.

### Watch a live SMTP session

Sign in with an instance administrator’s passkey and open `/protocol` on your webmail host before starting the SMTP connection you want to observe. Wait for **connected**, then submit a test message from your mail client. Select the connection to see its commands and the receiver’s replies. On a phone, use **Sessions** to select a connection and **Event stream** to follow activity across connections. A closed connection disappears from Sessions. For an earlier delivery, check `docker compose logs receiver core`.

## Connect mail clients

On the first IMAP connection, the client can discover Sent, Drafts, Junk and Trash by their folder roles. If your client asks you to choose a drafts or sent folder, select the matching server folder so you can open the same messages from your other devices.

Mailrs groups Trash by conversation. In an IMAP client, moving a reply to Trash also puts the original message and copies filed in other folders into Trash. Clients that mark messages for deletion apply this change when they expunge a folder such as Inbox. Expunging a draft removes that draft. To bring the conversation back, move a message from Trash to Inbox. An ordinary IMAP EXPUNGE inside Trash permanently removes every copy marked for deletion there. Clients can use UID EXPUNGE to remove just the selected copies.

### Connect the Mailrs app on iPhone or Android

For a mailbox hosted at `mail.golia.ai`, choose **GoliaMail** on the sign-in screen and continue at step 3. For your own installation, start at step 1.

1. Open your public webmail address in the phone’s browser, for example `https://mail.example.org`. Check that the sign-in page opens and that the phone trusts its certificate.
2. On the app’s sign-in screen, open the server selector and choose **Add server**. Enter the same HTTPS address and an optional name, then save. Check that your server is selected on the sign-in screen.
3. Enter the full mailbox address (for example, `reader@example.org`) and password. If the mailbox has two-step verification enabled, enter the six digits from your authenticator or one unused eight-character recovery code when prompted. A recovery code works once.
4. Open a message, send a reply and check it in the recipient’s mailbox. Close and reopen the app to confirm it returns to your mailbox.

### Bring existing mail into a mailbox

Sign in to the destination mailbox in the web client. Under **Settings → Account → Import mail**, choose an MBOX file exported from your old provider or mail app. Keep the original export until you have checked the results.

Mailrs recognizes the standard read marker, Mailrs folder headers and Gmail Takeout labels for Inbox, Sent, archived mail, Spam and Trash. Custom Gmail labels do not create folders. Check the import report for skipped, oversized or failed messages. If the upload stops or the mailbox reaches its quota, resolve the cause and upload the same file again. Mailrs skips messages whose Message-ID already exists in that mailbox. Entries without a Message-ID can be imported again.

Open a few messages from the old mailbox and compare the body, attachments and read state. When migrating with an IMAP client, choose its option to preserve received dates if it offers one. Compare a message’s received date on both servers as well as its sent date. Check Sent and archived mail separately before switching the domain's MX. In an IMAP client that uses server-side sorting, sort by sent date to compare the original chronology across time zones. Messages without a usable Date header are ordered by their mailbox arrival time.

Create, rename and delete personal labels in webmail. Refresh your IMAP client’s folder list to see the change. Deleting a label removes it from its conversations and keeps the mail. Labels named **All Mail** or **Review** appear inside **Labels** in IMAP so you can open both the label and the system folder. Copy a message into that folder and check that it appears there as well as in its original mailbox.

Choose folder names before copying mail. In this release, both mailbox backends support nested personal folders. **Work/Receipts** is a child of **Work**, while **Work.Receipts** is a separate top-level folder. Renaming a personal folder also moves its subfolders. Choose an unused destination, refresh the client’s folder list, and check the messages and flags under the new name. Older releases may support only top-level folders.

On PostgreSQL, deleting a personal folder requires schema 75 or later. Deletion removes messages filed only in that folder. Its subfolders and copies filed elsewhere stay available. System folders are protected. On Kevy, deletion needs access to the mailbox volume, including folders that hold other copies of the same message. If a folder holding another copy goes offline during deletion, users can still open their inbox when the account’s standard folders and catalog are available. Restore access to the missing folder and reconnect before creating, renaming or deleting another folder. Include the entire mailbox volume in your backups so that folder names and messages restore together.

To hide a folder in a client that shows subscribed folders, unsubscribe from it in the client’s folder list. Mailrs saves this choice for the account. Subscribe again to show the folder on your other devices. Its messages remain available throughout. Mailrs remembers the folder name. If you rename a hidden folder, its new name appears in the subscribed list by default. A folder later created under the old name stays hidden until you subscribe to it.

### Connect Thunderbird

For an address such as `reader@example.org`, Thunderbird looks for settings under the email domain `example.org`. Mailrs serves the settings on the webmail host. If the two hosts differ, publish the settings on the email domain as well. For example, add this route inside the existing Caddy site for `example.org` when it runs on the Docker host.

```caddyfile
handle /.well-known/autoconfig/mail/config-v1.1.xml {
    reverse_proxy 127.0.0.1:3100
}

handle {
    # Keep the domain website’s existing routes and fallback here.
}
```

If the domain website runs elsewhere, download the XML from the mail host without an email address in the query string. Validate the downloaded file with `python3 check-client-settings.py --stdin example.org mail.example.org < config-v1.1.xml` before publishing it at the same path on the domain website. This checks that both usernames use the shared `%EMAILADDRESS%` placeholder. Refresh the copy when the mail hostname or connection settings change. Check the public URL from another machine.

```sh
python3 check-client-settings.py example.org mail.example.org
python3 check-client-settings.py --mail-apps example.org mail.example.org
```

The `--mail-apps` check downloads the Outlook settings template, then checks Apple Mail profiles and Outlook Autodiscover replies for two different addresses on your domain. Each response must return the requested address for both IMAP and SMTP. If only the second request gets the wrong login, check whether your reverse proxy or CDN caches responses to Autodiscover POST requests. If the checker reports a redirect that loses the mailbox request, configure the HTTPS proxy to forward the POST body. The checker follows HTTPS 307 and 308 redirects with the original XML body.

To check whether at least one of the two HTTPS locations works, add `--discover`. If you publish the file at `https://autoconfig.example.org/mail/config-v1.1.xml`, add `--subdomain` to check that location. Run the check for each email domain you serve. It verifies the HTTPS response and the settings inside the document.

If discovery fails, run `python3 check-client-settings.py --thunderbird-mailhost example.org mail.example.org`. This requests settings for the same email domain directly from the mail host. If it passes, check DNS and HTTPS routing for the public discovery URLs. If it fails, check the mail host’s certificate and XML using the error printed by the command.

The Thunderbird check requests settings for two synthetic addresses in your domain. For each request, the IMAP and SMTP usernames must resolve to the requested full address. If the second request returns the first address, check whether your proxy caches the XML without the email address in its cache key. Neither address needs a mailbox.

The XML should advertise your public mail hostname for both incoming IMAP on 993 and outgoing SMTP on 465, each with SSL/TLS. To configure an account manually, enter those settings, choose normal password authentication, and use the full email address as the username for both servers. [Thunderbird manual account configuration](https://support.mozilla.org/en-US/kb/manual-account-configuration)

### Connect Outlook

Publish the Autodiscover endpoint on the email domain or on its `autodiscover` subdomain, with a valid HTTPS certificate for that host. For example, in the Caddy site for `example.org`, add the following before the website fallback. Outlook posts the mailbox address to this endpoint so Mailrs can return its login name for both IMAP and SMTP.

```caddyfile
@outlook path_regexp (?i)^/autodiscover/autodiscover[.]xml$
handle @outlook {
    rewrite * /autodiscover/autodiscover.xml
    reverse_proxy 127.0.0.1:3100
}
```

If the domain website runs on a different machine, it can forward both Thunderbird and Outlook discovery requests to the public HTTPS mail host. Add these handlers to the email domain’s existing Caddy site. Replace each occurrence of `mail.example.org` and keep the site’s existing fallback.

```caddyfile
@mail_discovery path /.well-known/autoconfig/mail/config-v1.1.xml
handle @mail_discovery {
    reverse_proxy https://mail.example.org {
        header_up Host mail.example.org
    }
}

@outlook_discovery path_regexp (?i)^/autodiscover/autodiscover[.]xml$
handle @outlook_discovery {
    rewrite * /autodiscover/autodiscover.xml
    reverse_proxy https://mail.example.org {
        header_up Host mail.example.org
    }
}
```

If you cannot change the main domain website, point `autoconfig.example.org` and `autodiscover.example.org` at your proxy instead. Both names need valid HTTPS certificates. For a proxy on the Docker host, these Caddy sites serve the paths requested by each client:

```caddyfile
autoconfig.example.org {
    handle /mail/config-v1.1.xml {
        reverse_proxy 127.0.0.1:3100
    }
    handle {
        respond 404
    }
}

autodiscover.example.org {
    @outlook path_regexp (?i)^/autodiscover/autodiscover[.]xml$
    handle @outlook {
        rewrite * /autodiscover/autodiscover.xml
        reverse_proxy 127.0.0.1:3100
    }
    handle {
        respond 404
    }
}
```

Test the Thunderbird subdomain with `python3 check-client-settings.py --subdomain example.org mail.example.org`.

From another machine, check the public route with a synthetic address. This sends a discovery request without a password. A successful check prints the URL that supplied the mailbox settings.

```sh
python3 check-client-settings.py --outlook-discovery example.org mail.example.org
```

If the domain check fails, run `python3 check-client-settings.py --outlook-mailhost example.org mail.example.org` to send the same POST directly to the mail host. If this succeeds, check the domain website’s routing. A response containing the literal `%EMAILADDRESS%` means that endpoint returned the generic profile. Check the installed Mailrs version and whether an upstream proxy preserved the POST method and XML body. The generic profile is expected for GET. If the checker reports an unexpected response document or account type, compare the mail-host response with the response from the domain website. Outlook needs the Autodiscover XML response for an email account.

Before switching DNS, check the replacement site using the hostnames clients will request and the IP addresses that will serve them. For example, if the domain website will be on `192.0.2.10` and webmail on `192.0.2.20`:

```sh
python3 check-client-settings.py --resolve example.org=192.0.2.10 --resolve mail.example.org=192.0.2.20 example.org mail.example.org
python3 check-client-settings.py --outlook-discovery --resolve example.org=192.0.2.10 --resolve mail.example.org=192.0.2.20 example.org mail.example.org
python3 check-client-settings.py --mail-apps --resolve mail.example.org=192.0.2.20 example.org mail.example.org
```

Each request uses the selected IP and verifies the certificate for the URL hostname, including after a redirect. Each HTTPS endpoint needs a certificate whose Subject Alternative Name covers the hostname at that step. A redirect from the domain website to the mail host requires valid TLS on both hosts. Supply a mapping for each discovery subdomain you intend to test. Unmapped hosts are reported as unavailable during this rehearsal. For a private test CA, add `--ca-file ca.pem`. After the DNS change, repeat the checks without `--resolve`.

### Connect Apple Mail

Issue a separate app password for each mail client and give it a recognizable device name. If a device is lost, revoke its app password in the mailbox security settings. Mailrs closes IMAP, POP3, ManageSieve and SMTP submission connections using that credential. Other registered devices on the same mailbox can keep working. If two clients share the same app password, revoking it signs out both clients.

For Apple Mail, an administrator can download a mailbox-specific configuration profile from the webmail host. Use the mailbox address as the only query parameter. The generated profile contains the incoming and outgoing settings. The user enters their app password on the device.

```sh
curl --fail --show-error --get 'https://mail.example.org/.well-known/apple-mobileconfig' \
  --data-urlencode 'emailaddress=reader@example.org' --output mailrs.mobileconfig
```

Check the email address and both server names in the profile before distributing it. If you repackage the profile for device management, retain the integer `PayloadVersion` of `1` on both the enclosing configuration and the mail account payload. The downloaded profile is unsigned. If your organization signs profiles, apply its usual signing process before distribution. Before distributing profiles to users with several mailboxes, run `python3 check-client-settings.py --mail-apps example.org mail.example.org`. It checks the IMAP and SMTP settings for two addresses, verifies that their profiles have different identifiers, and downloads the first again to confirm its identifier stays the same. If both addresses get the same identifier, add the second mailbox manually until the server is updated. When replacing a profile from an older release named simply `mailrs`, verify the new account synchronizes and remove the old profile through your usual device-management process. Check for local drafts or unsent messages before removing an account.

### Connect a JMAP mail client

From another machine, check that a client can reach the JMAP sign-in prompt through your public HTTPS proxy. Substitute your mailbox domain and mail hostname. The check uses no account credentials.

```sh
python3 check-client-settings.py --jmap example.org mail.example.org
```

If the check receives HTML or HTTP 200, verify that the proxy forwards `/.well-known/jmap` to Mailrs. If it receives HTTP 401 without a Basic challenge, check that the proxy passes the service’s `WWW-Authenticate` header through to clients.

Enter the HTTPS webmail hostname in the client. If it requests a session URL, use `https://mail.example.org/.well-known/jmap`. Sign in with the full mailbox address and a device-specific app password. Open the inbox to confirm the client can reach the API URL advertised by the server. If password sign-in returns HTTP 403, check that the TLS proxy sets `X-Forwarded-Proto: https` and that its peer address is in `MAILRS_TRUSTED_PROXIES`.

A JMAP client that has been offline can need a full sync. By default Mailrs keeps the last 16 mailbox snapshots for each account in shared Kevy, for up to 30 days. If the client asks for changes since an expired or evicted snapshot, Mailrs returns `cannotCalculateChanges`. The client should fetch the current mailbox state and resume incremental sync from there. Mail and flags remain in the mailbox. A rollback to an older web API can also require a full sync.

### Check email recovery

Ask a test mailbox owner to add a recovery email under **Settings → Account**, then sign out and choose **Forgot password?**. Verify that the message reaches the registered recovery inbox and that its link opens the public webmail address. Set a new password and sign in to the original mailbox.

By default the kit builds recovery links from `https://` and `MAILRS_HOSTNAME`. If the public web address differs from the mail hostname, set `MAILRS_PUBLIC_BASE_URL` in the installation’s `.env` (for example, `https://webmail.example.org:8443`). Use the HTTPS address users actually open, including any path prefix served by your proxy. Apply the setting with `docker compose up -d --wait`. It also sets the URLs advertised to JMAP clients and the security-settings link shown when a mail client needs an app password.

The packaged web client serves its pages and assets from the root of its hostname. A dedicated webmail hostname is the simplest setup. If your advertised address includes a prefix such as `https://webmail.example.org:8443/team`, configure that host to serve the web client at its root as well. In the Caddy site for that host, use the following handlers. The browser redirect preserves the recovery token or settings tab in the query string. API requests under the prefix keep their method and body.

```caddyfile
handle_path /team/* {
    @webpage path /reset-password /settings
    redir @webpage {uri} 307
    reverse_proxy 127.0.0.1:3100
}
handle {
    reverse_proxy 127.0.0.1:3100
}
```

### Connect calendars and address books

In your calendar app, add a CalDAV account. In your contacts app, add a CardDAV account. Enter the public webmail hostname, your full email address and the password your account uses for mail apps. If the client asks for a server URL, use `https://mail.example.org/dav/` with your own hostname.

The Caddy site shown above passes the client’s `PROPFIND` requests on `/.well-known/caldav`, `/.well-known/carddav` and `/dav/` to the web service. Check from outside the installation with your public mail hostname.

```sh
python3 check-dav.py mail.example.org
```

Both discovery requests should return 308 and point to the HTTPS `/dav/` URL. The final request should return 401 with a Basic authentication challenge so the client can prompt for the account. A proxy that strips the challenge can prevent sign-in even when the HTTP status looks correct.

If a public check fails, run the same requests directly against the web service from the installation directory on the Docker host:

```sh
web_address=$(docker compose port web 3100)
for dav_path in /.well-known/caldav /.well-known/carddav /dav/; do
    curl --silent --show-error --dump-header - --output /dev/null \
        --request PROPFIND --header 'Depth: 0' "http://${web_address}${dav_path}"
done
```

The two discovery responses should have status 308 and a `Location` pointing to `/dav/`. The third should have status 401 and a `WWW-Authenticate: Basic` challenge. If these responses are correct locally, check the public proxy's path handling, allowed methods and forwarded response headers. If the local responses also fail, check the installed web service version and its logs with `docker compose logs web`.

To verify the setup with two devices, save an event and a contact on one and open them on the other.

If the two discovery paths return 405 on an older server while `/dav/` already prompts for authentication, Caddy can supply the redirects. Add these directives inside the existing webmail site, keeping its reverse proxy for `/dav/` and other requests.

```caddyfile
@dav_discovery path /.well-known/caldav /.well-known/carddav
redir @dav_discovery /dav/ 308
```

To rehearse on a replacement proxy before changing DNS, use the hostname on the certificate and the replacement machine’s IP. Repeat `--address` for each address clients will use. For private certificates, add `--ca-file` with the trusted root certificate. After cutover, repeat the check through public DNS.

```sh
python3 check-dav.py mail.example.org --address 192.0.2.20
```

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

## Initialize spam training from existing mail

Readers teach the spam classifier by marking conversations as junk or correcting a junk verdict. An administrator bringing an existing, populated mail store online can seed an empty classifier from those recorded junk decisions and conversations held for fraud review. The server also samples recent Inbox conversations from the same accounts. Mail placed in Junk solely by automatic classification does not qualify as a spam example.

From the installation directory, run this once while the core is healthy:

```sh
docker compose exec -T core sh -ec '
  curl --fail-with-body -sS -X POST \
    -H "Authorization: Bearer $MAILRS_CORE_API_SECRET" \
    http://localhost:3301/v1/admin/maintenance:bayes-bootstrap'
```

The response reports the number of accounts examined and the counts of spam and non-spam conversations trained. A new installation with no eligible mail returns zero counts. HTTP 409 means the shared classifier already has training data. Readers can continue training it from their mailboxes. HTTP 503 means the core could not access the training store. If a request fails, check the core logs and store health before retrying.

## Review screening rules against stored mail

On Kevy and PostgreSQL installations, before applying a screening rule change you can replay the rules over existing mail. The report groups matches by conversations in Junk, conversations held for review, and the remaining conversations. Review matches in the remaining conversations for possible false positives. The replay leaves the messages and their folders untouched.

Run this from the installation directory to review the built-in rules against mail received in the last 30 days. Each request examines up to 100 conversations. By default it checks every message in those conversations, including attachments in earlier replies.

```sh
docker compose exec -T core sh -ec '
  curl --fail-with-body -sS -X POST \
    -H "Authorization: Bearer $MAILRS_CORE_API_SECRET" \
    "http://localhost:3301/v1/admin/maintenance:screening-replay?days=30&limit=100&skip=0"'
```

To review a candidate, save the complete Lua screening bundle as `candidate.lua` on the host and send it as the request body. The bundle applies only to this request. Record the returned `version` with the report so you can identify the rules you reviewed.

```sh
docker compose exec -T core sh -ec '
  curl --fail-with-body -sS --data-binary @- \
    -H "Authorization: Bearer $MAILRS_CORE_API_SECRET" \
    "http://localhost:3301/v1/admin/maintenance:screening-replay?days=30&limit=100&skip=0"' < candidate.lua
```

HTTP 400 with a Lua compilation error means the core rejected the bundle before scanning mail. Correct the indicated rule and submit it again.

If the response contains `stopped_early: true`, repeat with the returned `next_skip` as `skip`. Keep the same time window and rule bundle across requests. Check the report’s `errors` before relying on its totals. A match marked `after_the_fact` relies on evidence recorded after that message arrived.

If a request returns HTTP 503, inspect the core logs, the shared Kevy service and the mailbox volume. An unreadable indexed message makes the page incomplete. Once storage is available, retry with the same `skip` and count that page once.

## Review historical fraud holds

On either mailbox backend, preview how the current fraud rules would classify the newest message in each conversation. Run this from the installation directory.

```sh
docker compose exec -T core sh -ec '
  curl --fail-with-body -sS -X POST \
    -H "Authorization: Bearer $MAILRS_CORE_API_SECRET" \
    "http://localhost:3301/v1/admin/maintenance:fraud-rescan?action=hold&limit=100&skip=0"'
```

Check `from_stored.would_hold`, `from_stored.would_release` and the samples showing which rules fired. `kept_reported` counts conversations that a reader reported and that stay in Review. Inspect `verdict_failed` and `held_but_unreadable` before acting. If `done` is false, use `next_skip` as the next page’s `skip`.

To apply the current rules to a reviewed page, keep `action=hold`, `limit` and `skip` and add `dry_run=false`. The core reads each conversation again when applying a page. Mail arrivals, reader actions and rule changes between requests can change the result. Held conversations retain their read state.

During release validation, add `--check-fraud-rescan` to the disposable installation test. It appends a message with a reserved sender domain over IMAPS, checks the rule’s match count, and reads the original message back from Inbox after the preview. During upgrades this check runs on the target core.

## Troubleshoot attachment search

Mailrs queues supported attachments for indexing when a message arrives. If a message is in the mailbox but a word from its attachment is missing from search, open the attachment first to confirm the original is readable. Then inspect the worker in the installation directory:

```sh
docker compose logs --since 30m core | grep 'attachment text'
```

On Kevy and PostgreSQL installations, a storage failure while reading the original or writing the search index leaves the job queued. Check the mailbox volume and the selected backend when the worker reports `storage unavailable; queued for retry`. Once storage recovers, the worker retries automatically. If a backfill reports `paused_storage`, check that both `new/` and `cur/` are accessible in the affected mailbox folder on the mounted volume. Restore the original mount and resume the backfill. An empty replacement directory can make stored mail appear to be missing. To verify recovery, search for a distinctive word in the attachment that does not occur in the message subject or body.

On releases with the attachment backfill endpoint, inspect older mail on Kevy or PostgreSQL from the installation directory. This request reads a page and reports counts. It ends at a thread boundary, so a page can include more than the requested number of messages.

```sh
docker compose exec -T core sh -ec '
  curl --fail-with-body -sS -X POST \
    -H "Authorization: Bearer $MAILRS_CORE_API_SECRET" \
    "http://localhost:3301/v1/admin/maintenance:backfill-attachment-text?select=text&limit=100"'
```

Read `never_read`, `outdated_text` and `already_queued` alongside `files_read` and `no_file`. If `done` is false, pass both values from `next_after` as URL-encoded `after_user` and `after_thread` on the next request. Use `select=qr_only` to count messages whose text is current but whose QR codes need reading. To queue those messages, repeat the QR scan from its first page with `dry_run=false` on every request.

## Update attachment search

After upgrading a Kevy or PostgreSQL installation, an administrator can index older attachments for text search. New mail is queued during delivery. The background task walks existing mail in batches and saves its position. On PostgreSQL the SQL core commits each batch of up to eight message copies and its cursor in the same database transaction. After a core restart, a running task resumes automatically. A stopped task waits for the administrator to resume it. From the installation directory, start or resume it with the following command.

```sh
docker compose exec -T core sh -ec '
  curl --fail-with-body -sS -X POST \
    -H "Authorization: Bearer $MAILRS_CORE_API_SECRET" \
    "http://localhost:3301/v1/admin/maintenance:backfill-attachment-text?select=text&dry_run=false"'
```

To inspect progress, use the same endpoint with `?select=status`. It reads the saved checkpoint directly and returns JSON `null` before the first run. If the status request returns HTTP 500, check the core logs and the mailbox volume. The core preserves an unreadable checkpoint when you request a start or stop. To request a stop, use `select=text&stop=true`. A status of `paused_storage` means an operation on stored mail or the attachment queue failed. Inspect `docker compose logs core`, check the mailbox volume and directory permissions, then start the task again after repair. A status of `paused_memory` means the core exceeded its memory limit for this task or could not measure memory use. Resume when the core has sufficient headroom. The `after_user` and `after_thread` fields show where the worker last saved progress. PostgreSQL can save progress partway through a long thread. The core retains the exact message position for the next batch.

## Review a paused sender

When an account exceeds its outbound limits, open **Admin → Queues** as a super administrator. The paused senders panel shows the address, the reason for the pause, when it started and how many messages are held. While the pause is active, SMTP submission from this account returns `550 5.7.1`. Incoming mail still reaches its inbox. Check the activity with the mailbox owner before releasing it.

- **Release and send** returns the held messages to the delivery queue. Use the queue status or the receiving mailbox to confirm delivery.
- **Release and discard** deletes the held messages and restores the account's ability to send. Confirm this choice only when the held mail should be removed.

The queue lifetime runs from the time Mailrs first accepted the message. The default is five days, including time spent on hold. Review held mail before that deadline. When a held message expires, the sender queues a delivery failure notice for the original sender and records `outbound.pause_expired`.

Both actions appear in the administrator audit log under `outbound.resume`. The account's sending limits still apply to new messages. The shared Kevy service retains recent audit entries. When the log exceeds 55,000 entries, it keeps the newest 50,000. To recover earlier entries, use a shared-volume backup taken while those entries were still present.

## Recover an incomplete local delivery

If the core logs `spool delivery incomplete`, find the spool filename in the same entry. The unresolved list identifies outstanding recipients. For an SMTP submission, `sender_filed=false` means that the sender’s copy still needs attention. Check the preceding log entry for the account and storage error. Once the original mailbox volume is available, the core retries the Sent copy and skips recipients already served. Check that the configured mailbox volume is mounted at its original path and the core can read and write it. Restore the original volume before retrying a failed mailbox import. Mailrs creates account folders on first delivery and leaves outstanding deliveries in the spool while the storage root is missing. For a distribution list, a retry uses the recipients recorded when the list was first expanded.

On the Docker host, run `curl -fsS http://127.0.0.1:3100/api/health`. In versions that include it, `spool.unresolved` counts messages awaiting operator recovery. If the count is positive, inspect the unresolved directory on the mail host. A null count means the measurement is unavailable. Installations running the operations daemon also raise the `spool_unresolved` warning.

After a week, the core moves a still-undelivered message to `/data/.spool/unresolved/` in the mailbox volume. After repairing the underlying issue, move that message back to `/data/.spool/incoming/new/` under its original filename. Keep the matching record in `/data/.spool/attempts/` so recipients already served are skipped. Verify the missing recipient can open the message.

## Backup and recovery

Back up the deployment directory (including `.env`, certificates and DKIM keys), `../kevy.toml`, reverse proxy configuration and all Docker data volumes. The mailbox volume contains Maildir, pending spool files and embedded kevy. The shared volume contains queued deliveries and sessions. Keep the exact images for the release with your recovery materials. Encrypt the backup and keep a copy off the mail host. To retain the container images for offline recovery, run this from the installation directory and copy the resulting archive off-host as well.

The volume archive includes files in the named volumes. A separate mount below a data directory (for example, a bind mount at `/data/.spool`) stores its files elsewhere. The bundled backup and restore commands stop if they find one. For a customized layout, keep a separate backup of each mount and record its restore destination before moving data to the bundled layout.

```sh
python3 volume-backup.py save-images /mnt/backups/mailrs-recovery-images
```

Run `save-images` while the installation is running or stopped. Choose a new output directory each time. The tool saves the images used by the installed containers and records the identifiers of each archived platform image alongside the checksums. Copy the entire directory, including every image tar file, the identity file and the checksums. Refresh this archive when any installed image changes. When you supply this directory to the data backup with `--images`, the tool reads and checks each image archive before copying the data volumes. Include that read time in the maintenance window.

Record the source Compose project in your backup inventory while the core is running. The domain alone can match both production and rehearsal installations.

```sh
docker inspect --format '{{ index .Config.Labels "com.docker.compose.project" }}' "$(docker compose ps -q core)"
```

From the installation directory, choose a new backup directory on a filesystem with room for every volume in the installation. Use a private, encrypted destination. The tar files contain readable mail, account records and sessions. Schedule downtime, stop the services and leave them stopped until the backup finishes. The command writes one tar file per volume with ownership and modes intact and a manifest with checksums, image IDs, the source project, configured email domains and the UTC backup start time. Run the tool on the Docker host with access to the sender’s signing key. The manifest records its public-key fingerprint. For a custom sender configuration, backup and recovery use the same key selection order as the sender: `MAILRS_DKIM_PRIVATE_KEY`, `MAILRS_DKIM_PRIVATE_KEY_PEM_FILE`, then `MAILRS_DKIM_PRIVATE_KEY_PEM`. Keep a protected copy of the private key for recovery. Keep the installation kit with the backup for recovery.

Each archive contains the entire named Docker volume, including sibling directories when a service mounts a subdirectory. Use volumes dedicated to this installation. Recovery can use new volume names. Preserve the original mount subdirectory for each store so the restored services can find their data. Format 5 backups record these subdirectories and the recovery tool compares them before writing. For an older backup, compare the destination mounts with the original deployment configuration yourself.

```sh
backup="/mnt/backups/mailrs-$(date -u +%Y%m%dT%H%M%SZ)"
docker compose stop &&
  python3 volume-backup.py backup "$backup" --images /mnt/backups/mailrs-recovery-images
```

If the stop command stalls, check the project from another terminal with `docker compose ps --all` and review the Docker daemon log for the affected container. Wait for Docker to confirm the services have stopped before starting the volume backup. If the backup tool times out reading a container’s state, resolve the daemon issue and repeat the stop and backup steps.

A successful run prints `backup complete` and writes `manifest.json` last. If the backup fails, keep the partial directory out of your recovery set. For a routine backup, bring the source back online with the commands below even if the copy failed. Resolve the error and retry in a new backup directory. If the tool reported an unreadable signing key, recover that key from your protected installation files and verify its published DNS record.

```sh
docker compose up -d --wait &&
  curl --fail http://127.0.0.1:3100/api/readiness
```

During an upgrade window, leave the source stopped after a successful backup and continue with “Upgrade and roll back”.

After copying the backup, check the transferred archives against the manifest on the destination. This check needs Python 3 and read access to the backup. It can run before Docker is installed. Replace `SOURCE_PROJECT` in the recovery commands with the original Compose project from your backup inventory. If an older `manifest.json` has no `source` entry, confirm its project, domains and backup time from your inventory. For that backup, omit both `--expect-project` and `--expect-domain` throughout recovery. Keep `--images` to verify the archived images.

```sh
python3 volume-backup.py verify /mnt/backups/REPLACE_WITH_BACKUP_NAME --expect-domain example.org --expect-project SOURCE_PROJECT \
  --images /mnt/backups/mailrs-recovery-images
```

The `--images` check reads the transferred image archives and compares the service image IDs with the data backup. If the backup recorded platform image identities, it checks those as well. Omit this option for a data-only check. Replace `example.org` with the email domain you intend to recover. For an internationalized domain, you can use its Unicode spelling or the corresponding ASCII DNS name. Check the printed source project and backup time against your recovery target.

On an isolated recovery host, restore the saved configuration and keys to the same relative locations and load the saved container images. The recovery override selects the archived CPU architecture for each service. Choose a Docker host that can run those architectures. A recovery onto a different CPU architecture requires working emulation for the archived images. Block outbound SMTP and public inbound traffic on the recovery host while testing, so a recovered queue cannot deliver a second copy. From the restored installation directory, verify the image archive, load it, and add its override after the installation’s Compose files. Keep this shell environment for all recovery commands. The command writes the Compose override in the restored installation directory. The image archive can stay on read-only media.

```sh
images=/mnt/backups/mailrs-recovery-images
python3 volume-backup.py load-images "$images" --override-dir .
```

After the checksum check and load succeed, select the override for the recovered backend. For Kevy:

```sh
export COMPOSE_FILE="compose.yml:compose.images.json"
```

For PostgreSQL:

```sh
export COMPOSE_FILE="compose.yml:compose.pg.yml:compose.images.json"
```

Keep any site-specific Compose overrides ahead of `compose.images.json`. Use this final override only while recovering the archived release. When upgrading, select the new release’s images.

For an older image archive, load it with `docker image load -i mailrs-images.tar` and retain its original Compose configuration. Backups without archived platform identities require a destination Docker image store that preserves the recorded image IDs.

Run the preflight with access to the local Docker daemon and read access to the deployment files. It verifies the backup archives, compares the destination domains and locally loaded images with the manifest, confirms that the core, receiver, sender and web service share the mailbox volume and that each data store has a distinct, writable volume, checks the Kevy configuration file, checks that each mail service’s TLS certificate is valid for the configured mail hostname and current time, checks that the TLS chain loads with its matching unencrypted private key, and compares the installed DKIM public key with its SHA-256 fingerprint in the backup. Older backups and backups made while the sender key was unreadable have no fingerprint. It also compares configured service platforms against the image archive and runs a filesystem command in the core image to check CPU support on the recovery host. This temporary container has networking disabled and uses no installation volumes. You can run preflight while the source is serving mail and before creating the destination Compose project.

If an archived TLS certificate has expired, install a renewed certificate and its matching private key in the recovery configuration, then repeat the preflight. Check the recovery host clock if the certificate is not yet valid. For a hostname mismatch, check that a DNS subject alternative name on the certificate covers `MAILRS_HOSTNAME`.

If preflight reports a missing certificate or signing key that you can read on the host, check each symlink target inside the service’s bind mounts. Copy the files into the mounted directory or restore the mounts that made the targets available. If preflight reports a read-only store, check the volume mount on the service named in the error. Correct the destination Compose override and rerun preflight before restoring. Compare the DKIM public key with the domain’s published TXT record as described under “Prepare the host”.

```sh
python3 volume-backup.py preflight /mnt/backups/REPLACE_WITH_BACKUP_NAME --expect-domain example.org --expect-project SOURCE_PROJECT
```

If the signing key differs, recover the original `dkim/mail.key` from your protected installation files. For an intentional rotation, install the replacement key before creating the destination containers. Publish its TXT record and verify it with `check-dkim.py`. Add `--allow-dkim-rotation` to both `preflight` and `restore` for that recovery. Both commands check that the replacement key supports the sender’s RSA-SHA256 signing algorithm before restoring mail. Keep outbound delivery stopped until the replacement record is available to recipients.

After `preflight complete`, choose a fresh Compose project name and run:

```sh
export COMPOSE_PROJECT_NAME=mailrs-recovery
docker compose create --pull never &&
  python3 volume-backup.py restore /mnt/backups/REPLACE_WITH_BACKUP_NAME --expect-domain example.org --expect-project SOURCE_PROJECT &&
  docker compose up -d --pull never --wait
```

On v3 the restore starts the bundled Kevy service in isolation and uses the verified core image to invalidate management sessions and unfinished sign-in and enrollment challenges from the backup. Kevy stops before the command reports success. For each enrolled administrator, issue a fresh host recovery grant with `setup-admin.py --recover` and enroll a new passkey before signing in. Anyone partway through enrollment needs a fresh grant from the installation host. If invalidation fails, keep the application offline and repeat the restore into fresh volumes after correcting the reported error.

With public DNS still pointing to the source, test the recovered mail ports from a machine that can reach the isolated host. Replace the hostname with the public name on your certificate and the IP with the recovery host’s address. The checker connects to that IP and verifies the hostname clients will use, the certificate chain and the leaf certificate on ports 25, 465, 587 and 993. Copy the public certificate chain from the recovery installation to the probe machine as `fullchain.pem`. Repeat `--address` for each recovery address. If clients trust a private CA, copy its public root bundle to the probe machine and add `--ca-file root-ca.pem`. The private keys stay on the recovery host.

```sh
python3 check-mail-ports.py mail.example.org --address 192.0.2.20 --expect-cert fullchain.pem
```

New backups record the image ID for every service, including the receiver, sender, web client service and image fetcher. For older backups that recorded only storage service images, check the remaining images against your saved deployment configuration.

The restore verifies every archive checksum and checks each recorded image against its source ID or an equivalent identifier for the same archived platform image before writing any volume and requires newly created containers and volumes without files. During extraction, the tool prints each archive and destination volume. If a copy fails, it lists the stores that finished. Keep the recovery project stopped, fix the reported error and restore every archive into fresh volumes. With explicitly named or external volumes, select new volume names in the recovery configuration as well as a new project name.

Check the restored accounts, a saved message and its attachments, and an existing session before directing traffic to the recovered instance. To verify attachment indexing, search the recovered inbox for a distinctive word found only inside a previously indexed document, then open the matching attachment. While the recovery host is isolated, use the [direct SMTP delivery check](#test-incoming-mail-before-switching-mx) from a test peer that can reach the recovery address. Open the message in the recovered inbox and reply to the peer. Check the reply's sender, content and DKIM signature using the public key from before the backup. Keep queued production mail isolated during this exercise.

To verify delivery to multiple mailboxes, send one message with a unique Message-ID to two designated test accounts before the backup. Sign in to each account separately. In each Inbox, record its UIDVALIDITY, the UID found by searching for that Message-ID, and the SHA-256 digest of the full message returned by `UID FETCH` with `BODY.PEEK[]`. After restoring, repeat the lookup in both accounts. Each must find exactly one copy and match its own three recorded values. The installation rehearsal performs this comparison with `--check-admin`. For an upgrade rehearsal, it checks the same two mailboxes immediately after the upgrade and again after rolling back to the original images from backup. Add `--check-pop3` to verify that a POP3 client can still identify its previously downloaded message at both stages.

For a recovered Kevy installation, the private core can compare the indexed flags and file references with each account’s Maildir. Run the read-only comparison on the recovered copy before reopening traffic. The following prints totals and leaves mailbox addresses and message samples out of the terminal output.

```sh
docker compose exec -T core sh -ec 'curl -fsS -X POST -H "Authorization: Bearer $MAILRS_CORE_API_SECRET" http://localhost:3301/v1/admin/maintenance:read-state-shadow' |
  python3 -c 'import json,sys; r=json.load(sys.stdin); print({k:r[k] for k in ("still","messages_compared","missing_message_facts","index_row_has_no_blob_ref","blob_ref_names_no_file","unread_count_unavailable","unread_count_differs")})'
```

An HTTP 503 means the comparison could not read the storage. Check the mounted volumes and core logs, then repeat. A nonzero `missing_message_facts` or `blob_ref_names_no_file` calls for investigation in the recovered copy. `unread_count_unavailable` counts conversations whose unread total could not be verified. If `still` is false, the index changed during the scan. A null value means the core could not measure changes. Use the two-mailbox UID and message digest check above to confirm delivery to the intended recipients.

### Verify recovered web access before switching traffic

On the recovery host, check that the restored mailbox core and shared Kevy store both answer:

```sh
curl -fsS http://127.0.0.1:3100/api/health |
  python3 -c 'import json, sys; h = json.load(sys.stdin); sys.exit(0 if h.get("ok") is True else "Recovered storage is unavailable")'
```

From a test workstation, follow the [HTTPS readiness check for a replacement proxy](#start-the-server) using the recovery IP. For the browser checks, point the webmail hostname at that same IP on the test workstation only. Confirm the browser connects to the recovery address and accepts the certificate before entering credentials.

1. Open a fresh browser profile and sign in as a test mailbox user. Open a message saved before the backup and verify its contents.
2. Open a second, separate browser profile. Sign in as the installation’s super administrator, complete any authenticator challenge, open `/protocol`, and wait for the SMTP live monitor to show **connected**.
3. If sign-in fails, note the time and check `docker compose logs --since 5m web core kevy` on the recovery host. If the browser reaches the proxy but the web service does not receive the request, check the recovery proxy logs for the same time. Keep public traffic on the source until both sign-ins work.
4. Remove the workstation’s hostname override when the checks finish.

### Move public traffic to the recovered host

Keep the recovered project selected after you leave the recovery shell. In that shell, record the running core container and the two Compose settings:

```sh
recovered_core=$(docker compose ps --quiet core)
recovered_services=$(docker compose config --hash '*')
printf 'COMPOSE_PROJECT_NAME=%s\nCOMPOSE_FILE=%s\n' "$COMPOSE_PROJECT_NAME" "$COMPOSE_FILE"
```

Edit the recovered installation’s private `.env` and set those two entries to the printed values, replacing any previous values for the same keys. Keep the archived-image override last and retain any site-specific files. Use this directory and the same settings for the service manager and scheduled backups. Before cutover, check that a shell without the temporary overrides finds the same running core:

```sh
(
  unset COMPOSE_PROJECT_NAME COMPOSE_FILE
  current_services=$(docker compose config --hash '*') &&
    current_core=$(docker compose ps --quiet core) &&
    test -n "$recovered_services" &&
    test "$(printf '%s\n' "$current_services" | sort)" = "$(printf '%s\n' "$recovered_services" | sort)" &&
    test -n "$recovered_core" && test "$current_core" = "$recovered_core" &&
    docker compose ps
)
```

If the check fails, verify the directory, project name and file list before starting or recreating any service. When upgrading the recovered host, keep its project name and volume mappings and remove the archived-image override from the configured file list as you switch to the target release.

For a planned move, keep the original installation stopped from the final cold backup through cutover. If it resumed service after a rehearsal backup, take a new cold backup and restore that copy into a fresh project. Record the UTC cutoff so you can account for the last mail and account changes on the original host.

Access rights, passwords, sessions and device credentials return to their state at the backup cutoff. Before enabling public access, compare the restored account directory with your incident and change records. Reapply any administrator removals, password resets and credential revocations made since that cutoff. Sign in with an authorized administrator to check the directory and audit log, then confirm that an ordinary mailbox has no administrative access.

For disaster recovery, isolate the original host before it can come back online. Compare the backup cutoff with any surviving delivery records. A reply queued at backup time may already have reached its recipient before the outage. Review those deliveries before enabling outbound SMTP on the recovered host.

If the outbound IP changes, confirm with the new provider that the host can send on TCP 25. Use the actual public egress address, including any NAT gateway. Ask the provider to set its PTR to your mail hostname. Check that your existing SPF policy will authorize that address at cutover. If the policy lists individual IPs, add the new address to the same record in advance. Check IPv6 as well if the sender uses it.

Once the checks above pass, switch the public mail hostname’s A and AAAA records or the corresponding load balancer to the recovered host. Update the HTTPS proxy upstream if it is separate. If the MX already points to the same mail hostname, it can stay in place. Keep the original stack stopped while clients and senders refresh their DNS caches. Check the mail ports through public DNS, sign in through the public web address, and exchange a message with an external mailbox in both directions. On the external mailbox, inspect the received headers for the new sending IP and the SPF, DKIM and DMARC results. Look up the PTR of that IP and verify that its hostname resolves back to the IP.

If you have to switch back after the recovered host has accepted writes, isolate it and retain its volumes. Record new deliveries, queued replies and account changes on that host and reconcile them before reopening the original installation.

### Rehearse recovery with test mail

For releases with DAV discovery support, add `--check-dav` to the exercise below to discover both collections, save an event and a contact, and verify their contents after cold recovery.

The release exercise uses isolated Compose installations and an independent SMTP peer. It restores the saved installation files into a separate directory. A second recovery project exercises intentional DKIM rotation, checks that a mismatched key is rejected by default, and verifies a signed message against the replacement DNS record. It delivers a synthetic message, reads it over IMAP, submits a signed reply to the peer, and verifies the stored bytes and session after recovery. The exercise also stops the sender, submits a reply, and takes a backup while the reply is pending. After recovery, the peer checks that reply and exchanges a fresh message with the recovered mailbox. To reproduce it, activate the [rehearsal environment](#rehearse-an-installation) and run from the root of the installation kit:

```sh
python3 scripts/test-self-host.py --kit-backend kevy --pull
```

The final `Cold recovery rehearsal` line records how long the sender and remaining source services took to stop, each volume archive’s size in bytes, and the time to copy the stopped volumes. Include both shutdown intervals when estimating your maintenance window. The exercise submits one pending reply between them. Recovery timing begins with local archives, images, configuration and fresh containers already in place. It reports elapsed seconds to extract the volumes, then to verify sign-in, search and the stored mail over IMAP, and finally to verify a new inbound message and signed reply. Optional checks run before that last exchange. When setting your recovery time objective, time host provisioning, backup transfer, image loading and traffic cutover separately. For the recovery point, record when writes stopped for the most recent verified off-host backup. The interval from that cutoff to the outage is the window of mail and account changes to reconcile. Include time spent transferring and verifying backups when deciding how frequently a usable recovery point will be available.

For releases with IMAP folder creation, add `--check-imap-folder` to the rehearsal. It creates a folder named **Project receipts** in a separate test account and files four messages there. After restoring to a new Compose project, it checks the folder listing, identifiers, message flags, dates and attachment bytes. Use `--recovery-messages` to change the sample size. For builds with subfolder support, use `--check-imap-hierarchy` to exercise **Project mail.Receipts** and **Project mail/Receipts** separately. The rehearsal checks both restored folders over IMAP, then verifies the attachments in the account’s MBOX download. On builds with folder rename support, use `--check-imap-rename` to rename the parent before backup and file a new message under the original folder name. After restoration, the rehearsal verifies all three folders and their exported attachments. For builds with folder deletion, use `--check-imap-delete` to delete a parent containing a unique message and a copy. A second client keeps the parent selected while the first deletes it and creates a folder with the same name. The rehearsal checks that the new folder has a different UIDVALIDITY and that the old session cannot flag its first message. It then removes the replacement. After restore it checks that the parent is unselectable and verifies the surviving messages and attachments in the web export.

To rehearse recovery with a larger mailbox, add `--recovery-messages 4096`. The tool creates a separate account and appends 4,096 distinct messages with 192 KiB attachments, about 1 GiB of encoded mail. It uses the inbox by default. If you also enable a folder exercise, the report’s `sample_folder` identifies the folder holding those messages. Allow space for source volumes, archives, restored volumes and Docker images.

After restoring the backup, the tool receives new mail and verifies the signed reply. It then checks UIDVALIDITY for each sample folder and verifies each message’s UID, read and starred flags, IMAP arrival date (INTERNALDATE) and SHA-256 digest, including the attachment bytes. In an upgrade rehearsal it also checks the same sample on the upgraded server before rollback. When the rehearsal verifies the release commit, it compares webmail’s mailbox total and per-folder message and unread counts with the IMAP inventory.

Read the final JSON report using these milestones. Each duration starts when the tool begins restoring the volumes.

| Report field | Milestone |
|---|---|
| `volume_restore_seconds` | Backup data has been restored to disk. |
| `restore_to_verified_exchange_seconds` | The restored installation has received a new message and its signed reply has reached the independent recipient. |
| `restore_to_verified_sample_seconds` | The rehearsal has verified every sample folder. This field appears when the rehearsal includes sample messages. |

Use `sample_messages` and `sample_message_bytes` for the main folder and `verified_folders` for each folder’s message count, unread count and encoded size. For a recovery estimate, match your production mailbox sizes, storage and backup transfer procedure. Measure backup transfer separately from the restore milestones.

## Upgrade and roll back

After upgrading, open drafts that contain pasted images and check the previews. If an older upload has expired or has no recorded mailbox owner, remove its placeholder and paste the image again before sending. Images already sent as MIME attachments travel with the message.

1. Rehearse the exact version change on a recovered copy. Read the release notes for required configuration and data migrations. Save the current deployment files, keys and images. Obtain the target images before the maintenance window, including the corresponding SQL core image for a PostgreSQL installation. Verify and unpack the target kit in a separate directory. For a kit with `check-release.py` and a bundled image list, run the following from your existing installation directory. Set `target` to the absolute path of the new kit’s `deploy/self-host` directory. The command compares the selected Compose configuration with the existing core container, checks that the mailbox, shared state and bundled database still point at the installed Docker volumes and their original subdirectories, then prints the target image settings for that backend. It works while the container is running or stopped. If the backends differ, check the project name and restore the original Compose file selection before upgrading.

   ```sh
   python3 "$target/check-release.py" --check-installed-backend --check-installed-volumes --show-settings
   ```

   If the checker reports a different volume, compare the service and mount path in its message with the existing container. Restore the original volume mapping before recreating services. For older kits without `--check-installed-volumes`, compare the named data mounts with `docker inspect` before omitting that option.

   If the target checker predates `--check-installed-backend`, inspect the existing container with `docker inspect --format '{{.Path}}' "$(docker compose ps --all --quiet core)"`. Confirm it matches the target core entrypoint before omitting that option in the commands below.

   Pull the target application image by its full reference in `$target/release-images.txt`. For PostgreSQL, also pull the SQL core reference from that file. Pull any changed dependencies listed in the target Compose files before stopping the existing services.
For a v2 to v3 upgrade, stop all v2 processes that authenticate protocol clients or edit account password policy before starting v3. V3 reads existing per-account overrides and stores changes alongside their audit records. To roll back, restore the v2 volumes and images together so each authentication service reads the policy from that backup.

2. At the start of the window, restrict public mail and client traffic. Let pending outbound deliveries finish. Stop the stack and take a fresh cold backup of all volumes as described above. A bundled PostgreSQL backup must include the database archive. Leave the stack stopped after `backup complete`. Before changing images, run the offline verification command in “Backup and recovery” on the copy you will use for rollback. Match its source project, email domain and backup time to this maintenance window.
3. Update the matching image lines in the existing `.env` with the complete target values, including the new digests. For older kits, obtain the application tag and PostgreSQL core reference, if used, from that release. Keep the database password and PostgreSQL major version in place. Apply the release configuration changes, keeping the existing Compose project name and volume mappings.

   When upgrading PostgreSQL from a core image that ran as root to one that runs as Mailrs (UID and GID 10001), transfer root-owned files on the mailbox volume to the service account. After the cold backup, with all services still stopped and the target images selected, run:

   ```sh
   docker compose run --rm --no-deps -T --user 0:0 --entrypoint find core \
     /data -xdev -uid 0 -exec chown -h 10001:10001 '{}' +
   ```

   This updates the shared mailbox volume, including the spool and Maildir. The PostgreSQL database uses its own volume and service account.

   For a target kit with the checker, verify the resolved Compose configuration, start the upgraded services and check that the five Mailrs services run the release images. The running check also verifies that each bundled storage service (shared Kevy and, when configured, PostgreSQL) is healthy and runs its configured image.

   ```sh
   python3 "$target/check-release.py" --check-installed-backend --check-installed-volumes &&
     docker compose up -d --pull never --wait &&
     python3 "$target/check-release.py" --running &&
     curl --fail http://127.0.0.1:3100/api/readiness
   ```

   For older kits, validate with `docker compose config --quiet`, start with `docker compose up -d --pull never --wait`, and compare `docker compose images` with the saved release references.

4. Using a test mailbox, open an existing session, sign in again, read an older email and download its attachment. Send and receive fresh test messages through a controlled peer. If users sync calendars or contacts, open an event and a contact saved before the upgrade. Edit a disposable record in each collection, sync a second client, and check that it shows both edits. Reopen public traffic when those checks pass.
5. To roll back, stop the upgraded stack and retain its volumes. PostgreSQL installations must restore the pre-upgrade database with the original SQL core image. Follow the recovery procedure with the saved configuration, original images and pre-upgrade backup in a fresh project. Keep public traffic restricted until the recovered instance passes the same checks. Recovery returns the mailbox, queue and credentials to the backup time. Keep the restored instance isolated while reconciling changes. Use the upgraded installation’s audit export to identify sessions revoked after the snapshot (`auth.session.end` records the owner and session ID). Reapply those revocations on the restored instance before opening its client ports. Also reconcile changes to application passwords, API keys, delegated permissions and forwarding rules. Compare queued and delivered messages against the retained upgraded volumes. Start the restored Web service and its dependencies with `docker compose up -d --wait web` while keeping the sender stopped and public client access restricted. For a single-recipient Web send with confirmed delivery after the snapshot, the owner can cancel its restored pending job before the sender starts. Match the send ID and recipient to the delivery receipt. Record the cancellation alongside that receipt. A partially delivered multi-recipient send needs a recipient-by-recipient decision. Keep unresolved jobs isolated.

Set `old_version` to the installed Mailrs tag and `new_version` to the planned release. To exercise the upgrade and rollback on disposable volumes, run from the installation kit or source root:

```sh
python3 scripts/test-self-host.py "$old_version" --upgrade-to "$new_version" --pull
```

If the two releases use different Compose files, run the exercise from the target kit and add `--source-layout /path/to/old-kit/deploy/self-host`. Use the unmodified files from the original kit or its matching source checkout. The exercise starts the old images with their original volume mounts, applies the target configuration for the upgrade, and uses the original configuration for rollback. It generates its own passwords, keys and test mailboxes.

When both releases support CalDAV and CardDAV discovery, add `--check-dav-upgrade` to the upgrade command for either storage backend. The exercise creates an event and contact before the backup, checks their original URLs and contents on the upgraded installation, and edits both. It also checks that a client with an old ETag cannot overwrite those edits. After rollback, it reads both original records again. For an upgrade that introduces DAV discovery, use `--check-dav` to exercise the target version.

## Optional PostgreSQL 18 mailbox storage

Choose the mailbox backend when creating the installation. Changing the Compose file on an existing instance does not transfer its mailbox metadata. For a new installation you can use PostgreSQL 18 for mailbox metadata. Maildir still holds message bodies and attachments, and the shared Kevy service still holds cross-service state. The default installation above uses Kevy for mailbox metadata.

Both mailbox backends use shared Kevy to verify device passwords and account sign-in policies. If that service is unavailable, new mail-client password sign-ins return a temporary error. Restore the shared Kevy service and retry with the same credentials.

For releases that publish the PostgreSQL core, select its matching version before creating any mailboxes. From the unpacked kit's `deploy/self-host` directory:

```sh
python3 configure.py --domain example.org --hostname mail.example.org --postgres
docker compose config --quiet
```

For a kit with bundled image digests, run `python3 check-release.py --expect-backend postgres --check-configured-volumes` before starting the services. If Compose selects Kevy, check whether your shell exports a `COMPOSE_FILE` that overrides the installation’s `.env`. The equivalent check for a default installation uses `--expect-backend kevy`.

The release asset `mailrs-images-VERSION.txt` lists the immutable multi-architecture references for both images. Release kits with a bundled image list pin both automatically when you select `--postgres`. For a custom SQL core, pass `--pg-core-image` with the full `mailrs-pg-core` reference from that file in place of `--postgres`.

For older releases without a matching published core, use the matching source checkout and run `scripts/build-pg-core.sh --tag "$version"` on ARM64. Pass the tag it prints to `--pg-core-image`.

Setup records the Compose override and a generated database password in the private `.env`. Continue with DKIM publication, certificate permissions and startup as described above. Compose starts the database on its private network. On the first start, the SQL core creates the mailbox schema. Use `create-mailbox.py` to create a mailbox, sign in and check delivery. Switching an existing mailbox installation between storage engines requires a data migration. For v3, follow “Set up the first administrator” to enroll the named management account. Its username and passkey work independently of the mailboxes hosted on PostgreSQL. For a 2.x installation, use “Existing 2.x mailbox administrator” above.

PostgreSQL schema 73 preserves the IDs of existing labels and records the highest allocated label ID for each mailbox. After the upgrade, deleting a label and creating another gives the new label a fresh ID, including when the mailbox has no labels left. When testing the upgrade on a recovered copy, open a previously labeled conversation and check that the same label is still attached.

PostgreSQL schema 74 preserves the IMAP UIDVALIDITY of existing folders. When a folder is deleted and another is created under the same name, the new folder receives a higher value so mail clients can discard the old folder’s cached messages. To check an upgrade, reconnect an IMAP client to an existing folder and open a message cached before the upgrade.

For a cold backup, stop the whole Compose project and run the same volume backup command. With the bundled PostgreSQL service the backup includes **three** archives: `mailbox.tar`, `shared.tar` and `postgres.tar`. Save all three, the manifest, configuration, keys and exact images together. Restore into a fresh PostgreSQL installation with the same images. The restore checks the backend, all three checksums and the image IDs before extracting any archive.

For a separate logical copy of the database, run the following with PostgreSQL running. Keep message files and shared state in the cold backup.

```sh
(umask 077 && set -C && docker compose exec -T postgres pg_dump -U mailrs -Fc mailrs > mailrs.pgcustom)
```

To check the logical copy, use an isolated recovery installation with the same PostgreSQL version, extensions and database role. From its installation directory, choose a new database name. The commands below create it from an empty template and restore in one transaction. If the name is already in use, creation fails and the restore does not run.

```sh
check_db="mailrs_check_$(date -u +%Y%m%dT%H%M%SZ)"
docker compose exec -T postgres createdb -U mailrs --template=template0 "$check_db" &&
  docker compose exec -T postgres pg_restore --single-transaction -U mailrs -d "$check_db" < mailrs.pgcustom &&
  docker compose exec -T postgres psql -X -v ON_ERROR_STOP=1 -U mailrs -d "$check_db" \
    -c 'SELECT count(*) AS mailboxes FROM mailboxes' \
    -c 'SELECT count(*) AS messages FROM messages'
```

Compare the counts with your records for the dump. The application continues to use its configured database. To recover a working mail service, restore the matching Maildir and shared Kevy state as described under “Backup and recovery”. The volume tool covers the PostgreSQL service in the kit. If your database is hosted separately, coordinate its own backup and restore with the same mail and queue cutoff.

From the kit root, exercise the bundled PostgreSQL installation using a disposable database and volumes. This also checks a logical restore into a second database and verifies the recovered mailbox contents.

```sh
python3 scripts/test-self-host.py --kit-backend postgres --pull
```

To rehearse a Mailrs upgrade on PostgreSQL 18, supply the application versions and SQL core images from both releases. The exercise checks the original mailbox on the upgraded services, exchanges new mail, then restores the original images and three-volume backup into a fresh project. It checks the original schema version and reconciles a delivery accepted after the backup. The rehearsal inventories the exact message, flags and internal date on the upgraded installation. In the isolated rollback project it confirms the message is missing, stops the services and restores the trusted message file to Maildir with its original timestamp. After restart it verifies the bytes, restores the flags and checks for duplicates. Ordinary IMAP APPEND removes authentication results claiming the local server as their source. Preserve those headers only from a trusted retained installation.

```sh
python3 scripts/test-self-host.py "$old_version" --pg-core-image "$old_pg_image" \
  --upgrade-to "$new_version" --upgrade-pg-core-image "$new_pg_image" --pull
```

For older SQL cores, include `--source-layout` as described in [Upgrade and roll back](#upgrade-and-roll-back). Applying newer volume mounts when creating the old installation can leave the sender and receiver unable to write their health files under `/data/ops`.

For a SQL core update on its own, use the same application version in both positions and supply the two distinct SQL core images.

## Rehearse an installation

Run the installation and recovery exercise on a Docker host using the extracted kit. From its root directory (the directory containing `scripts/` and `deploy/`), create a Python environment. Use this environment for the recovery and upgrade exercises in this guide.

```sh
python3 -m venv .mailrs-check
. .mailrs-check/bin/activate
python -m pip install -r scripts/self-host-requirements.txt
python scripts/test-self-host.py --kit-backend kevy --pull --check-admin
```

Use `--kit-backend postgres` for PostgreSQL 18. Both modes read the exact image references shipped inside the kit. Before pulling images or starting containers, the exercise checks the selected mailbox backend, service entrypoints and image references against the release kit. When the kit includes `deploy/self-host/COMMIT`, the fresh-install exercise also compares the running web service and mailbox core with that source commit. The exercise delivers a test message before stopping the mailbox core. After recovery it uses the existing web session to search the inbox and IMAP to compare the saved messages. The PostgreSQL exercise also stops and restarts the database. For upgrade exercises, supply the target commit with `--expect-release-commit`. From a source checkout or an older kit without an image list, pass the image version in place of `--kit-backend kevy`.

With `--check-admin`, the exercise compares the first administrator’s grant record before backup and after recovery. A v3 installation or upgrade requires Caddy, Node.js and Playwright Chromium for this check. The rehearsal reads the grant using an independent test administrator’s passkey. On images that require re-enrollment after restore, it verifies that the restored instance rejects the old session and passkey, enrolls a fresh credential through host recovery, and reads the retained grant again. On a 2.x source or rollback it reads the same record using the existing mailbox administrator. It reads the test mailbox’s recovery address before registration, after saving it and after restoring the backup. To check this manually on the isolated host, sign in to the test mailbox and compare **Settings → Account → Recovery Email** with the address recorded before backup. The rehearsal also checks that an ordinary mailbox still receives HTTP 403 from the account directory and that a session revoked by password recovery still receives HTTP 401 after the restore.

Add `--check-forwarding` to confirm forwarding with a disposable destination mailbox. The exercise verifies its DKIM signature and first-hop ARC chain, checks that the original mailbox retains the message, then disables forwarding.

For installations that serve POP3 over TLS, add `--check-pop3` to the exercise. It retrieves a delivered message over port 995 before and after recovery, compares its contents with the IMAP copy and checks that the POP3 unique ID stays the same. Clients use this ID to recognize mail they already downloaded.

Add `--check-invite-reply` to verify meeting replies. An independent SMTP recipient checks the reply signature, event ID, revision and attendee response. A forwarded copy addressed to another attendee must reject the reader’s response and show no answer when reopened in a new session. A recovery rehearsal checks both invitations on the restored release. An upgrade rehearsal checks both on the target release, then verifies a listed attendee’s reply after rollback.

For releases that save IMAP subscriptions, add `--check-imap-subscriptions` to the recovery exercise. It hides Trash before backup, opens the restored folder, and checks that it can be shown again. Combine it with `--check-imap-hierarchy` to repeat the check on a personal subfolder containing messages and attachments in a second account. For an upgrade and rollback exercise, both versions must support saved subscriptions.

Add `--check-drafts` to save a web-format draft with a divider and binary attachment, then update its recipient and subject using the native apps’ request format. The exercise reopens the draft and checks the editor boundaries and the downloaded file byte for byte. Fresh-install rehearsals repeat the checks after cold recovery. With `--check-web-mail` or `--check-browser`, Chromium also reopens the recovered draft, checks the recipient and subject displayed in the composer, and downloads its attachment. The release workflow runs this check from the downloadable kit on amd64 and arm64 with both mailbox backends. Upgrade rehearsals create the draft before backup, verify its original fields and attachment on the new release, then edit the same draft. After rollback, the exercise verifies the pre-upgrade recipient, subject, layout and attachment under the original draft ID.

For releases with the DMARC failure report, add `--check-reports` to verify that a stored message quoting a delivery report is counted as ordinary mail. Add `--check-imap-ranges` to verify that IMAP clients can select the newest UID and fetch overlapping ranges without duplicate messages. The same check searches repeated and folded headers, a List-Id after a long block of headers, and an encoded subject. During an upgrade exercise both checks run against the target core. To check the release identity, add `--expect-release-commit COMMIT` with the full commit from the release tag. The exercise checks that both the web service and the mailbox core report the chosen release version and full source commit. A version match alone can occur when two candidate images were built from different revisions. The exercise enrolls an authenticator and temporarily stops shared Kevy in the disposable installation. It checks that sign-in fails during the outage, that the first password sign-in after restart requests the second factor, and that an authenticator code works. It also verifies that a recovery code works exactly once. While two-step sign-in is enabled, it creates a device password, verifies IMAP, SMTP, DAV and JMAP access, revokes it and checks that all four services reject new logins with that password. The JMAP check reads the session at `/.well-known/jmap`, verifies the public API URL and opens the account’s mailbox list. It creates a draft and submits it from the account’s sending identity in one request. The isolated SMTP peer checks the sender, recipient, message body and DKIM signature.

The test recipient verifies the original outgoing message using the installation's DKIM public key and a local TXT lookup. Public DNS is checked separately by sending to another provider. The recovery exercise checks administrator access, ordinary account restrictions and the audit record again after a cold restore. It also creates a mailbox through the admin API and checks that its password works before and after recovery.

To verify webmail from the unpacked kit, install Caddy and Node.js on the test host. From the kit root, install the bundled manifest’s Playwright version and its matching Chromium browser, then run the recovery exercise:

```sh
npm install --prefix web --no-package-lock
web/node_modules/.bin/playwright install chromium
python scripts/test-self-host.py --kit-backend kevy --pull --check-web-mail --check-drafts
```

On Linux, use `playwright install --with-deps chromium` with the same executable if browser system libraries are missing. After the cold restore, Chromium signs in through HTTPS and opens a message delivered before backup. It opens Reply on that message, sends the reply with the keyboard shortcut, then composes a separate message. The isolated SMTP recipient checks both messages’ addresses, bodies and DKIM signatures. It also checks that the reply refers to the original Message-ID. On a fresh installation with administrator and web mail checks enabled, two mailboxes also receive a message with the same Message-ID and reply independently. Each must see the original and its own reply in webmail, while the SMTP peer verifies both signatures. Use `--check-browser` with the default public webmail URL to exercise the administrator queue, password recovery link and mobile SMTP monitor. The monitor check opens a real connection, compares the commands and replies with the live event stream, and verifies the session disappears after QUIT.

On a shared Linux Docker test host, unrelated container starts and stops can interrupt Chromium with `ERR_NETWORK_CHANGED`. For management checks, set `MAILRS_TEST_WEB_NETNS=1` to run the temporary HTTPS proxy and browser inside the test web container’s network namespace. This option requires Python 3.12 or later, a local Docker daemon and permission to enter its network namespace. The browser still verifies the installation certificate and uses the configured management origin.

From a source checkout on a Mac with Caddy, Xcode and the iOS simulator, add `--check-ios` to the installation exercise to add the installation in the iPhone app, sign in over HTTPS, reopen the saved session, read the incoming message and send to the isolated SMTP peer.

For Android, use `--check-android` from a source checkout with Caddy and the Android SDK. On a new test Mac, open Android Studio’s Device Manager and create a dedicated phone named `sim-mailrs-android` with an Android 16 Google APIs ARM64 system image. Check that `"$ANDROID_HOME/emulator/emulator" -list-avds` prints that exact ID. Leave console port 5570 available for the test script, which starts the device headless and stops it afterwards. The Android test adds the installation through the app’s server picker and signs in over HTTPS. The debug app trusts the disposable installation CA for this exercise.

On a Mac with Docker, Caddy, Xcode and XcodeGen, use `--check-macos` from the source checkout to exercise both Mac targets. The networking test in `macapp` uses HTTPS and trusts the disposable CA for its localhost connection. The TestFlight target `MailrsMac` opens a window and uses the installation’s loopback HTTP port to sign in, reopen its saved session, read the incoming message and send from the composer. The SMTP peer verifies the sender, recipient, body and DKIM signature of each submission.

### IPv6 mail delivery

Set `MAILRS_NETWORK_IPV6=true` to enable IPv6 on the default Compose network on an IPv6-capable Docker host. Plan network recreation during a maintenance window. The SMTP receiver listens on both address families on a standard dual-stack Linux host. Set `MAILRS_SMTP_BIND_IP=0.0.0.0` for an IPv4-only receiver. IMAP and IMAPS accept individual socket addresses through `MAILRS_IMAP_BIND` and `MAILRS_IMAPS_BIND`, such as `[::]:993` for IMAPS. Keep the administrative web interface behind the installation's HTTPS proxy.

Outbound IPv6 delivery is disabled in the bundled Compose configuration. Once the sending IPv6 address has a PTR record whose hostname resolves back to that address, the sending domain authorizes the address in SPF, and DKIM signing is configured, set `MAILRS_SMTP_OUTBOUND_IPV6=on` in the installation's `.env` and recreate the sender. Verify SPF, DKIM and the actual IPv6 source in headers received by an independent test mailbox before opening delivery to users. The sender tries IPv6 first for a new recipient domain, starts an IPv4 connection after 250 ms if needed, and remembers the successful address family for ten minutes. Set the option to `off` and recreate the sender to restrict MX delivery to IPv4 while continuing to accept IPv6 connections.

### Mailbox administrator recovery for the hosted 2.x stack

For a V3 installation administrator, follow the [installation owner recovery kit procedure](#installation-owner-recovery-kit). The commands below recover the designated mailbox administrator in a hosted installation using the 2.x recovery scheme.

The host operator designates one active super administrator by primary address. Its account creation time also forms part of the binding. A routine mail administrator cannot issue a kit through the web. In Settings → Security the designated account sees its active SecretStore kit name and remaining code count. SecretStore holds an age-encrypted envelope. The recipient private key stays with its owner. Mailrs holds only the one-use verifiers.

From a trusted operations device with an authenticated DevOps CLI and a pinned SSH host key, run the following commands. Replace HOST, ADDRESS, PUBLIC_KEY and KIT with the installation values. IDENTITY is a local age identity file. Use the hosted installation layout with the loopback core and the mailrs-kevy container.

    python3 scripts/root-recovery/manage.py --host HOST --address ADDRESS prepare --recipient PUBLIC_KEY
    python3 scripts/root-recovery/manage.py --host HOST --address ADDRESS activate --kit KIT --identity IDENTITY
    python3 scripts/root-recovery/manage.py --host HOST --address ADDRESS status

Activation verifies that the saved envelope can be decrypted on the owner's device. Preparing a replacement leaves the active kit usable. Activation atomically retires its remaining codes. Repeating activation of the same kit preserves used codes. Save the kit name separately so it is available after signing out.

To recover on a private terminal, use the code command below. Enter the account password and then the displayed code at the verification prompt. Source restrictions still apply. Each code works once. Rotate a depleted kit using prepare and activate. If the root loses its primary password, the host operator must use the separate password recovery procedure.

    python3 scripts/root-recovery/manage.py --host HOST --address ADDRESS code --kit KIT --identity IDENTITY --number 1

### Registering a service

Sign in to the server console as an installation administrator. Open **Service identities**
and register a name to obtain a stable service ID. Keep this ID when recording
which integration your organization operates. Registration and retirement appear
in the management audit log with the acting administrator. Retiring a registration
keeps its history and closes that ID permanently.

Registration alone grants no mailbox permissions and issues no token.

### Granting a service access to one mailbox

Give the service ID to the mailbox owner. In **Settings → API keys → Mailbox
service access**, the owner enters that ID, chooses the allowed operations and
sets an expiry. After confirming the mailbox password, review the registered
service name and issue its credential. Save the secret when it is displayed.
Use the credential as an HTTP Bearer token. Never pass it in a URL.

| Consent | REST operation |
|---|---|
| List conversations | `GET /api/conversations` |
| Read conversation content | `GET /api/conversations/{thread_id}` |
| Send mail from this mailbox | `POST /api/mail/send` using an authorized From address and caller-supplied content |

A list-only grant receives conversation metadata with an empty body preview.
A send may set a display name. To send as an alias, first route the alias to the
central mailbox under **Server → Aliases**. In **Server → Accounts → Send as**,
grant the mailbox that sender address. The mailbox owner then chooses **Send mail
from this mailbox** and includes the same address when granting service access.
For example, a credential for `messages@example.test` with explicit consent for
`ada@example.test` can send with `"from": "Ada <ada@example.test>"`. Removing
the mailbox's sender grant takes effect on the service's next send. Existing
service consents without additional addresses allow only the primary sender.
Files and bodies from an existing mailbox draft,
forward or failed send require separate authority. Service sends record the actual
From, service ID, credential ID, mailbox ID, consent ID, and resulting Message-ID
in the management audit log.

Rotate a credential from the same mailbox settings page. If the response is lost,
refresh the list and rotate the current credential. Rotation invalidates the previous
secret. Revoking the consent, retiring the service, or reaching the expiry ends
access. A compromise reset invalidates consents for the affected mailbox. A cold
restore requires each mailbox owner to grant fresh consent. A service whose mailbox
address changes needs a credential issued against its current address.

The machine-readable contract for granting, listing, revoking and issuing
credentials is under `/api/auth/service-grants` in `web/public/openapi.json`.
