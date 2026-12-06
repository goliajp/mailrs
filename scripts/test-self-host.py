#!/usr/bin/env python3
"""Exercise a Kevy or PostgreSQL installation and restore it to a second Compose project.

Requires Docker Compose, OpenSSL, scripts/self-host-requirements.txt and the release images.
Run scripts/test-self-host.py VERSION from any directory.
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
from email import policy
from email.message import EmailMessage
from email.parser import BytesParser
import hashlib
import imaplib
import io
import json
import os
import poplib
import re
from pathlib import Path
import runpy
import secrets
import shutil
import signal
import smtplib
import ssl
import subprocess
import sys
import tempfile
import time
import zipfile
from urllib.error import HTTPError
from urllib.parse import quote, urlencode
from urllib.request import Request, urlopen

import self_host_recovery_sample as recovery_sample
from self_host_app_password import check_app_password
from self_host_browser import browser_check
from self_host_authenticator import enroll_management
from self_host_drafts import WEB_FIELDS, NATIVE_FIELDS, create_web_draft, edit_native_draft, verify_draft
import self_host_service_consent
from self_host_rollback import find_delivery, reconcile_delivery, restore_delivery_file, revoke_session
from self_host_dav import check_dav
from self_host_tls import check_renewal
from self_host_import import check_mbox_import
from self_host_peer import check_forwarding, peer_message, verify_dkim, verify_mobile_submission
from self_host_recovery import (
    ADMIN_ADDRESS, MEMBER_ADDRESS, RECOVERY_ADDRESS, check_code_recovery,
    check_email_recovery, check_recovery_setting, verify_recovered_project,
)

ROOT = Path(__file__).resolve().parents[1]
ADDRESS = "reader@example.test"
PG_INVENTORY_ADDRESS = "inventory@example.test"
MEMBER_MESSAGE_ID = "<before-password-recovery@sender.example.test>"
DELIVERY_ID = "<installation-check@sender.example.test>"
DELIVERY = (f"From: sender@sender.example.test\r\nTo: {ADDRESS}\r\n"
            f"Message-ID: {DELIVERY_ID}\r\nSubject: Delivery check\r\n\r\nHello from the SMTP peer.\r\n").encode()

def saved_message():
    message = EmailMessage(policy=policy.SMTP)
    message["From"] = ADDRESS
    message["To"] = ADDRESS
    message["Subject"] = "Restore check"
    message.set_content("A saved message with an attachment.")
    message.add_attachment(bytes(range(256)), maintype="application", subtype="octet-stream",
                           filename="sample.bin")
    return message.as_bytes()


def run(args, **options):
    return subprocess.run(args, check=True, **options)


def copy_service_layout(source, install, postgres):
    shutil.copyfile(source.parent / "kevy.toml", install.parent / "kevy.toml")
    shutil.copyfile(source / "compose.yml", install / "compose.yml")
    if postgres:
        shutil.copyfile(source / "compose.pg.yml", install / "compose.pg.yml")


def prepare(directory, version="local-check", pg_core_image=None, kit_backend=None):
    install = directory / "self-host"
    install.mkdir()
    copy_service_layout(ROOT / "deploy/self-host", install, pg_core_image)
    shutil.copyfile(ROOT / "deploy/self-host/create-mailbox.py", install / "create-mailbox.py")
    shutil.copyfile(ROOT / "deploy/self-host/setup-admin.py", install / "setup-admin.py")
    shutil.copyfile(ROOT / "deploy/self-host/recovery-kit.py", install / "recovery-kit.py")
    shutil.copyfile(ROOT / "deploy/self-host/common-passwords.txt", install / "common-passwords.txt")
    shutil.copyfile(ROOT / "deploy/self-host/configure.py", install / "configure.py")
    shutil.copyfile(ROOT / "deploy/self-host/check-dkim.py", install / "check-dkim.py")
    configure = [sys.executable, install / "configure.py", "--domain", "example.test", "--hostname", "mail.example.test"]
    if kit_backend:
        for filename in ("VERSION", "release-images.txt"):
            shutil.copyfile(ROOT / "deploy/self-host" / filename, install / filename)
        if kit_backend == "postgres":
            configure.append("--postgres")
    else:
        configure.extend(["--version", version])
        if pg_core_image:
            configure.extend(["--pg-core-image", pg_core_image])
    output = run(configure, capture_output=True, text=True).stdout
    if kit_backend:
        settings = dict(line.split("=", 1) for line in (install / ".env").read_text().splitlines())
        if settings["MAILRS_VERSION"] != version or settings.get("MAILRS_PG_CORE_IMAGE") != pg_core_image:
            raise RuntimeError("installed image references differ from the bundled release image list")
    zone_line, = [line for line in output.splitlines() if " IN TXT " in line]
    (install / "published-dkim.txt").write_text(zone_line)
    initial_config = (install / ".env").read_bytes()
    retry = subprocess.run(configure, capture_output=True)
    if retry.returncode == 0 or (install / ".env").read_bytes() != initial_config:
        raise RuntimeError("setup did not preserve the existing configuration")
    # The fixture root is private; allow the containers to traverse its bind mounts.
    for name in ("certs", "dkim"):
        (install / name).chmod(0o755)
    run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes",
         "-subj", "/CN=Mailrs install test CA", "-addext", "basicConstraints=critical,CA:TRUE",
         "-addext", "keyUsage=critical,keyCertSign,cRLSign", "-addext", "subjectKeyIdentifier=hash",
         "-days", "1", "-keyout", "ca.key", "-out", "ca.pem"],
        cwd=install, stderr=subprocess.DEVNULL)
    run(["openssl", "req", "-new", "-newkey", "rsa:2048", "-nodes",
         "-subj", "/CN=localhost", "-keyout", "certs/privkey.pem", "-out", "leaf.csr"],
        cwd=install, stderr=subprocess.DEVNULL)
    (install / "leaf.ext").write_text("basicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\n"
                                      "authorityKeyIdentifier=keyid:always\nsubjectKeyIdentifier=hash\n"
                                      "keyUsage=critical,digitalSignature,keyEncipherment\n"
                                      "subjectAltName=DNS:localhost,DNS:sender.example.test,DNS:mail.example.test\n")
    run(["openssl", "x509", "-req", "-in", "leaf.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
         "-CAcreateserial", "-days", "1", "-extfile", "leaf.ext", "-out", "certs/fullchain.pem"],
        cwd=install, stderr=subprocess.DEVNULL)
    run([sys.executable, ROOT / "deploy/self-host/check-tls.py", "mail.example.test", "--ca-file", "ca.pem"], cwd=install)
    # Disposable keys, inside the mode-0700 temporary directory.
    for key in ["certs/privkey.pem", "dkim/mail.key"]:
        (install / key).chmod(0o644)
    (install / "test.yml").write_text("""services:
  peer:
    image: axllent/mailpit@sha256:9b3a463be15354c0f0eba91697d80e3e0d8a5623ef0e627cacc836bc17fd5231
    command: ["--smtp", "0.0.0.0:25", "--smtp-require-starttls", "--smtp-tls-cert",
              "/certs/fullchain.pem", "--smtp-tls-key", "/certs/privkey.pem"]
    volumes: ["./certs:/certs:ro"]
    networks:
      default:
        aliases: [sender.example.test]
    ports: ["127.0.0.1::8025"]
  sender:
    tmpfs: [/certs]
    environment:
      MAILRS_OUTBOUND_PAUSE_OVERRIDES: member@example.test:1:20
      SSL_CERT_FILE: /peer-ca.pem
    volumes: ["./ca.pem:/peer-ca.pem:ro"]
  receiver:
    ports: !override ["127.0.0.1::25", "127.0.0.1::465", "127.0.0.1::587"]
  core:
    ports: !override ["127.0.0.1::993", "127.0.0.1::995", "127.0.0.1::4190"]
  web:
    tmpfs: [/certs]
    ports: !override ["127.0.0.1::3100"]
""")
    return install


class Stack:
    def __init__(self, install, env):
        self.project = "mailrs-install-" + secrets.token_hex(6)
        self.install = install
        self.audit_credential = None
        self.audit_session = None
        self.pre_restore_session = None
        files = "compose.yml:compose.pg.yml:test.yml" if env.get("MAILRS_PG_CORE_IMAGE") else "compose.yml:test.yml"
        self.env = dict(env, COMPOSE_PROJECT_NAME=self.project, COMPOSE_FILE=files)

    def compose(self, *args, **options):
        return run(["docker", "compose", "-p", self.project, *args], cwd=self.install, env=self.env, **options)

    def start(self, *services):
        # With --pull never a missing image can leave a partially created stack.
        images = self.compose("config", "--images", capture_output=True, text=True).stdout.splitlines()
        run(["docker", "image", "inspect", *images], env=self.env, stdout=subprocess.DEVNULL)
        self.compose("up", "-d", "--pull", "never", "--wait", "--wait-timeout", "120", *services)

    def remove(self):
        # Compose can exit successfully while reporting that a volume is still in use.
        project = f"label=com.docker.compose.project={self.project}"
        for attempt in range(4):
            try:
                self.compose("down", "-v", "--remove-orphans")
            except subprocess.CalledProcessError:
                if attempt == 3:
                    raise
            else:
                volumes = run(["docker", "volume", "ls", "--filter", project, "--format", "{{.Name}}"],
                              env=self.env, capture_output=True, text=True).stdout.splitlines()
                if not volumes:
                    return
                if attempt == 3:
                    raise RuntimeError(f"{self.project}: test volumes remain after teardown: {', '.join(volumes)}")
                # Docker refuses to remove volumes referenced by any container.
                subprocess.run(["docker", "volume", "rm", *volumes], env=self.env, check=False)
            time.sleep(2 ** attempt)

    def report_failure(self):
        # Services and their health disappear when the disposable project is removed.
        fields = '{{.Label "com.docker.compose.service"}}  {{.Status}}'
        try:
            result = run(["docker", "ps", "--all", "--filter", f"label=com.docker.compose.project={self.project}",
                          "--format", fields], capture_output=True, text=True, timeout=5)
        except (OSError, subprocess.SubprocessError):
            print(f"{self.project}: container status unavailable", file=sys.stderr)
            return
        if result.stdout.strip():
            print(f"{self.project} before cleanup:\n{result.stdout.rstrip()}", file=sys.stderr)

    def port(self, service, port):
        out = self.compose("port", service, str(port), capture_output=True, text=True)
        return int(out.stdout.strip().rsplit(":", 1)[1])

    def login(self, password, address=ADDRESS):
        url = f"http://127.0.0.1:{self.port('web', 3100)}/api/auth/login"
        req = Request(url, json.dumps({"address": address, "password": password}).encode(),
                      {"Content-Type": "application/json"})
        with urlopen(req, timeout=10) as response:
            user = json.load(response)
        if user["address"] != address or not user["token"]:
            raise RuntimeError("web sign-in failed")
        return user["token"]


def volume_backup(stack, operation, directory, expected_error=None, expected_domain=None, image_directory=None, allow_rotation=False, override_dir=None, expected_project=None):
    command = [sys.executable, ROOT / "deploy/self-host/volume-backup.py", operation, directory]
    if allow_rotation:
        command.append("--allow-dkim-rotation")
    if override_dir is not None:
        command.extend(["--override-dir", override_dir])
    if image_directory is not None:
        command.extend(["--images", image_directory])
    if expected_domain is not None:
        command.extend(["--expect-domain", expected_domain])
    if expected_project is not None:
        command.extend(["--expect-project", expected_project])
    if expected_error is None:
        run(command, cwd=stack.install, env=stack.env)
        return
    result = subprocess.run(command, cwd=stack.install, env=stack.env, capture_output=True, text=True)
    if result.returncode == 0 or expected_error not in result.stderr:
        raise RuntimeError(f"{operation} did not reject the invalid state: {result.stderr}")
    print(f"Confirmed {operation} refuses: {expected_error}", flush=True)


def deliver_from_peer(stack, password, tls, message_id, address=ADDRESS, subject="Delivery check", *, mailbox=None):
    with smtplib.SMTP("localhost", stack.port("receiver", 25), timeout=30) as peer:
        peer.starttls(context=tls)
        peer.sendmail("sender@sender.example.test", [address],
                      DELIVERY.replace(DELIVERY_ID.encode(), message_id.encode()).replace(ADDRESS.encode(), address.encode())
                      .replace(b"Subject: Delivery check", b"Subject: " + subject.encode()))
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(mailbox or address, password)
        delivered = read_delivery(imap, message_id)
        if b"Hello from the SMTP peer." not in delivered:
            raise RuntimeError("delivered message body differs")
        return delivered


def deliver_invitation(stack, password, tls, organizer, attendee):
    event_uid = secrets.token_hex(8) + "@sender.example.test"
    topic = "Installation meeting " + event_uid.split("@")[0]
    calendar = "\r\n".join([
        "BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Mailrs//EN", "METHOD:REQUEST",
        "BEGIN:VEVENT", f"UID:{event_uid}", "SEQUENCE:3", "DTSTAMP:20261128T000000Z",
        "DTSTART:20261201T100000Z", "DTEND:20261201T103000Z", f"SUMMARY:{topic}",
        f"ORGANIZER:mailto:{organizer}", f"ATTENDEE;RSVP=TRUE:mailto:{attendee}",
        "END:VEVENT", "END:VCALENDAR", "",
    ])
    letter = EmailMessage(policy=policy.SMTP)
    letter["From"], letter["To"], letter["Subject"] = organizer, ADDRESS, topic
    letter["Message-ID"] = f"<{event_uid}>"
    letter.set_content(topic)
    letter.add_alternative(calendar, subtype="calendar", params={"method": "REQUEST"})
    with smtplib.SMTP("localhost", stack.port("receiver", 25), timeout=30) as peer:
        peer.starttls(context=tls)
        if peer.send_message(letter):
            raise RuntimeError("the invitation recipient was refused")
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=15) as imap:
        imap.login(ADDRESS, password)
        _, uid, _ = delivery_record(imap, letter["Message-ID"])
    return uid.decode("ascii"), event_uid, topic


def check_invite_reply(stack, password, tls, *, check_forwarded=True):
    organizer = "chair@sender.example.test"
    base = f"http://127.0.0.1:{stack.port('web', 3100)}/api"
    headers = {"Authorization": "Bearer " + stack.login(password), "Content-Type": "application/json"}

    def accept(uid):
        return urlopen(Request(f"{base}/invites/{uid}/rsvp", b'{"partstat":"ACCEPTED"}', headers), timeout=15)

    if check_forwarded:
        uid, _, _ = deliver_invitation(stack, password, tls, organizer, "other@example.test")
        try:
            with accept(uid) as response:
                raise RuntimeError(f"unlisted attendee received HTTP {response.status}, expected 403")
        except HTTPError as error:
            with error:
                if error.code != 403 or json.load(error).get("success") is not False:
                    raise RuntimeError("the server did not refuse the unlisted attendee") from error
        fresh = {"Authorization": "Bearer " + stack.login(password)}
        with urlopen(Request(f"{base}/mail/messages/{uid}", headers=fresh), timeout=15) as response:
            message = json.load(response)
        if message["invite_method"] != "REQUEST" or message["rsvp_status"] is not None or message["rsvp_at"] is not None:
            raise RuntimeError("the forwarded invitation shows a reply after signing in again")
        print("Forwarded invitation refused; a new session shows no RSVP or reply time.", flush=True)

    uid, event_uid, topic = deliver_invitation(stack, password, tls, organizer, ADDRESS)
    with accept(uid) as response:
        if response.status != 200 or json.load(response).get("success") is not True:
            raise RuntimeError("the reader's meeting reply was not queued")
    raw = peer_message(stack, "Subject", "Accepted: " + topic)
    verify_dkim(raw, stack.install)
    received = BytesParser(policy=policy.default).parsebytes(raw)
    if ([a.addr_spec for a in received["To"].addresses] != [organizer]
            or [a.addr_spec for a in received["From"].addresses] != [ADDRESS]):
        raise RuntimeError("the meeting reply has the wrong organizer or reader")
    parts = [p for p in received.walk() if p.get_content_type() == "text/calendar"]
    if len(parts) != 1 or parts[0].get_param("method", "").upper() != "REPLY":
        raise RuntimeError("the organizer did not receive a calendar reply")
    fields = re.sub(r"\r?\n[ \t]", "", parts[0].get_content()).splitlines()
    attendees = [line.upper() for line in fields if line.upper().startswith("ATTENDEE;")]
    if (not {"METHOD:REPLY", f"UID:{event_uid}", "SEQUENCE:3"}.issubset(fields)
            or len(attendees) != 1 or not attendees[0].endswith(":MAILTO:" + ADDRESS.upper())
            or "PARTSTAT=ACCEPTED" not in attendees[0].split(":")[0].split(";")):
        raise RuntimeError("the reply differs from the original event or the reader's answer")
    print("The organizer received the signed meeting reply with the original UID and sequence.", flush=True)


def read_delivery(imap, message_id=DELIVERY_ID):
    _, _, delivered = delivery_record(imap, message_id)
    return delivered


def delivery_record(imap, message_id):
    deadline = time.monotonic() + 45
    while time.monotonic() < deadline:
        result, _ = imap.select("INBOX", readonly=True)
        if result != "OK":
            raise RuntimeError("cannot select Inbox")
        result, data = imap.uid("SEARCH", None, "HEADER", "Message-ID", message_id)
        if result != "OK":
            raise RuntimeError("cannot search Inbox")
        matches = data[0].split()
        if matches:
            if len(matches) != 1:
                raise RuntimeError("delivery duplicated")
            result, rows = imap.uid("FETCH", matches[0], "(BODY.PEEK[])")
            if result != "OK" or not isinstance(rows[0], tuple):
                raise RuntimeError("cannot read delivered message")
            _, validity = imap.response("UIDVALIDITY")
            if not validity or not validity[0]:
                raise RuntimeError("Inbox did not report UIDVALIDITY")
            return validity[0], matches[0], rows[0][1]
        time.sleep(1)
    raise RuntimeError("SMTP accepted the message but it never appeared in Inbox")


def shared_delivery_records(stack, accounts, tls, message_id):
    records = {}
    for address, password in accounts.items():
        with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
            imap.login(address, password)
            records[address] = delivery_record(imap, message_id)
    return records


def verify_shared_delivery(stack, accounts, tls, message_id, before, stage):
    current = shared_delivery_records(stack, accounts, tls, message_id)
    for address in accounts:
        if current[address] != before[address]:
            raise RuntimeError(f"{stage} changed the Inbox identifiers or message bytes for {address}")
    print(f"Both recipients retained their Inbox UIDVALIDITY, message UID and shared delivery bytes after {stage}.", flush=True)


def pop3_delivery_id(stack, password, tls, delivered):
    """Find the SMTP fixture over POP3S and return its persistent unique ID."""
    client = poplib.POP3_SSL("localhost", stack.port("core", 995), context=tls, timeout=15)
    try:
        client.user(ADDRESS)
        client.pass_(password)
        _, listing, _ = client.uidl()
        matches = []
        for row in listing:
            number, uid = row.split()
            _, headers, _ = client.top(int(number), 0)
            message = BytesParser(policy=policy.default).parsebytes(b"\r\n".join(headers), headersonly=True)
            if message["Message-ID"] == DELIVERY_ID:
                _, lines, _ = client.retr(int(number))
                if b"\r\n".join(lines) + b"\r\n" != delivered:
                    raise RuntimeError("POP3 retrieval differs from the message received over IMAP")
                matches.append(uid)
        if len(matches) != 1 or sum(row.split()[1] == matches[0] for row in listing) != 1:
            raise RuntimeError("the delivered message did not have one unique POP3 ID")
        client.quit()
        return matches[0]
    finally:
        client.close()


def submit_reply(stack, password, tls, parent_id, address=ADDRESS, subject="Delivery check"):
    recipient = "sender@sender.example.test"
    reply = EmailMessage()
    reply["From"] = address
    reply["To"] = recipient
    reply["Subject"] = "Re: " + subject
    reply["Message-ID"] = f"<{secrets.token_hex(12)}@example.test>"
    reply["In-Reply-To"] = parent_id
    reply.set_content("Your message reached our inbox.")
    with smtplib.SMTP("localhost", stack.port("receiver", 587), timeout=15) as smtp:
        smtp.starttls(context=tls)
        smtp.login(address, password)
        smtp.send_message(reply)
    return reply


def verify_reply(stack, reply):
    raw = peer_message(stack, "MessageID", reply["Message-ID"].strip("<>"))
    received = BytesParser(policy=policy.default).parsebytes(raw)
    if (received["From"] != reply["From"] or received["To"] != reply["To"]
            or received["In-Reply-To"] != reply["In-Reply-To"]
            or received.get_content().strip() != reply.get_content().strip()):
        raise RuntimeError("the peer received an unexpected reply")
    verify_dkim(raw, stack.install)


def send_reply(stack, password, tls, parent_id):
    verify_reply(stack, submit_reply(stack, password, tls, parent_id))


def check_private_replies(stack, accounts, tls):
    marker = secrets.token_hex(12)
    original = f"<{marker}@sender.example.test>"
    subject = f"Shared conversation {marker}"
    reply_ids = {}
    for address, password in accounts.items():
        deliver_from_peer(stack, password, tls, original, address, subject)
        reply = submit_reply(stack, password, tls, original, address, subject)
        verify_reply(stack, reply)
        reply_ids[address] = reply["Message-ID"].strip("<>")

    base = f"http://127.0.0.1:{stack.port('web', 3100)}/api/conversations"
    for address, password in accounts.items():
        headers = {"Authorization": "Bearer " + stack.login(password, address)}

        def get(path):
            with urlopen(Request(base + path, headers=headers), timeout=10) as response:
                return json.load(response)

        expected = {original.strip("<>"), reply_ids[address]}
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            matches = [row for row in get("?limit=50") if marker in row["subject"]]
            if len(matches) == 1:
                messages = get("/" + quote(matches[0]["thread_id"], safe=""))
                ids = {message["message_id"].strip("<>") for message in messages}
                if ids - expected:
                    raise RuntimeError(f"an unrelated message appeared in the private reply thread for {address}")
                if ids == expected:
                    break
            time.sleep(1)
        else:
            raise RuntimeError(f"the original and private reply never appeared together for {address}")
    print("Both mailboxes saw the shared original and only their own signed reply.", flush=True)


def running_major(stack):
    base = f"http://127.0.0.1:{stack.port('web', 3100)}"
    with urlopen(base + "/api/health", timeout=10) as response:
        return int(json.load(response)["version"].split(".", 1)[0])


def read_installation_audit(stack, mailbox_token, **query):
    base = f"http://127.0.0.1:{stack.port('web', 3100)}"
    major = running_major(stack)
    request = Request(base + "/api/admin/audit-log?" + urlencode(query),
                      headers={"Authorization": f"Bearer {mailbox_token}"})
    if major == 2:
        with urlopen(request, timeout=10) as response:
            return json.load(response)["items"]
    if major != 3:
        raise RuntimeError(f"Unknown audit authentication contract for version {major}")
    try:
        with urlopen(request, timeout=10):
            pass
    except HTTPError as error:
        if error.code != 401:
            raise
    else:
        raise RuntimeError("V3 accepted mailbox credentials for the installation audit log")

    username = "rehearsal.auditor"
    data = dict(username=username, auditQuery=query, credential=stack.audit_credential,
                preRestoreSession=stack.pre_restore_session)
    reenroll = False
    if stack.pre_restore_session is not None:
        core = stack.compose("ps", "-q", "core", capture_output=True, text=True).stdout.strip()
        policy = run(["docker", "inspect", "--format",
                      '{{index .Config.Labels "io.mailrs.management.restore-passkeys"}}', core],
                     capture_output=True, text=True).stdout.strip()
        reenroll = policy == "reenroll"
        if reenroll:
            browser_check(stack, "self-host-management.mjs", dict(data, verifyRestoredKeyDenied=True),
                          stdout=subprocess.PIPE)
            data["credential"] = None
    if stack.audit_credential is None or reenroll:
        setup = [sys.executable, stack.install / "setup-admin.py"]
        run([*setup, "--username", "installation.operator"], env=stack.env)
        with tempfile.TemporaryDirectory(dir=stack.install) as private:
            grant = Path(private) / "enroll"
            action = "--recover" if reenroll else "--add-instance-admin"
            run([*setup, action, username, "--enrollment-file", grant], env=stack.env)
            data["grant"] = grant.read_text().strip()
    result = browser_check(stack, "self-host-management.mjs", data, stdout=subprocess.PIPE)
    exported = json.loads(result.stdout)
    stack.audit_credential = exported["credential"]
    stack.audit_session = exported["session"]
    stack.pre_restore_session = None
    return exported["items"]


def installation_headers(stack, mailbox_token, origin):
    read_installation_audit(stack, mailbox_token, limit=1)
    return management_headers(stack, stack.audit_session, origin)


def management_headers(stack, cookie, origin):
    headers = {"Cookie": cookie["name"] + "=" + cookie["value"],
               "Content-Type": "application/json", "Origin": "https://" + stack.env["MAILRS_HOSTNAME"]}
    with urlopen(Request(origin + "/api/management/session", headers=headers), timeout=5) as response:
        session = json.load(response)
    headers["X-Mailrs-Admin-CSRF"] = session["csrf_token"]
    return headers, session["id"]


def check_receive_only_alias(stack, admin_token, admin_password, member_password, tls, check_pop3):
    alias = "receive-only@" + stack.env["MAILRS_DOMAIN"]
    base = f"http://127.0.0.1:{stack.port('web', 3100)}/api"
    headers = {"Authorization": f"Bearer {admin_token}", "Content-Type": "application/json"}
    if running_major(stack) == 3:
        headers, _ = installation_headers(stack, admin_token, base.removesuffix("/api"))
    else:
        with urlopen(Request(base + "/auth/confirm", json.dumps({"password": admin_password}).encode(), headers), timeout=10):
            pass
    body = {"source_address": alias, "target_address": MEMBER_ADDRESS}
    with urlopen(Request(base + "/admin/aliases", json.dumps(body).encode(), headers), timeout=10):
        pass
    message_id = f"<alias-{secrets.token_hex(8)}@sender.example.test>"
    letter = deliver_from_peer(stack, member_password, tls, message_id, alias, mailbox=MEMBER_ADDRESS)
    if BytesParser(policy=policy.default).parsebytes(letter)["To"].addresses[0].addr_spec != alias:
        raise RuntimeError("Alias delivery lost the original To address")
    try:
        stack.login(member_password, alias)
    except HTTPError as error:
        if error.code != 401 or error.headers.get_all("Set-Cookie"):
            raise RuntimeError(f"Unexpected web alias login response (HTTP {error.code})") from None
    else:
        raise RuntimeError("Web login accepted a receive-only alias")
    stack.login(member_password, MEMBER_ADDRESS)
    for address in (alias, MEMBER_ADDRESS):
        with smtplib.SMTP_SSL("localhost", stack.port("receiver", 465), context=tls, timeout=10) as smtp:
            smtp.ehlo()
            try:
                smtp.auth("PLAIN", lambda challenge=None: f"\0{address}\0{member_password}")
            except smtplib.SMTPAuthenticationError as error:
                if address != alias or error.smtp_code != 535:
                    raise RuntimeError(f"Unexpected submission login status {error.smtp_code}") from None
            else:
                if address == alias:
                    raise RuntimeError("SMTP submission accepted a receive-only alias")
        with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
            try:
                imap.login(address, member_password)
            except imaplib.IMAP4.error as error:
                if address != alias or "invalid credentials" not in str(error).lower():
                    raise
            else:
                if address == alias:
                    raise RuntimeError("IMAP login accepted a receive-only alias")
        if check_pop3:
            client = poplib.POP3_SSL("localhost", stack.port("core", 995), context=tls, timeout=10)
            try:
                client.user(address)
                try:
                    client.pass_(member_password)
                except poplib.error_proto as error:
                    if address != alias or "invalid credentials" not in str(error).lower():
                        raise
                else:
                    if address == alias:
                        raise RuntimeError("POP3 login accepted a receive-only alias")
                client.quit()
            finally:
                client.close()
    protocols = "SMTP, IMAP and POP3" if check_pop3 else "SMTP and IMAP"
    print(f"Verified alias delivery and primary-only web, {protocols} login.", flush=True)


def check_paused_mail(stack, admin_token, reader_token, password, tls, browser_password):
    origin = f"http://127.0.0.1:{stack.port('web', 3100)}"
    api = origin + "/api/admin/outbound/paused"
    resume = api + "/" + MEMBER_ADDRESS + "/resume"
    headers = {"Authorization": f"Bearer {admin_token}", "Content-Type": "application/json"}

    major = running_major(stack)
    actor = ADMIN_ADDRESS
    if major == 3:
        headers, actor = installation_headers(stack, admin_token, origin)

    def submit():
        return submit_reply(stack, password, tls, DELIVERY_ID, MEMBER_ADDRESS)

    def copies(message):
        url = f"http://127.0.0.1:{stack.port('peer', 8025)}/api/v1/messages?limit=100"
        with urlopen(url, timeout=5) as response:
            return sum(item["MessageID"].strip("<>") == message["Message-ID"].strip("<>")
                       for item in json.load(response)["messages"])

    verify_reply(stack, submit())
    for choice in ("send", "discard"):
        held = submit()
        deadline = time.monotonic() + 30
        while True:
            with urlopen(Request(api, headers=headers), timeout=5) as response:
                items = json.load(response)["items"]
            if any(item["address"] == MEMBER_ADDRESS and item["held"] == 1 for item in items):
                break
            if time.monotonic() >= deadline:
                raise RuntimeError("the submitted message did not appear in the paused account")
            time.sleep(0.25)
        if copies(held):
            raise RuntimeError("the SMTP peer received mail before it was released")

        if choice == "send":
            try:
                submit()
            except smtplib.SMTPSenderRefused as error:
                if error.smtp_code != 550 or b"5.7.1" not in error.smtp_error:
                    raise
            else:
                raise RuntimeError("the paused account could submit a new message")
            deliver_from_peer(stack, password, tls, "<while-paused@sender.example.test>", MEMBER_ADDRESS)

        body = json.dumps({"held": choice}).encode()
        ordinary = {"Content-Type": "application/json", "Authorization": f"Bearer {reader_token}"}
        try:
            with urlopen(Request(resume, body, ordinary), timeout=5):
                pass
        except HTTPError as error:
            if error.code != (401 if major == 3 else 403):
                raise
        else:
            raise RuntimeError("an ordinary user could release another account's held mail")
        if browser_password is not None:
            from self_host_browser import release_in_browser
            result = release_in_browser(stack, ADMIN_ADDRESS, browser_password, MEMBER_ADDRESS, choice)
        else:
            with urlopen(Request(resume, body, headers), timeout=5) as response:
                result = json.load(response)
        if result != {"sent": int(choice == "send"), "discarded": int(choice == "discard")}:
            raise RuntimeError(f"unexpected release counts: {result}")
        if choice == "send":
            verify_reply(stack, held)
            released = held
    with urlopen(Request(api, headers=headers), timeout=5) as response:
        if any(item["address"] == MEMBER_ADDRESS for item in json.load(response)["items"]):
            raise RuntimeError("the released mailbox is still paused")
    if copies(released) != 1 or copies(held) != 0:
        raise RuntimeError("the peer mailbox does not match the administrator's release decisions")
    rows = read_installation_audit(stack, admin_token, action="outbound.resume")
    actions = [(item["action"], item["detail"]) for item in rows
               if item["target"] == MEMBER_ADDRESS and item["actor"] == actor]
    expected = [("outbound.resume", "sent=0 discarded=1"), ("outbound.resume", "sent=1 discarded=0")]
    if major == 3:
        expected.extend([("outbound.resume.requested", "send"), ("outbound.resume.requested", "discard")])
    if sorted(actions) != sorted(expected):
        raise RuntimeError(f"unexpected outbound release audit: {actions}")
    print("Verified administrator release, delivery, discard and audit of held outbound mail.", flush=True)


def verify_client_settings(stack, address, password, tls):
    base = f"http://127.0.0.1:{stack.port('web', 3100)}"
    expected_host = stack.env["MAILRS_HOSTNAME"]
    checker = runpy.run_path(str(ROOT / "deploy/self-host/check-client-settings.py"))
    checker["check_mail_apps"](base, expected_host, stack.env["MAILRS_DOMAIN"])
    for path in ("/.well-known/autoconfig/mail/config-v1.1.xml", "/mail/config-v1.1.xml"):
        with urlopen(base + path, timeout=10) as response:
            checker["verify"](response.read(), stack.env["MAILRS_DOMAIN"], expected_host)
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(address, password)
        if imap.select("INBOX", readonly=True)[0] != "OK":
            raise RuntimeError("the advertised IMAP service could not open the inbox")
    with smtplib.SMTP_SSL("localhost", stack.port("receiver", 465), context=tls, timeout=10) as smtp:
        smtp.login(address, password)
    print("Thunderbird, Outlook and Apple Mail advertise the installation hostname; IMAPS and SMTPS sign-in passed.", flush=True)


def verify_standard_folders(stack, address, password, tls):
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=15) as imap:
        imap.login(address, password)
        status, rows = imap.list()
        if status != "OK":
            raise RuntimeError("could not list the new mailbox")
        for role in ("Sent", "Drafts", "Junk", "Trash"):
            flag = b"\\" + role.encode()
            matches = [row for row in rows if flag in row.partition(b")")[0].lstrip(b"(").split()]
            if len(matches) != 1:
                raise RuntimeError(f"expected one selectable folder for the {role} role")
            folder = matches[0].split(b' "/" ', 1)[1].decode("ascii")
            if imap.select(folder, readonly=True)[0] != "OK":
                raise RuntimeError(f"could not open the {role} folder")


def verify_international_folder(stack, password, token, tls):
    # RFC 3501 rev1 mailbox spelling of 收据 & Receipts.
    wire = '"&ZTZjbg- &- Receipts"'
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=15) as imap:
        imap.login(ADDRESS, password)
        if imap.create(wire)[0] != "OK":
            raise RuntimeError("could not create the international IMAP folder")
        status, rows = imap.list('""', wire)
        if status != "OK" or not any(row and row.endswith(wire.encode("ascii")) for row in rows):
            raise RuntimeError("IMAP LIST did not return the international folder")
        api = f"http://127.0.0.1:{stack.port('web', 3100)}/api/mail/folders"
        with urlopen(Request(api, headers={"Authorization": f"Bearer {token}"}), timeout=15) as response:
            names = {folder["name"] for folder in json.load(response)}
        if "收据 & Receipts" not in names or wire.strip('"') in names:
            raise RuntimeError("the Web folder list did not preserve the IMAP folder's Unicode name")
        if imap.delete(wire)[0] != "OK":
            raise RuntimeError("could not delete the international IMAP folder")
    print("The same folder name was visible in IMAP and on the Web.", flush=True)


def verify_dashboard_total(stack, token, expected):
    api = f"http://127.0.0.1:{stack.port('web', 3100)}/api/mail/stats"
    with urlopen(Request(api, headers={"Authorization": f"Bearer {token}"}), timeout=10) as response:
        actual = json.load(response)["total_messages"]
    if type(actual) is not int or actual != expected:
        raise RuntimeError(f"Home reports {actual} messages for a test mailbox containing {expected}")
    print(f"Home counted all {expected} stored messages in the test mailbox.", flush=True)


def verify_dashboard_folders(stack, token, samples):
    api = f"http://127.0.0.1:{stack.port('web', 3100)}/api/mail/folders"
    with urlopen(Request(api, headers={"Authorization": f"Bearer {token}"}), timeout=15) as response:
        folders = {folder["name"]: folder for folder in json.load(response)}
    for sample in samples:
        name = sample.folder.strip('"')
        expected = (len(sample.uids), sample.unread)
        folder = folders.get(name)
        if folder is None or (folder["total"], folder["unseen"]) != expected:
            raise RuntimeError(f"Web folder {name!r} differs from the IMAP sample, expected {expected}")


def verify_sample_dashboard(stack, address, password, samples):
    token = stack.login(password, address)
    verify_dashboard_total(stack, token, sum(len(sample.uids) for sample in samples))
    verify_dashboard_folders(stack, token, samples)
    print(f"Web and IMAP agree on mailbox and unread counts for the sample folders ({len(samples)}).", flush=True)


def verify_dashboard_storage(stack, token):
    api = f"http://127.0.0.1:{stack.port('web', 3100)}/api"
    auth = {"Authorization": f"Bearer {token}"}
    with urlopen(Request(api + "/storage", headers=auth), timeout=10) as response:
        used = json.load(response)["used_bytes"]
    with urlopen(Request(api + "/mail/stats", headers=auth), timeout=10) as response:
        dashboard = json.load(response)["storage_bytes"]
    if type(used) is not int or used <= 0 or type(dashboard) is not int or dashboard != used:
        raise RuntimeError(f"populated mailbox reports {dashboard} storage bytes on Home and {used} in account storage")
    print(f"Home and account storage both report {used} bytes for the populated mailbox.", flush=True)


def connect_restarted_imap(stack, tls):
    """Wait for the independently bound IMAPS listener after the core restarts."""
    port = stack.port("core", 993)
    deadline = time.monotonic() + 45
    while True:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise RuntimeError("Timed out waiting for the restarted IMAPS listener")
        try:
            return imaplib.IMAP4_SSL("localhost", port, ssl_context=tls, timeout=min(10, remaining))
        except (ConnectionRefusedError, TimeoutError) as error:
            if time.monotonic() + 1 >= deadline:
                raise RuntimeError("Restarted core did not accept a verified IMAPS connection within 45s") from error
            print("Waiting for the restarted core's IMAPS listener.", flush=True)
            time.sleep(1)


def verify_mailbox(stack, password, token, tls, message, delivered):
    verify_image(stack)
    stack.login(password)
    api = f"http://127.0.0.1:{stack.port('web', 3100)}/api"
    auth = {"Authorization": f"Bearer {token}"}
    with urlopen(Request(api + "/auth/me", headers=auth), timeout=10) as response:
        if json.load(response)["address"] != ADDRESS:
            raise RuntimeError("shared session did not survive")
    for query, expect_delivery in [("peer", True), (secrets.token_hex(16), False)]:
        request = Request(api + "/conversations/search?folder=inbox&q=" + query, headers=auth)
        with urlopen(request, timeout=10) as response:
            hits = json.load(response)
        if expect_delivery:
            if DELIVERY_ID.strip("<>") not in {hit["thread_id"] for hit in hits}:
                raise RuntimeError("inbox search did not return the restored SMTP message")
        elif hits:
            raise RuntimeError("inbox search returned messages for an absent term")
    print("Verified inbox search using the existing web session.", flush=True)
    with connect_restarted_imap(stack, tls) as imap:
        imap.login(ADDRESS, password)
        imap.select("INBOX")
        result, data = imap.fetch("1", "(RFC822)")
        if result != "OK" or message != data[0][1]:
            raise RuntimeError("saved message or attachment differs")
        if read_delivery(imap) != delivered:
            raise RuntimeError("the SMTP-delivered message changed")


def change_subscription(stack, address, password, tls, folder, *, subscribe):
    """Check the saved state in a new IMAPS session before changing it."""
    name = folder.strip('"')
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(address, password)

        def visible(command):
            status, rows = command('""', folder)
            if status != "OK":
                raise RuntimeError(f"cannot list {name}")
            if rows == [None]:
                return False
            expected = name.encode()
            if len(rows) != 1 or rows[0].partition(b' "/" ')[2] not in (expected, b'"' + expected + b'"'):
                raise RuntimeError(f"unexpected listing for {name}: {rows!r}")
            return True

        if not visible(imap.list) or visible(imap.lsub) == subscribe:
            raise RuntimeError(f"unexpected saved folder or subscription for {name}")
        if imap.select(folder, readonly=True)[0] != "OK":
            raise RuntimeError(f"cannot open {name} before changing its subscription")
        command = imap.subscribe if subscribe else imap.unsubscribe
        if command(folder)[0] != "OK" or visible(imap.lsub) != subscribe:
            raise RuntimeError(f"changing the subscription did not update the listing for {name}")
        if imap.select(folder, readonly=True)[0] != "OK":
            raise RuntimeError(f"cannot open {name} after changing its subscription")


def check_cold_imap_index(stack, tls):
    """Open a restored Maildir in an account that has never signed in to IMAP."""
    address = "uid-recovery@example.test"
    password = secrets.token_urlsafe(32)
    run([sys.executable, stack.install / "create-mailbox.py", address], env=stack.env,
        input=(password + "\n") * 2, text=True, start_new_session=True, capture_output=True)
    raw = (b"From: sender@example.test\r\nTo: uid-recovery@example.test\r\n"
           b"Message-ID: <receipt@example.test>\r\nSubject: Receipt\r\n\r\nPaid.\r\n")
    # Both physical copies have the same RFC Message-ID. The last UID belongs
    # to an expunged message, so the directory listing alone cannot recover it.
    stack.compose("exec", "-T", "core", "sh", "-ec", """
        home="${MAILRS_MAILDIR:?}/example.test/uid-recovery"
        mkdir -p "$home"
        cd "$home"
        mkdir .Filed
        mkdir -p cur new tmp .Filed/cur .Filed/new .Filed/tmp
        source=1700000001.M1P1.h
        filed=1700000002.M1P1.h
        cat > "new/$source"
        cp "new/$source" ".Filed/cur/$filed:2,S"
        printf '%s\\n' '3 V123 N84' "41 :$source" "57 :.Filed/cur/$filed:2,S" '83 :expunged' > mailrs-uidlist
    """, input=raw)
    port = stack.port("core", 993)
    with imaplib.IMAP4_SSL("localhost", port, ssl_context=tls, timeout=10) as imap:
        imap.login(address, password)
        for folder, uid in [("Filed", b"57"), ("INBOX", b"41")]:
            _, actual = recovery_sample.inventory(imap, folder)
            if actual != [uid]:
                raise RuntimeError(f"{folder}: expected restored UID {uid!r}, got {actual!r}")
            status, rows = imap.uid("FETCH", uid, "(BODY.PEEK[])")
            if status != "OK" or [row[1] for row in rows if isinstance(row, tuple)] != [raw]:
                raise RuntimeError(f"{folder}: the restored UID did not return the original message")
        if imap.select("Filed")[0] != "OK" or imap.uid("COPY", "57", "INBOX")[0] != "OK":
            raise RuntimeError("could not copy the recovered receipt to INBOX")
    with imaplib.IMAP4_SSL("localhost", port, ssl_context=tls, timeout=10) as imap:
        imap.login(address, password)
        _, uids = recovery_sample.inventory(imap, "INBOX")
        if len(uids) != 2 or uids[0] != b"41" or int(uids[1]) <= 83:
            raise RuntimeError(f"copy after UID recovery reused a historical number: {uids!r}")
    print("Recovered both filed IMAP UIDs and copied above the historical high-water mark.", flush=True)


def check_header_search(imap):
    folder = "SearchReceipts-" + secrets.token_hex(4)
    if imap.create(folder)[0] != "OK":
        raise RuntimeError("could not create the IMAP search test folder")
    headers = (
        b"Received: from first-hop.example.test\r\nReceived: from second-hop.example.test\r\n"
        b" by relay.example.test\r\nSubject: Transit",
        (b"X-Padding: " + b"p" * 750 + b"\r\n") * 24 + b"List-Id: <billing.example.test>\r\nSubject: Newsletter",
        b"Subject: =?utf-8?B?RGVsaXZlcnkgcmVjZWlwdA==?=",
    )
    for index, header in enumerate(headers):
        envelope = f"From: reader@example.test\r\nMessage-ID: <{folder}-{index}@example.test>\r\n".encode()
        if imap.append(folder, None, None, envelope + header + b"\r\n\r\nBody only.\r\n")[0] != "OK":
            raise RuntimeError("could not append the IMAP header search fixture")
    if imap.select(folder, readonly=True)[0] != "OK":
        raise RuntimeError("could not open the IMAP search test folder")
    status, result = imap.uid("SEARCH", None, "ALL")
    uids = result[0].split() if status == "OK" else []
    if len(set(uids)) != len(headers) or len(uids) != len(headers):
        raise RuntimeError(f"unexpected IMAP search test folder contents: {result!r}")
    for query, expected in (
        ("HEADER Received first-hop.example.test", uids[:1]),
        ("HEADER Received second-hop.example.test", uids[:1]),
        ('HEADER Received "by relay.example.test"', uids[:1]),
        ("HEADER List-Id billing.example.test", uids[1:2]),
        ("HEADER List-Id marketing.example.test", []),
        ('SUBJECT "delivery receipt"', uids[2:]),
        ('SUBJECT "body only"', []),
    ):
        status, result = imap.uid("SEARCH", None, query)
        if status != "OK" or result != [b" ".join(expected)]:
            raise RuntimeError(f"UID SEARCH {query} expected {expected!r}, got {result!r}")
    print("IMAPS verified repeated, folded, late and encoded mail headers.", flush=True)


def check_imap_ranges(stack, password, tls):
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(ADDRESS, password)
        if imap.select("INBOX", readonly=True)[0] != "OK":
            raise RuntimeError("could not open INBOX for the IMAP range check")
        status, data = imap.uid("SEARCH", None, "ALL")
        uids = sorted(int(value) for value in data[0].split()) if status == "OK" else []
        if len(uids) < 2 or len(set(uids)) != len(uids):
            raise RuntimeError("the IMAP range check requires at least two distinct INBOX UIDs")
        low, high = uids[-2:]
        for command, arguments in [
            ("SEARCH", (None, "UID", "*")),
            ("SEARCH", (None, "UID", "4294967295:*")),
            ("SORT", ("(ARRIVAL)", "UTF-8", "UID", "*")),
        ]:
            status, result = imap.uid(command, *arguments)
            if status != "OK" or result != [str(high).encode()]:
                raise RuntimeError(f"UID {command} {arguments} should return only {high}, got {result!r}")
        status, result = imap.uid("FETCH", f"*:{low},{high}", "(UID)")
        # The server may vary the order of FETCH responses.
        expected = [f"{seq} (UID {uid})".encode() for seq, uid in enumerate(uids, 1) if uid >= low]
        if status != "OK" or sorted(result) != sorted(expected):
            raise RuntimeError(f"overlapping UID FETCH ranges should return {expected!r} once, got {result!r}")
        status, result = imap.uid("SEARCH", None, "HEADER", "Message-ID", DELIVERY_ID)
        if status != "OK" or len(result[0].split()) != 1:
            raise RuntimeError("could not identify the original peer delivery for sorting")
        peer_uid = int(result[0])
        saved_uid = uids[0]
        subset = f"{saved_uid},{peer_uid}"
        for field, wanted in (("TO", [saved_uid, peer_uid]), ("CC", []), ("BCC", [])):
            status, result = imap.uid("SEARCH", None, "UID", subset, field, ADDRESS)
            if status != "OK" or sorted(int(uid) for uid in result[0].split()) != wanted:
                raise RuntimeError(f"UID SEARCH {field} returned {result!r} for the two directly addressed messages")
        # The peer's subject (Delivery check) sorts before the saved attachment (Restore check).
        # Neither message has a Cc: the reverse modifier must leave the next
        # criterion and the implicit mailbox order alone.
        for criteria, expected_order in [
            ("(SUBJECT)", [peer_uid, saved_uid]),
            ("(REVERSE CC SUBJECT)", [peer_uid, saved_uid]),
            ("(REVERSE CC)", [saved_uid, peer_uid]),
        ]:
            status, result = imap.uid("SORT", criteria, "UTF-8", "UID", subset,
                                      "OR", "BODY", '"Hello from the SMTP peer."', "BODY", '"A saved message with an attachment."')
            expected = " ".join(map(str, expected_order)).encode()
            if status != "OK" or result != [expected]:
                raise RuntimeError(f"body-filtered SORT {criteria} expected {expected!r}, got {result!r}")
        check_header_search(imap)
    print("IMAPS verified wildcard and overlapping UID ranges and sorted body matches by subject.", flush=True)


def check_spoof_report(stack, password, tls):
    def report():
        result = stack.compose("exec", "-T", "core", "sh", "-ec",
                               'curl --fail --silent --show-error -X POST '
                               '-H "Authorization: Bearer $MAILRS_CORE_API_SECRET" '
                               'http://127.0.0.1:3301/v1/admin/maintenance:spoof-landing',
                               capture_output=True, text=True)
        return json.loads(result.stdout)

    before = report()
    message = EmailMessage(policy=policy.SMTP)
    message["From"] = ADDRESS
    message["To"] = ADDRESS
    message["Subject"] = "Question about a delivery report"
    message["Message-ID"] = f"<{secrets.token_hex(12)}@example.test>"
    message.set_content("What does dmarc=fail mean in a delivery report?")
    raw = message.as_bytes()
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(ADDRESS, password)
        if imap.append("INBOX", None, None, raw)[0] != "OK" or read_delivery(imap, message["Message-ID"]) != raw:
            raise RuntimeError("the report fixture could not be read back from the mailbox")
    after = report()
    if after["messages_scanned"] != before["messages_scanned"] + 1:
        raise RuntimeError("the report did not scan exactly one additional mailbox copy")
    for field in ("file_unreadable", "dmarc_fail", "forged_hosted_domain"):
        if after[field] != before[field]:
            raise RuntimeError(f"an ordinary stored question changed {field} in the spoof report")
    print("The spoof report read the new mailbox copy and counted no authentication failure.", flush=True)


def check_fraud_preview(stack, password, tls):
    def preview():
        response = stack.compose(
            "exec", "-T", "core", "sh", "-ec",
            'curl -fsS -X POST -H "Authorization: Bearer $MAILRS_CORE_API_SECRET" '
            '"http://localhost:3301/v1/admin/maintenance:fraud-rescan?action=hold&limit=500"',
            capture_output=True, text=True,
        )
        report = json.loads(response.stdout)
        if not report["dry_run"] or not report["done"] or report["verdict_failed"]:
            raise RuntimeError("the installed core did not complete its fraud preview")
        if any(report[key] for key in ("held", "released", "moved_to_junk", "deleted")):
            raise RuntimeError("a fraud preview reported a mailbox change")
        return report

    before = preview()
    marker = secrets.token_hex(12)
    message = EmailMessage(policy=policy.SMTP)
    message["From"] = "Mail fixture <notice@fixture.invalid>"
    message["To"] = ADDRESS
    message["Subject"] = f"Historical review {marker}"
    message["Message-ID"] = f"<{marker}@fixture.invalid>"
    message.set_content("Stored test message for the mailbox administrator.")
    raw = message.as_bytes()
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(ADDRESS, password)
        if imap.append("INBOX", None, None, raw)[0] != "OK" or read_delivery(imap, message["Message-ID"]) != raw:
            raise RuntimeError("the historical review fixture did not reach Inbox")
        after = preview()
        rule = "reserved-sender-domain"
        if (after["threads_walked"] != before["threads_walked"] + 1
                or after["by_reason"].get(rule, 0) != before["by_reason"].get(rule, 0) + 1):
            raise RuntimeError("the installed fraud rules missed the reserved sender domain")
        if read_delivery(imap, message["Message-ID"]) != raw:
            raise RuntimeError("the fraud preview changed the stored message")
    print("Historical fraud preview identified the added message and preserved its Inbox copy.", flush=True)


def pg_schema_version(stack):
    result = stack.compose("exec", "-T", "postgres", "psql", "-XAt", "-v", "ON_ERROR_STOP=1",
                           "-U", "mailrs", "-d", "mailrs", "-c", "SELECT max(version) FROM schema_version",
                           capture_output=True, text=True)
    version = int(result.stdout.strip())
    print(f"SQL core {stack.env['MAILRS_PG_CORE_IMAGE']} opened schema {version}.", flush=True)
    return version


def seed_pg_inventory(stack, tls):
    password = secrets.token_urlsafe(32)
    run([sys.executable, stack.install / "create-mailbox.py", PG_INVENTORY_ADDRESS],
        env=stack.env, start_new_session=True, text=True, capture_output=True,
        input=f"{password}\n{password}\n")
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(PG_INVENTORY_ADDRESS, password)
        status, count = imap.select("Drafts", readonly=True)
        if status != "OK" or count != [b"0"]:
            raise RuntimeError("the second inventory account needs an empty Drafts folder")
        if imap.append("INBOX", r"(\Flagged)", None, saved_message())[0] != "OK":
            raise RuntimeError("could not seed the flagged message in the second inventory account")


BACKLOG_MARKERS = {0: "copperquartzfolio", 31: "bluecedarfolio"}


def backlog_document(word):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as doc:
        doc.writestr("[Content_Types].xml",
                     '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
                     '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
                     '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>')
        doc.writestr("_rels/.rels",
                     '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                     '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>')
        doc.writestr("word/document.xml",
                     '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
                     f'<w:body><w:p><w:r><w:t>{word}</w:t></w:r></w:p></w:body></w:document>')
    return out.getvalue()


def check_pg_backlog_restart(stack, password, token, tls):
    def call(query):
        result = stack.compose("exec", "-T", "core", "sh", "-ec",
                               'curl -fsS -X POST -H "Authorization: Bearer $MAILRS_CORE_API_SECRET" "$1"',
                               "backlog", "http://127.0.0.1:3301/v1/admin/maintenance:backfill-attachment-text?" + query,
                               capture_output=True, text=True)
        return json.loads(result.stdout)

    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(ADDRESS, password)
        for n in range(32):
            msg = EmailMessage(policy=policy.SMTP)
            msg["From"] = msg["To"] = ADDRESS
            msg["Message-ID"] = f"<backlog-{n}@example.test>"
            msg["Subject"] = f"Attachment inventory {n}"
            msg.set_content("Saved before restarting the indexing service.")
            if n in BACKLOG_MARKERS:
                msg.add_attachment(backlog_document(BACKLOG_MARKERS[n]), maintype="application",
                                   subtype="vnd.openxmlformats-officedocument.wordprocessingml.document",
                                   filename="inventory.docx")
            if imap.append("INBOX", None, None, msg.as_bytes())[0] != "OK":
                raise RuntimeError("could not seed the restart inventory")
    expected = call("select=text&limit=1000")
    if not expected["done"] or expected["messages_walked"] < 32:
        raise RuntimeError("dry run did not cover the restart inventory")
    started = call("select=text&dry_run=false")
    def wait_for(condition):
        deadline = time.monotonic() + 120
        while time.monotonic() < deadline:
            progress = call("select=status")
            if condition(progress):
                return progress
            if progress["state"] != "running":
                raise RuntimeError(f"unexpected attachment backfill state: {progress}")
            time.sleep(0.25)
        raise RuntimeError("attachment backfill timed out")
    first = wait_for(lambda p: p["messages_walked"] > 0 and p["state"] == "running")
    stack.compose("stop", "--timeout", "0", "core")
    stack.start()
    finished = wait_for(lambda p: p["state"] == "done")
    if (finished["started_at"] != started["started_at"] or
            finished["messages_walked"] != expected["messages_walked"] or
            finished["messages_walked"] <= first["messages_walked"]):
        raise RuntimeError("restarting the SQL core lost or repeated the attachment inventory")
    verify_backlog_search(stack, token)
    print("The restarted SQL core resumed its attachment backfill and counted every copy once.", flush=True)


def verify_backlog_search(stack, token):
    api = f"http://127.0.0.1:{stack.port('web', 3100)}/api/conversations/search?folder=inbox&q="
    for n, word in BACKLOG_MARKERS.items():
        request = Request(api + word, headers={"Authorization": f"Bearer {token}"})
        with urlopen(request, timeout=10) as response:
            subjects = [hit["subject"] for hit in json.load(response)]
        if subjects != [f"Attachment inventory {n}"]:
            raise RuntimeError(f"attachment-only search returned {subjects!r} for message {n}")
    print("Both documents can be found by a word present only inside their attachments.", flush=True)


def verify_pg_dump(stack):
    cli = ["exec", "-T", "postgres"]
    query = ("SELECT row_to_json(entry) FROM (SELECT b.user_address, b.name, b.uidvalidity, "
             "b.uidnext, b.highest_modseq, m.uid, m.maildir_id, m.flags, m.modseq, m.message_id, m.subject "
             "FROM mailboxes b LEFT JOIN messages m ON b.id=m.mailbox_id "
             "ORDER BY b.user_address, b.name, m.uid, m.id) AS entry")
    def inventory(database):
        result = stack.compose(*cli, "psql", "-XAt", "-v", "ON_ERROR_STOP=1", "-U", "mailrs",
                               "-d", database, "-c", query, capture_output=True, text=True)
        return [json.loads(line) for line in result.stdout.split("\n") if line]
    original = inventory("mailrs")
    subjects = {row["subject"] for row in original if row["user_address"] == ADDRESS}
    if not {"Delivery check", "Restore check"}.issubset(subjects):
        raise RuntimeError("live PostgreSQL inventory lacks the SMTP or attachment fixture")
    second = [row for row in original if row["user_address"] == PG_INVENTORY_ADDRESS]
    if not any(row["name"] == "Drafts" and row["uid"] is None for row in second):
        raise RuntimeError("cold restore lost the second account's empty Drafts folder")
    if not any(row["name"] == "INBOX" and row["subject"] == "Restore check" and row["flags"] & 4
               and row["maildir_id"] for row in second):
        raise RuntimeError("cold restore lost the second account's flagged message or Maildir reference")
    with tempfile.TemporaryFile() as dump:
        stack.compose(*cli, "pg_dump", "-U", "mailrs", "-Fc", "mailrs", stdout=dump)
        stack.compose(*cli, "createdb", "-U", "mailrs", "--template=template0", "recovery_check")
        dump.seek(0)
        try:
            stack.compose(*cli, "pg_restore", "--single-transaction", "-U", "mailrs", "-d", "recovery_check", stdin=dump)
            if inventory("recovery_check") != original:
                raise RuntimeError("pg_restore changed the mailbox message inventory")
        finally:
            stack.compose(*cli, "dropdb", "-U", "mailrs", "recovery_check")
    print("Logical PostgreSQL restore preserved the mailbox and message inventory across all accounts, including UID validity, flags and Maildir references.", flush=True)


def verify_release_storage(stack):
    release_check = [sys.executable, ROOT / "deploy/self-host/check-release.py", "--check-installed-backend", "--check-installed-volumes"]
    checker = [*release_check, "--running"]
    run(checker, cwd=stack.install, env=stack.env)
    storage = "postgres" if stack.env.get("MAILRS_PG_CORE_IMAGE") else "kevy"
    # A changed Compose selection must be caught before printing upgrade settings.
    other_core = "mailrs-fastcore" if storage == "postgres" else "mailrs-pg-core"
    override = stack.install / "different-backend.yml"
    override.write_text(f"services:\n  core:\n    entrypoint: [{other_core}]\n")
    changed = dict(stack.env, COMPOSE_FILE=stack.env["COMPOSE_FILE"] + os.pathsep + override.name)
    result = subprocess.run([*release_check, "--show-settings"], cwd=stack.install, env=changed,
                            capture_output=True, text=True)
    if result.returncode == 0 or f"Compose selects {other_core}" not in result.stderr or result.stdout:
        raise RuntimeError("upgrade check did not refuse the changed mailbox backend")
    for source in (["mailbox", "shared", "pg-data"] if storage == "postgres" else ["mailbox", "shared"]):
        changed_name = f"{stack.project}-{source}-replacement"
        override.write_text(f"volumes:\n  {source}:\n    name: {changed_name}\n")
        result = subprocess.run([*release_check, "--show-settings"], cwd=stack.install, env=changed,
                                capture_output=True, text=True)
        if result.returncode == 0 or f"Compose selects {changed_name}" not in result.stderr or result.stdout:
            raise RuntimeError(f"upgrade check did not identify a replaced {source} volume")
    override.write_text("""services:
  kevy:
    volumes:
      - type: volume
        source: shared
        target: /data
        volume: {subpath: other}
""")
    result = subprocess.run([*release_check, "--show-settings"], cwd=stack.install, env=changed,
                            capture_output=True, text=True)
    if result.returncode == 0 or "Compose selects subpath other" not in result.stderr or result.stdout:
        raise RuntimeError("upgrade check missed the changed shared volume subdirectory")
    # Same image and entrypoint, but the running web service still uses the old settings.
    override.write_text("services:\n  web:\n    environment:\n      MAILRS_COMPOSE_DRIFT_TEST: changed\n")
    result = subprocess.run(checker, cwd=stack.install, env=changed, capture_output=True, text=True)
    if result.returncode == 0 or "web: running configuration differs from Compose" not in result.stderr:
        raise RuntimeError(f"release check missed unapplied web settings: {result.stderr}")
    stack.compose("stop", storage)
    try:
        result = subprocess.run(checker, cwd=stack.install, env=stack.env, capture_output=True, text=True)
        if result.returncode == 0 or f"{storage}:" not in result.stderr or "has status exited" not in result.stderr:
            raise RuntimeError(f"release check did not identify the stopped {storage} container: {result.stderr}")
    finally:
        stack.start()
    run(checker, cwd=stack.install, env=stack.env)
    print(f"Release check detected the stopped {storage} service and verified its recovery.", flush=True)


def verify_backend_health(stack):
    base = f"http://127.0.0.1:{stack.port('web', 3100)}"
    postgres = bool(stack.env.get("MAILRS_PG_CORE_IMAGE"))

    def verify(ready, pg):
        with urlopen(base + "/api/health", timeout=10) as response:
            health = json.load(response)
        expected = ("healthy" if ready else "degraded", ready, True, pg)
        observed = tuple(health[key] for key in ("status", "ok", "kevy", "pg"))
        if observed != expected:
            raise RuntimeError(f"mailbox backend health {observed}, expected {expected}")
        try:
            with urlopen(base + "/api/readiness", timeout=10) as response:
                status = response.status
        except HTTPError as error:
            status = error.code
        if status != (200 if ready else 503):
            raise RuntimeError(f"readiness returned {status} with ready={ready}")

    verify(True, True if postgres else None)
    for service in (["postgres", "core"] if postgres else ["core"]):
        stack.compose("stop", service)
        try:
            verify(False, False if service == "postgres" else None)
        finally:
            stack.start()
        verify(True, True if postgres else None)
    print("Verified mailbox backend health, dependency failure and recovery.", flush=True)


def verify_release_build(stack, expected_commit, ops_token, release_version=None):
    version = release_version or stack.env["MAILRS_VERSION"].split("@", 1)[0]
    response = stack.compose("exec", "-T", "core", "curl", "-fsS", "--config", "-",
                             "http://127.0.0.1:3301/v1/ops/status",
                             input=f'header = "Authorization: Bearer {ops_token}"\n',
                             capture_output=True, text=True)
    build = json.loads(response.stdout)["build"]
    if (build["version"], build["commit"]) != (version, expected_commit):
        raise RuntimeError(f"core reports {build['version']} at {build['commit']}, expected {version} at {expected_commit}")
    with urlopen(f"http://127.0.0.1:{stack.port('web', 3100)}/api/health", timeout=10) as response:
        health = json.load(response)
    web_version, web_commit = health["version"], health.get("commit")
    if (web_version, web_commit) != (version, expected_commit):
        raise RuntimeError(f"web service reports {web_version} at {web_commit}, expected {version} at {expected_commit}")
    print(f"Running web and core both report release {version} at {expected_commit}.", flush=True)


def verify_image(stack):
    version = stack.env["MAILRS_VERSION"]
    expected = run(["docker", "image", "inspect", f"ghcr.io/goliajp/mailrs:{version}",
                    "--format", "{{.Id}}"], capture_output=True, text=True).stdout.strip()
    services = {"core", "web", "receiver", "sender", "fetch", "kevy"}
    pg_core_image = stack.env.get("MAILRS_PG_CORE_IMAGE")
    expected_core = expected
    if pg_core_image:
        services.add("postgres")
        expected_core = run(["docker", "image", "inspect", pg_core_image, "--format", "{{.Id}}"],
                            capture_output=True, text=True).stdout.strip()
    ids = stack.compose("ps", "-q", *sorted(services), capture_output=True, text=True).stdout.split()
    if len(ids) != len(services):
        raise RuntimeError(f"expected {len(services)} running services, found {len(ids)} containers")
    containers = json.loads(run(["docker", "inspect", *ids], capture_output=True, text=True).stdout)
    healthy = set()
    for container in containers:
        service = container["Config"]["Labels"]["com.docker.compose.service"]
        if service not in {"kevy", "postgres"} and container["Image"] != (expected_core if service == "core" else expected):
            raise RuntimeError(f"{service} is not running image {version}")
        health = container["State"].get("Health", {}).get("Status")
        if health != "healthy":
            raise RuntimeError(f"{service} failed its readiness check: {health or 'no healthcheck'}")
        healthy.add(service)
    if healthy != services:
        raise RuntimeError(f"services missing after startup: {sorted(services - healthy)}")
    print(f"Verified {len(services)} healthy services and the expected Mailrs image IDs.", flush=True)


def check_admin_setup(stack, reader_token, tls, check_browser):
    setup = [sys.executable, stack.install / "setup-admin.py"]
    def running_services():
        ids = stack.compose("ps", "-q", "core", "receiver", "web", capture_output=True, text=True).stdout.split()
        if len(ids) != 3:
            raise RuntimeError("expected core, receiver and web to be running")
        return sorted(run(["docker", "inspect", "--format", "{{.Id}} {{.State.StartedAt}}", *ids],
                          env=stack.env, capture_output=True, text=True).stdout.splitlines())

    before = running_services()
    unknown = subprocess.run([*setup, "uncreated+admin@example.test"], env=stack.env, capture_output=True, text=True)
    if not unknown.returncode or "Mailbox not found" not in unknown.stderr or running_services() != before:
        raise RuntimeError("administrator setup must refuse a missing mailbox before stopping services")
    print("Unknown administrator address refused; core, receiver and web stayed up.", flush=True)
    password = secrets.token_urlsafe(32)
    run([sys.executable, stack.install / "create-mailbox.py", ADMIN_ADDRESS, "--name", "Administrator"],
        env=stack.env, start_new_session=True, text=True, input=f"{password}\n{password}\n")
    command = ("run", "--rm", "--no-deps", "-T", "--entrypoint", "mailrs-bootstrap-admin", "core")
    if stack.env.get("MAILRS_PG_CORE_IMAGE"):
        stack.compose("stop", "web", "receiver", "core")
        with ThreadPoolExecutor(max_workers=2) as workers:
            attempts = [workers.submit(stack.compose, *command, ADMIN_ADDRESS) for _ in range(2)]
            for attempt in attempts:
                attempt.result()
        stack.start()
    run([*setup, ADMIN_ADDRESS], env=stack.env)
    run([*setup, ADMIN_ADDRESS], env=stack.env)
    refused = subprocess.run([*setup, ADDRESS], env=stack.env, capture_output=True, text=True)
    if not refused.returncode or "already has an administrator" not in refused.stderr:
        raise RuntimeError(f"unexpected result setting up a second administrator: {refused.stderr.strip()}")
    roles = {"core", "receiver", "web"}
    active = stack.compose("ps", "--services", "--status", "running", *sorted(roles), capture_output=True, text=True)
    missing = roles.difference(active.stdout.splitlines())
    if missing:
        raise RuntimeError(f"services missing after refusing a second administrator: {', '.join(sorted(missing))}\n"
                           f"{refused.stderr.strip()}")
    admin_token = stack.login(password, ADMIN_ADDRESS)
    if check_browser:
        if running_major(stack) == 3:
            read_installation_audit(stack, admin_token, limit=1)
        browser_check(stack, "self-host-smtp-monitor.mjs",
                      dict(address=ADMIN_ADDRESS, password=password, adminSession=stack.audit_session,
                           smtp=stack.port("receiver", 25)))
    member_password, original, revoked_member_token = create_member(stack, admin_token, password, tls, check_browser)
    check_paused_mail(stack, admin_token, reader_token, member_password, tls, password if check_browser else None)
    return admin_token, member_password, original, revoked_member_token, password


def create_member(stack, admin_token, admin_password, tls, check_browser):
    password = secrets.token_urlsafe(32) + "aA1!"
    base = f"http://127.0.0.1:{stack.port('web', 3100)}/api"
    headers = {"Authorization": f"Bearer {admin_token}", "Content-Type": "application/json"}
    if running_major(stack) == 3:
        create_headers, _ = installation_headers(stack, admin_token, base.removesuffix("/api"))
    else:
        create_headers = headers
    with urlopen(Request(base + "/auth/confirm", json.dumps({"password": admin_password}).encode(), headers), timeout=10):
        pass
    payload = {"address": MEMBER_ADDRESS, "display_name": "Member", "password": password}
    with urlopen(Request(base + "/admin/accounts", json.dumps(payload).encode(), create_headers), timeout=10):
        pass
    original = deliver_from_peer(stack, password, tls, MEMBER_MESSAGE_ID, MEMBER_ADDRESS)
    password, revoked_token = check_code_recovery(stack, base, create_headers, headers, password)
    return check_email_recovery(stack, base, password, check_browser), original, revoked_token


def verify_admin_access(stack, reader_token, admin_token, revoked_member_token):

    def get(path, token):
        url = f"http://127.0.0.1:{stack.port('web', 3100)}{path}"
        with urlopen(Request(url, headers={"Authorization": f"Bearer {token}"}), timeout=10) as response:
            return json.load(response)

    if not get("/api/auth/me", admin_token)["is_super"] or get("/api/auth/me", reader_token)["is_super"]:
        raise RuntimeError("unexpected administrator status")
    major = running_major(stack)
    audit = read_installation_audit(stack, admin_token, actor="host", action="account.permissions_set")
    if major == 3:
        session = stack.audit_session
        url = f"http://127.0.0.1:{stack.port('web', 3100)}/api/admin/accounts"
        request = Request(url, headers={"Cookie": session["name"] + "=" + session["value"]})
        with urlopen(request, timeout=10) as response:
            directory = json.load(response)
        denied = (admin_token, reader_token)
    else:
        directory = get("/api/admin/accounts", admin_token)
        denied = (reader_token,)
    if ADDRESS not in {row["address"] for row in directory["items"]}:
        raise RuntimeError("the administrator cannot see the account directory")
    for credential in denied:
        try:
            get("/api/admin/accounts", credential)
        except HTTPError as error:
            if error.code != (401 if major == 3 else 403):
                raise
        else:
            raise RuntimeError("mailbox credentials unexpectedly opened the account directory")
    try:
        get("/api/auth/me", revoked_member_token)
    except HTTPError as error:
        if error.code != 401:
            raise
    else:
        raise RuntimeError("the session revoked by password recovery regained access")
    grants = [row for row in audit if row["actor"] == "host"
              and row["action"] == "account.permissions_set" and row["target"] == ADMIN_ADDRESS]
    if len(grants) != 1:
        raise RuntimeError("expected one administrator setup audit entry")
    print("Verified administrator access, ordinary mailbox restrictions and the revoked session.", flush=True)
    return grants[0]


def check_ios_mailbox(stack, password):
    from self_host_browser import https_proxy
    with https_proxy(stack, "localhost") as port:
        env = dict(os.environ, TEST_RUNNER_MAILRS_INSTALL_PASSWORD=password,
                   TEST_RUNNER_MAILRS_INSTALL_ORIGIN=f"https://localhost:{port}",
                   MAILRS_INSTALL_CA=str(stack.install / "ca.pem"))
        run([ROOT / "scripts/ios-build.sh", "self-host"], cwd=ROOT, env=env)
    verify_mobile_submission(stack, "iPhone", ADDRESS)


def check_macos_mailbox(stack, password):
    from self_host_browser import https_proxy
    project = ROOT / "macapp"
    with https_proxy(stack, "localhost") as port, tempfile.TemporaryDirectory() as build:
        env = dict(os.environ, TEST_RUNNER_MAILRS_INSTALL_PASSWORD=password,
                   TEST_RUNNER_MAILRS_INSTALL_ORIGIN=f"https://localhost:{port}",
                   TEST_RUNNER_MAILRS_INSTALL_CA=str(stack.install / "ca.pem"))
        run(["xcodegen", "generate"], cwd=project)
        run(["xcodebuild", "-scheme", "Mailrs", "-destination", "platform=macOS",
             "-derivedDataPath", build, "-parallel-testing-enabled", "NO",
             "-only-testing:MailrsTests/SelfHostedMailTests", "CODE_SIGNING_ALLOWED=NO", "test"],
            cwd=project, env=env)
    verify_mobile_submission(stack, "Mac", ADDRESS)
    # The release app runs on the same host as this loopback-only published port.
    # Its separate HTTPS service test above exercises the installation CA.
    env = dict(os.environ, TEST_RUNNER_MAILRS_INSTALL_PASSWORD=password,
               TEST_RUNNER_MAILRS_MAC_UI_ORIGIN=f"http://127.0.0.1:{stack.port('web', 3100)}")
    run(["bash", ROOT / "scripts/mac-build.sh", "self-host"], cwd=ROOT, env=env)
    verify_mobile_submission(stack, "MailrsMac", ADDRESS)


def check_android_mailbox(stack, password):
    from self_host_browser import https_proxy
    with https_proxy(stack, "localhost") as port:
        env = dict(os.environ, MAILRS_ANDROID_TEST_CA=str(stack.install / "ca.pem"),
                   MAILRS_ANDROID_HTTPS_PORT=str(port))
        prefix = "ORG_GRADLE_PROJECT_android.testInstrumentationRunnerArguments."
        env[prefix + "mailrsInstallURL"] = f"https://localhost:{port}"
        env[prefix + "mailrsInstallPassword"] = password
        run([ROOT / "scripts/android-build.sh", "test", "jp.golia.mailrs.SelfHostedMailTest"], cwd=ROOT, env=env)
    verify_mobile_submission(stack, "Android", ADDRESS)


def verify_public_ports(stack, tls, check_pop3=False):
    probe = runpy.run_path(str(ROOT / "deploy/self-host/check-mail-ports.py"))
    expected = probe["certificate_fingerprint"](stack.install / "certs/fullchain.pem")
    hostname = stack.env["MAILRS_HOSTNAME"]
    for port in probe["mail_ports"](check_pop3):
        mapped = stack.port("core" if port in (993, 995) else "receiver", port)
        check = probe["check"]
        check(hostname, "127.0.0.1", port, tls, connect_port=mapped, expected=expected)
        try:
            check(hostname, "127.0.0.1", port, tls, connect_port=mapped, expected="0" * 64)
        except probe["CertificateMismatch"]:
            pass
        else:
            raise RuntimeError(f"port {port} accepted the wrong certificate fingerprint")
        try:
            check("different.example.test", "127.0.0.1", port, tls, connect_port=mapped)
        except ssl.SSLCertVerificationError:
            continue
        raise RuntimeError(f"port {port} accepted a certificate with the wrong hostname")
    print("Verified the selected mail ports and rejected a mismatched hostname on each.", flush=True)


def check_maildir_scan_recovery(stack, password, tls, delivered):
    local, domain = ADDRESS.split("@")
    folder = f"/data/maildir/{domain}/{local}/cur"
    saved = folder + "-unavailable"
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(ADDRESS, password)
        if read_delivery(imap) != delivered:
            raise RuntimeError("could not verify the message before the Maildir outage")
        stack.compose("exec", "-T", "core", "mv", folder, saved)
        try:
            status, _ = imap.select("INBOX", readonly=True)
            if status != "NO":
                raise RuntimeError(f"opening the partially readable inbox returned {status}")
        finally:
            stack.compose("exec", "-T", "core", "mv", saved, folder)
        if read_delivery(imap) != delivered:
            raise RuntimeError("the original message could not be read after Maildir recovery")
    print("IMAPS refused a partially readable inbox and returned the original message after recovery.", flush=True)


def check_duplicate_mailbox(stack, password, tls, delivered):
    replacement = secrets.token_urlsafe(32)
    result = subprocess.run(
        [sys.executable, stack.install / "create-mailbox.py", ADDRESS, "--name", "Replacement"],
        env=stack.env, start_new_session=True, text=True, capture_output=True,
        input=f"{replacement}\n{replacement}\n",
    )
    if result.returncode == 0 or "already in use or awaiting deletion" not in result.stderr:
        raise RuntimeError("creating an existing mailbox did not report an address conflict")
    stack.login(password)
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(ADDRESS, password)
        if read_delivery(imap) != delivered:
            raise RuntimeError("the saved message changed after a duplicate mailbox request")


def check_restored_signing_key(restored, backup, password, tls):
    # Rehearse a second operator's recovery using their own deployment files,
    # Compose project and fresh volumes. Keep the original-key recovery intact.
    destination = backup.parent / "rotation"
    destination.mkdir()
    shutil.copy2(restored.install.parent / "kevy.toml", destination / "kevy.toml")
    install = shutil.copytree(restored.install, destination / "self-host")
    stack = Stack(install, restored.env)
    stack.env["COMPOSE_FILE"] = restored.env["COMPOSE_FILE"]
    key = install / "dkim/mail.key"
    mode = key.stat().st_mode
    key.unlink()
    run(["openssl", "genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048", "-out", key],
        stderr=subprocess.PIPE)
    key.chmod(mode)
    record = install / "published-dkim.txt"
    published = subprocess.check_output([sys.executable, install / "check-dkim.py", "example.test", "--print-record"])
    if published.strip() == record.read_bytes().strip():
        raise RuntimeError("replacement DKIM key produced the original DNS record")
    record.write_bytes(published)
    try:
        stack.compose("create", "--pull", "never")
        replacement = key.read_bytes()
        try:
            run(["openssl", "genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:1024", "-out", key],
                stderr=subprocess.PIPE)
            for operation in ("preflight", "restore"):
                volume_backup(stack, operation, backup, allow_rotation=True, expected_error="this key has 1024 bits")
        finally:
            key.write_bytes(replacement)
        for operation in ("preflight", "restore"):
            volume_backup(stack, operation, backup, expected_error="DKIM signing key differs")
        for operation in ("preflight", "restore"):
            volume_backup(stack, operation, backup, allow_rotation=True, expected_domain="example.test")
        stack.start()
        send_reply(stack, password, tls, DELIVERY_ID)
        print("Peer verified a new message against the replacement signing key after recovery.", flush=True)
    except Exception:
        stack.report_failure()
        raise
    finally:
        stack.remove()


def issue_older_mailbox_credentials(stack, token, password):
    request = self_host_service_consent.request
    mailbox = self_host_service_consent.bearer(token)
    request(stack, "/api/auth/confirm", mailbox, "POST", {"password": password})
    agent = request(stack, "/api/agent/keys", mailbox, "POST",
                    {"name": "Upgrade rehearsal reader", "scopes": ["mail:read"]})["secret"]
    device = request(stack, "/api/auth/app-passwords", mailbox, "POST",
                     {"name": "Upgrade rehearsal device"})["password"]
    return agent, device


def verify_older_mailbox_credentials(stack, tls, credentials):
    agent, device = credentials
    request = self_host_service_consent.request
    headers = self_host_service_consent.bearer(agent)
    if not isinstance(request(stack, "/api/conversations", headers), list):
        raise RuntimeError("Existing scoped agent key could not read its conversation directory")
    try:
        request(stack, "/api/admin/domains", headers)
    except HTTPError as error:
        if error.code not in (401, 403):
            raise
    else:
        raise RuntimeError("A mailbox read key was accepted for an installation operation")
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(ADDRESS, device)
        if imap.select("INBOX", readonly=True)[0] != "OK":
            raise RuntimeError("Existing application password could not open the IMAP inbox")
    with smtplib.SMTP_SSL("localhost", stack.port("receiver", 465), context=tls, timeout=10) as smtp:
        smtp.ehlo()
        smtp.auth("PLAIN", lambda challenge=None: f"\0{ADDRESS}\0{device}")
    print("Existing mailbox read key and IMAP/SMTP application password accepted; admin access denied.", flush=True)


def installation_identity(stack):
    status = run([sys.executable, stack.install / "setup-admin.py", "--status"],
                 env=stack.env, capture_output=True, text=True)
    return json.loads(status.stdout)["installation"]


def check_empty_installation_management(stack):
    def assert_empty():
        response = stack.compose("exec", "-T", "core", "sh", "-ec",
                                 'printf "Authorization: Bearer %s\\n" "$MAILRS_CORE_API_SECRET" | '
                                 'curl -fsS --max-time 20 -H @- http://localhost:3301/v1/admin/accounts',
                                 capture_output=True, text=True)
        if json.loads(response.stdout)["items"] != []:
            raise RuntimeError("Expected an empty mailbox directory during management initialization")

    assert_empty()
    if installation_identity(stack) is not None:
        raise RuntimeError("Fresh installation already has an installation identity")
    username = "installation.operator"
    setup = [sys.executable, stack.install / "setup-admin.py"]
    with tempfile.TemporaryDirectory(dir=stack.install) as private:
        def enroll(action, operator):
            grant = Path(private) / action
            run([*setup, action, operator, "--enrollment-file", grant], env=stack.env)
            if grant.stat().st_mode & 0o077:
                raise RuntimeError("Enrollment grant accessible outside its owner")
            return grant.read_text().strip()

        def verify(operator, grant, directory):
            result = browser_check(stack, "self-host-management.mjs",
                                   dict(username=operator, grant=grant, directory=directory, exerciseMailbox=True),
                                   stdout=subprocess.PIPE)
            return json.loads(result.stdout)["id"]

        founder_id = verify(username, enroll("--username", username), [username])
        stack.compose("stop", "web", "receiver", "core")
        try:
            identity = installation_identity(stack)
            if identity["founding_admin_id"] != founder_id or identity["founding_username"] != username:
                raise RuntimeError("Offline host status disagrees with the enrolled administrator")
            replacement = enroll("--recover", username)
        finally:
            stack.start()
        if verify(username, replacement, [username]) != founder_id:
            raise RuntimeError("Host recovery changed the founding administrator identity")
        second = "second.operator"
        original = enroll("--add-instance-admin", second)
        renewed = enroll("--reissue", second)
        rejected = stack.compose("exec", "-T", "web", "curl", "--silent", "--show-error", "--max-time", "10",
                                 "--output", "/dev/null", "--write-out", "%{http_code}",
                                 "--header", "Content-Type: application/json",
                                 "--header", "Origin: https://" + stack.env["MAILRS_HOSTNAME"],
                                 "--data-binary", "@-", "http://localhost:3100/api/management/enrollment/start",
                                 input=json.dumps({"username": second, "grant": original}), capture_output=True, text=True)
        if rejected.stdout != "403":
            raise RuntimeError("Superseded administrator enrollment grant returned HTTP " + rejected.stdout)
        second_id = verify(second, renewed, [username, second])
        if second_id == founder_id:
            raise RuntimeError("Independent administrators share an identity")
        stack.compose("run", "--rm", "--no-deps", "-T", "--entrypoint", "mailrs-bootstrap-admin",
                      "core", "retire-instance-admin", second, second_id)
    assert_empty()
    return identity


def check_owner_kit(stack, identity):
    tool = [sys.executable, stack.install / "recovery-kit.py"]
    def invoke(*args, success=True):
        reply = subprocess.run([*tool, *args], env=stack.env, capture_output=True, text=True)
        if (reply.returncode == 0) != success:
            raise RuntimeError("Unexpected recovery kit result for " + args[0])
        return reply.stdout.strip()

    with tempfile.TemporaryDirectory() as private:
        directory = Path(private)
        def custodian(name, *prepare_args):
            key = directory / (name + ".key")
            run(["age-keygen", "-o", key], capture_output=True)
            recipient = run(["age-keygen", "-y", key], capture_output=True, text=True).stdout.strip()
            path = directory / (name + ".age")
            gen = invoke("prepare", "--file", path, "--recipient", recipient, *prepare_args)
            return ["--file", path, "--identity", key, "--generation", gen]

        first = custodian("first")
        invoke("activate", *first)
        second = custodian("second")
        invoke("activate", *second)
        grant = directory / "grant"
        invoke("redeem", *first, "--number", "1", "--enrollment-file", grant, success=False)
        if grant.exists():
            raise RuntimeError("Retired recovery generation was accepted")
        invoke("redeem", *second, "--number", "1", "--enrollment-file", grant)
        invoke("redeem", *second, "--number", "1", "--enrollment-file", directory / "replay", success=False)
        if grant.stat().st_mode & 0o077 or json.loads(invoke("status"))["remaining"] != 7:
            raise RuntimeError("Incorrect recovery grant mode or consumption count")
        username = identity["founding_username"]
        def console(operator, **options):
            result = browser_check(stack, "self-host-management.mjs", dict(username=operator, **options),
                                   stdout=subprocess.PIPE)
            return json.loads(result.stdout) if result.stdout.strip() else None

        successor = "successor.operator"
        enrollment = directory / "successor-enrollment"
        run([sys.executable, stack.install / "setup-admin.py", "--add-instance-admin", successor,
             "--enrollment-file", enrollment], env=stack.env)
        enrolled = console(successor, grant=enrollment.read_text().strip(), auditQuery={})
        origin = f"http://127.0.0.1:{stack.port('web', 3100)}"
        headers, successor_id = management_headers(stack, enrolled["session"], origin)
        backup_code = enroll_management(origin, headers)
        offer = console(username, grant=grant.read_text().strip(), ownership={"recipient": successor})
        if offer["from"] != identity["founding_admin_id"]:
            raise RuntimeError("Owner kit failed to recover the founding identity")
        transferred = custodian("successor", "--handoff", offer["offer"])
        proof = directory / "acceptance"
        occupied = directory / "existing"
        occupied.write_text("original")
        invoke("stage-handoff", *transferred, "--proof-file", occupied, success=False)
        pending = stack.compose("run", "--rm", "--no-deps", "-T", "--entrypoint",
                                "mailrs-bootstrap-admin", "core", "kit-handoff-status",
                                capture_output=True, text=True)
        if json.loads(pending.stdout)["generation"] is not None or occupied.read_text() != "original":
            raise RuntimeError("An occupied proof path changed the handoff or its file")
        invoke("stage-handoff", *transferred, "--proof-file", proof)
        if proof.stat().st_mode & 0o077 or json.loads(invoke("status"))["owner_id"] != offer["from"]:
            raise RuntimeError("Staging should retain the existing owner and protect the acceptance proof")
        if successor_id != offer["to"]:
            raise RuntimeError("Enrolled authenticator belongs to a different successor")
        console(successor, credential=enrolled["credential"], verificationCode=backup_code,
                ownership={"offer": offer["offer"], "proof": proof.read_text().strip()})
        status = json.loads(invoke("status"))
        if status["owner_id"] != offer["to"] or status["username"] != successor or status["remaining"] != 7:
            raise RuntimeError("Accepted transfer failed to activate the successor kit")
        invoke("redeem", *second, "--number", "2", "--enrollment-file", directory / "retired", success=False)
        invoke("redeem", *transferred, "--number", "1", "--enrollment-file", directory / "used", success=False)
        recovered = directory / "successor-recovery"
        invoke("redeem", *transferred, "--number", "2", "--enrollment-file", recovered)
        # Simulate losing both the passkey and second factor. Only the new
        # custodian's encrypted recovery kit can authorize this enrollment.
        if console(successor, grant=recovered.read_text().strip(), directory=[username, successor])["id"] != offer["to"]:
            raise RuntimeError("Recovery did not retain the new owner's administrator ID")
        return offer["to"]


def exercise(stack, restored, backup, upgrade_to, check_admin, check_ios=False, check_android=False, check_browser=False, upgrade_pg_core=None, check_reports=False, check_ranges=False, expected_commit=None, check_tls_renewal=False, check_calendar=False, verify_forwards=False, release_version=None, recovery_messages=0, check_dav_upgrade=False, check_fraud=False, check_subscriptions=False, check_pop3=False, check_custom_folder=False, check_web_mail=False, check_hierarchy=False, check_rename=False, check_delete=False, check_drafts=False, check_invites=False, check_cold_index=False, source_layout=None, pull_target_layout=False, check_management=False, source_commit=None, check_macos=False):
    password = secrets.token_urlsafe(32)
    tls = ssl.create_default_context(cafile=str(stack.install / "ca.pem"))
    if expected_commit or source_commit:
        ops_token = secrets.token_hex(32)
        # Only the disposable test core receives the verifier.
        override = stack.install / "build-check.yml"
        digest = hashlib.sha256(ops_token.encode()).hexdigest()
        override.write_text(f'services:\n  core:\n    environment:\n      MAILRS_OPS_TOKEN_SHA256: "{digest}"\n')
        stack.env["COMPOSE_FILE"] += ":build-check.yml"
        if source_commit:
            restored.env["COMPOSE_FILE"] += ":build-check.yml"
    if verify_forwards and not upgrade_to:
        # Exercise the alternative mounted-key setting through signing and recovery.
        override = stack.install / "signing.yml"
        override.write_text("services:\n  sender:\n    environment:\n"
                            "      MAILRS_DKIM_PRIVATE_KEY: !reset null\n"
                            "      MAILRS_DKIM_PRIVATE_KEY_PEM_FILE: /dkim/mail.key\n")
        for project in (stack, restored):
            project.env["COMPOSE_FILE"] += ":signing.yml"
    stack.start()
    identity = check_empty_installation_management(stack) if check_management else None
    expected_owner = check_owner_kit(stack, identity) if identity is not None else None
    verify_public_ports(stack, tls, check_pop3)
    verify_image(stack)
    if (stack.install / "release-images.txt").is_file():
        verify_release_storage(stack)
    if expected_commit and not upgrade_to:
        verify_release_build(stack, expected_commit, ops_token, release_version)
        check_app_password(stack, tls, require_live_revocation=running_major(stack) == 3)
    if source_commit:
        verify_release_build(stack, source_commit, ops_token)
    initial_schema = pg_schema_version(stack) if upgrade_pg_core else None
    pg_core_was_root = upgrade_pg_core and stack.compose(
        "exec", "-T", "core", "id", "-u", capture_output=True, text=True,
    ).stdout.strip() == "0"
    message = saved_message()
    volume_backup(stack, "backup", backup, expected_error="stop all containers")
    create_mailbox = [sys.executable, stack.install / "create-mailbox.py"]
    prompt = dict(env=stack.env, start_new_session=True, text=True, input=f"{password}\n{password}\n")
    wrong_domain = subprocess.run([*create_mailbox, "reader@other.example"], capture_output=True, **prompt)
    if wrong_domain.returncode == 0 or "not served by this installation" not in wrong_domain.stderr:
        raise RuntimeError("mailbox setup did not reject the unserved email domain")
    local, domain = ADDRESS.rsplit("@", 1)
    run([*create_mailbox, f"{local}@{domain.upper()}", "--name", "Reader"], **prompt)
    token = stack.login(password)
    rollback_session = None
    if source_layout and check_admin and upgrade_to and upgrade_to.startswith("3."):
        # A second session survives the backup; only this session will be withdrawn on v3.
        rollback_session = stack.login(password)
    service_consent = None
    if check_management:
        origin = f"http://127.0.0.1:{stack.port('web', 3100)}"
        headers, _ = installation_headers(stack, token, origin)
        service_consent = self_host_service_consent.before_backup(stack, headers, token, password)
    saved_draft = create_web_draft(stack, token) if check_drafts else None
    if saved_draft and not upgrade_to:
        edit_native_draft(stack, token, *saved_draft)
    if expected_commit and not upgrade_to:
        verify_standard_folders(stack, ADDRESS, password, tls)
        verify_international_folder(stack, password, token, tls)
    if not upgrade_to:
        verify_client_settings(stack, ADDRESS, password, tls)
    saved_dav = check_dav(stack, ADDRESS, password) if check_dav_upgrade or (check_calendar and not upgrade_to) else None
    if check_tls_renewal and not upgrade_to:
        check_renewal(stack, tls, ADDRESS, password, check_pop3)
    if check_admin:
        admin_token, member_password, member_message, revoked_member_token, admin_password = check_admin_setup(stack, token, tls, check_browser)
        grant = verify_admin_access(stack, token, admin_token, revoked_member_token)
        if running_major(stack) == 3:
            check_receive_only_alias(stack, admin_token, admin_password, member_password, tls, check_pop3)
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(ADDRESS, password)
        if imap.append("INBOX", None, None, message)[0] != "OK":
            raise RuntimeError("message was not saved")
    if check_reports and not upgrade_to:
        check_spoof_report(stack, password, tls)
    if check_fraud and not upgrade_to:
        check_fraud_preview(stack, password, tls)
    check_mbox_import(stack, ADDRESS, password, token, tls)
    delivered = deliver_from_peer(stack, password, tls, DELIVERY_ID)
    pop_id = pop3_delivery_id(stack, password, tls, delivered) if check_pop3 else None
    if expected_commit and not upgrade_to:
        verify_backend_health(stack)
        verify_dashboard_storage(stack, token)
        verify_mailbox(stack, password, token, tls, message, delivered)
        if stack.env.get("MAILRS_PG_CORE_IMAGE"):
            check_pg_backlog_restart(stack, password, token, tls)
        else:
            check_maildir_scan_recovery(stack, password, tls, delivered)
    if not upgrade_to:
        check_duplicate_mailbox(stack, password, tls, delivered)
    send_reply(stack, password, tls, DELIVERY_ID)
    if verify_forwards and not upgrade_to:
        check_forwarding(stack, token, password, lambda mid: deliver_from_peer(stack, password, tls, mid, subject="Forwarding check"))
    if check_ranges and not upgrade_to:
        check_imap_ranges(stack, password, tls)
    if check_subscriptions:
        change_subscription(stack, ADDRESS, password, tls, "Trash", subscribe=False)
    if check_ios:
        check_ios_mailbox(stack, password)
    if check_macos:
        check_macos_mailbox(stack, password)
    if check_android:
        check_android_mailbox(stack, password)
    samples = []
    sample = None
    dotted_sample = None
    reused_sample = None
    if recovery_messages or check_custom_folder or check_hierarchy:
        sample_address = "restore-sample@" + stack.env["MAILRS_DOMAIN"]
        sample_password = secrets.token_urlsafe(32)
        run([sys.executable, stack.install / "create-mailbox.py", sample_address],
            env=stack.env, start_new_session=True, text=True, capture_output=True,
            input=f"{sample_password}\n{sample_password}\n")
        sample_folder = recovery_sample.CUSTOM_FOLDER if check_custom_folder else "INBOX"
        if check_hierarchy:
            dotted_sample = recovery_sample.seed(stack, sample_address, sample_password, tls, 1,
                                                folder='"Project mail.Receipts"')
            sample_folder = '"Project mail/Receipts"'
        sample = recovery_sample.seed(stack, sample_address, sample_password, tls, recovery_messages or 4,
                                      folder=sample_folder)
        if check_rename:
            old_folder = sample.folder
            sample = recovery_sample.rename_parent(stack, sample_address, sample_password, tls, sample)
            reused_sample = recovery_sample.seed(stack, sample_address, sample_password, tls, 1,
                                                folder=old_folder)
            if reused_sample.uid_validity == sample.uid_validity:
                raise RuntimeError("reusing the renamed folder name retained its old UIDVALIDITY")
        if check_subscriptions and sample.folder != "INBOX":
            change_subscription(stack, sample_address, sample_password, tls, sample.folder, subscribe=False)
        samples = [group for group in (sample, dotted_sample, reused_sample) if group]
        if check_delete:
            recovery_sample.delete_parent(stack, sample_address, sample_password, tls, sample)
        if expected_commit and not upgrade_to:
            verify_sample_dashboard(stack, sample_address, sample_password, samples)
    if stack.env.get("MAILRS_PG_CORE_IMAGE"):
        seed_pg_inventory(stack, tls)
    if check_admin:
        accounts = {ADDRESS: password, MEMBER_ADDRESS: member_password}
        shared_id = f"<{secrets.token_hex(16)}@sender.example.test>"
        letter = EmailMessage(policy=policy.SMTP)
        letter["From"] = "sender@sender.example.test"
        letter["To"] = ", ".join(accounts)
        letter["Message-ID"] = shared_id
        letter["Subject"] = "Shared delivery receipt"
        body = "Both recipients received this rehearsal message."
        letter.set_content(body)
        with smtplib.SMTP("localhost", stack.port("receiver", 25), timeout=30) as peer:
            peer.starttls(context=tls)
            if peer.send_message(letter):
                raise RuntimeError("one or more rehearsal recipients were refused")
        shared_before = shared_delivery_records(stack, accounts, tls, shared_id)
        for address, (_, _, raw) in shared_before.items():
            received = BytesParser(policy=policy.default).parsebytes(raw)
            if received["Message-ID"] != shared_id or received.get_content().rstrip("\r\n") != body:
                raise RuntimeError(f"the source Inbox for {address} returned the wrong shared message")
    image_directory = backup.parent / "recovery-images"
    volume_backup(stack, "save-images", image_directory)
    # Keep an accepted message pending while the source volumes are captured.
    sender_stop_started = time.monotonic()
    stack.compose("stop", "sender")
    sender_stop_seconds = time.monotonic() - sender_stop_started
    print(f"Source sender stopped in {sender_stop_seconds:.2f}s.", flush=True)
    rollback_send = None
    if rollback_session is not None:
        recipient = "sender@sender.example.test"
        queue_body = "Accepted before the snapshot and delivered during the upgrade."
        result = self_host_service_consent.request(stack, "/api/mail/send",
                self_host_service_consent.bearer(token), "POST",
                {"from": ADDRESS, "to": [recipient], "subject": "Rollback queue check", "body": queue_body})
        rollback_send = result["message_id"]
        if not result["success"] or not rollback_send:
            raise RuntimeError("No send receipt was issued for the rollback queue check")
    else:
        queued_reply = submit_reply(stack, password, tls, DELIVERY_ID)
    older_credentials = None
    if source_layout and upgrade_to and upgrade_to.startswith("3.") and running_major(stack) == 2:
        older_credentials = issue_older_mailbox_credentials(stack, token, password)
        verify_older_mailbox_credentials(stack, tls, older_credentials)
    services_stop_started = time.monotonic()
    stack.compose("stop")
    copy_started = time.monotonic()
    services_stop_seconds = copy_started - services_stop_started
    print(f"Remaining source services stopped in {services_stop_seconds:.2f}s.", flush=True)
    volume_backup(stack, "backup", backup, image_directory=image_directory)
    copy_seconds = time.monotonic() - copy_started
    # Rebuild the deployment from its own copy of the installation files.
    # Key rotation and preflight on the destination must leave the source intact.
    recovery_host = backup.parent / "destination"
    recovery_host.mkdir()
    shutil.copy2(stack.install.parent / "kevy.toml", recovery_host / "kevy.toml")
    restored.install = shutil.copytree(stack.install, recovery_host / "self-host")
    restored.audit_credential = stack.audit_credential
    restored.pre_restore_session = stack.audit_session
    # A backup can be checked on a storage host with no Docker or Compose.
    checker = [sys.executable, ROOT / "deploy/self-host/volume-backup.py", "verify", backup,
               "--images", image_directory]
    run([*checker, "--expect-project", stack.project, "--expect-domain", "EXAMPLE.TEST"], cwd=backup, env=dict(os.environ, PATH=""))
    manifest_path = backup / "manifest.json"
    manifest_text = manifest_path.read_text()
    legacy = json.loads(manifest_text)
    del legacy["dkim_public_sha256"], legacy["volume_subpaths"]
    legacy["format"] = 3
    manifest_path.write_text(json.dumps(legacy))
    try:
        run(checker, cwd=backup, env=dict(os.environ, PATH=""))
    finally:
        manifest_path.write_text(manifest_text)
    legacy["format"] = 2 if legacy.pop("backend") == "postgres" else 1
    for service in ("receiver", "sender", "web", "fetch"):
        del legacy["images"][service]
    del legacy["source"], legacy["started_at"], legacy["offline_images"]
    manifest_path.write_text(json.dumps(legacy))
    try:
        run(checker, cwd=backup, env=dict(os.environ, PATH=""))
        volume_backup(stack, "verify", backup, expected_error="expected domain", expected_domain="example.test")
    finally:
        manifest_path.write_text(manifest_text)
    if upgrade_to:
        if source_layout:
            # The recovery directory already contains the original service layout.
            copy_service_layout(ROOT / "deploy/self-host", stack.install, upgrade_pg_core)
        stack.env["MAILRS_VERSION"] = upgrade_to
        if upgrade_pg_core:
            stack.env["MAILRS_PG_CORE_IMAGE"] = upgrade_pg_core
        if pull_target_layout:
            stack.compose("pull")
        if pg_core_was_root:
            target_uid = stack.compose("run", "--rm", "--no-deps", "-T", "--entrypoint", "id",
                                       "core", "-u", capture_output=True, text=True).stdout.strip()
            if target_uid == "10001":
                stack.compose("run", "--rm", "--no-deps", "-T", "--user", "0:0",
                              "--entrypoint", "find", "core", "/data", "-xdev", "-uid", "0",
                              "-exec", "chown", "-h", "10001:10001", "{}", "+")
        stack.start()
        if rollback_send:
            receipt = peer_message(stack, "MessageID", rollback_send.strip("<>"))
            verify_dkim(receipt, stack.install)
            received = BytesParser(policy=policy.default).parsebytes(receipt)
            if ([addr.addr_spec for addr in received["To"].addresses] != [recipient]
                    or received.get_body(preferencelist=("plain",)).get_content().strip() != queue_body):
                raise RuntimeError("The upgrade peer received a different queued message")
        if older_credentials:
            verify_older_mailbox_credentials(stack, tls, older_credentials)
        verify_client_settings(stack, ADDRESS, password, tls)
        if expected_commit:
            verify_backend_health(stack)
            verify_dashboard_storage(stack, token)
        verify_mailbox(stack, password, token, tls, message, delivered)
        if samples:
            if check_subscriptions and sample.folder != "INBOX":
                change_subscription(stack, sample_address, sample_password, tls, sample.folder, subscribe=True)
                print(f"Verified saved subscription and reopened {sample.folder}.", flush=True)
            recovery_sample.verify_mailbox_sample(stack, sample_address, sample_password, tls, samples,
                                                  deleted_parent=check_delete)
            if expected_commit:
                verify_sample_dashboard(stack, sample_address, sample_password, samples)
            print("Upgraded mailbox preserved the pre-upgrade sample.", flush=True)
        if check_admin:
            if verify_admin_access(stack, token, admin_token, revoked_member_token) != grant:
                raise RuntimeError("upgrade changed the original administrator grant audit entry")
            if running_major(stack) == 3:
                check_receive_only_alias(stack, admin_token, admin_password, member_password, tls, check_pop3)
            verify_shared_delivery(stack, accounts, tls, shared_id, shared_before, "upgrade")
        if check_pop3 and pop3_delivery_id(stack, password, tls, delivered) != pop_id:
            raise RuntimeError("upgrade changed the delivered message’s POP3 unique ID")
        check_duplicate_mailbox(stack, password, tls, delivered)
        if expected_commit:
            verify_release_build(stack, expected_commit, ops_token, release_version)
            verify_international_folder(stack, password, token, tls)
            check_app_password(stack, tls, require_live_revocation=running_major(stack) == 3)
        if rollback_session is not None:
            rows = self_host_service_consent.request(stack, "/api/auth/sessions", self_host_service_consent.bearer(rollback_session))
            current, = (row for row in rows if row["current"])
            revoke_session(stack, token, rollback_session, current["id"])
            audit = read_installation_audit(stack, admin_token, actor=ADDRESS, action="auth.session.end")
            event, = (row for row in audit if row["target"] == current["id"])
            revoked_session_id = event["target"]
        if saved_draft:
            verify_draft(stack, token, *saved_draft, WEB_FIELDS)
            edit_native_draft(stack, token, *saved_draft)
            print("Edited the pre-upgrade draft on the new release.", flush=True)
        if check_invites:
            check_invite_reply(stack, password, tls)
        if check_reports:
            check_spoof_report(stack, password, tls)
        if check_fraud:
            check_fraud_preview(stack, password, tls)
        if check_calendar or check_dav_upgrade:
            check_dav(stack, ADDRESS, password, saved=saved_dav, edit=check_dav_upgrade)
        if check_tls_renewal:
            check_renewal(stack, tls, ADDRESS, password, check_pop3)
        if check_ranges:
            check_imap_ranges(stack, password, tls)
        if check_subscriptions:
            change_subscription(stack, ADDRESS, password, tls, "Trash", subscribe=True)
        if initial_schema is not None and pg_schema_version(stack) < initial_schema:
            raise RuntimeError("upgraded core opened an older database schema")
        after_upgrade_id = "<after-upgrade@sender.example.test>"
        deliver_from_peer(stack, password, tls, after_upgrade_id)
        send_reply(stack, password, tls, after_upgrade_id)
        if verify_forwards:
            check_forwarding(stack, token, password, lambda mid: deliver_from_peer(stack, password, tls, mid, subject="Forwarding check"))
        with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=15) as imap:
            imap.login(ADDRESS, password)
            validity, uid, _ = delivery_record(imap, after_upgrade_id)
            if imap.select("INBOX")[0] != "OK" or imap.response("UIDVALIDITY")[1] != [validity]:
                raise RuntimeError("Upgraded Inbox changed before recording rollback flags")
            if imap.uid("STORE", uid, "+FLAGS.SILENT", r"(\Seen \Flagged)")[0] != "OK":
                raise RuntimeError("Cannot mark the post-upgrade delivery read and starred")
            post_upgrade_delivery = find_delivery(imap, after_upgrade_id)
            if post_upgrade_delivery is None or not {br"\seen", br"\flagged"}.issubset(
                    flag.lower() for flag in post_upgrade_delivery.flags):
                raise RuntimeError("Upgraded mailbox lost its new delivery or its flags before rollback")
        print(f"Verified pre-upgrade data and new mail in both directions on {upgrade_to}.", flush=True)
        stack.compose("stop")
    volume_backup(restored, "preflight", backup, expected_domain="example.test", expected_project=stack.project)
    dkim = restored.install / "dkim/mail.key"
    saved_key = dkim.with_suffix(".saved")
    dkim.rename(saved_key)
    try:
        volume_backup(restored, "preflight", backup, expected_error="missing installation file mounted at /dkim/mail.key")
    finally:
        saved_key.rename(dkim)
    tls_key = restored.install / "certs/privkey.pem"
    saved_tls = tls_key.with_suffix(".saved")
    tls_key.rename(saved_tls)
    try:
        shutil.copy(dkim, tls_key)
        volume_backup(restored, "preflight", backup, expected_error="TLS private key does not match")
    finally:
        saved_tls.replace(tls_key)
    hostname = restored.env["MAILRS_HOSTNAME"]
    restored.env["MAILRS_HOSTNAME"] = "wrong.example.test"
    try:
        volume_backup(restored, "preflight", backup, expected_error="TLS certificate cannot be verified for wrong.example.test")
    finally:
        restored.env["MAILRS_HOSTNAME"] = hostname
    installed_version = restored.env["MAILRS_VERSION"]
    restored.env["MAILRS_VERSION"] = "preflight-missing-" + secrets.token_hex(8)
    try:
        volume_backup(restored, "preflight", backup, expected_error=restored.env["MAILRS_VERSION"])
    finally:
        restored.env["MAILRS_VERSION"] = installed_version
    restored.env["MAILRS_DOMAIN"] = "other.test"
    try:
        volume_backup(restored, "preflight", backup, expected_error="destination mail domains")
        restored.compose("create", "--pull", "never")
        volume_backup(restored, "restore", backup, expected_error="destination mail domains", expected_domain="example.test")
    finally:
        restored.env["MAILRS_DOMAIN"] = stack.env["MAILRS_DOMAIN"]
    mapping = image_directory / "image-identities.json"
    original_mapping = mapping.read_bytes()
    try:
        mapping.write_bytes(original_mapping + b" ")
        volume_backup(restored, "load-images", image_directory, expected_error="checksum mismatch")
    finally:
        mapping.write_bytes(original_mapping)
    volume_backup(restored, "load-images", image_directory, override_dir=restored.install)
    if (image_directory / "compose.images.json").exists():
        raise RuntimeError("loading images changed the recovery archive")
    restored.env["COMPOSE_FILE"] += os.pathsep + str(restored.install / "compose.images.json")
    volume_backup(restored, "preflight", backup, expected_domain="example.test")
    restored.compose("create", "--pull", "never")
    check_restored_signing_key(restored, backup, password, tls)
    # No volume can be populated until every archive has passed verification.
    archive_name = "postgres.tar" if stack.env.get("MAILRS_PG_CORE_IMAGE") else "shared.tar"
    archive = backup / archive_name
    size = archive.stat().st_size
    with archive.open("ab") as stream:
        stream.write(b"damaged in transit")
    for operation in ("verify", "restore"):
        volume_backup(restored, operation, backup, expected_error=f"checksum mismatch for {archive_name}")
    with archive.open("r+b") as stream:
        stream.truncate(size)
    volume_backup(restored, "restore", backup, expected_error="expected domain", expected_domain="unrelated.test")
    wrong_image = json.loads(manifest_text)
    wrong_image["images"]["sender"] = "sha256:" + "0" * 64
    manifest_path.write_text(json.dumps(wrong_image))
    try:
        volume_backup(restored, "restore", backup, expected_error="sender image ID differs")
    finally:
        manifest_path.write_text(manifest_text)
    volume_backup(restored, "restore", backup, expected_project=restored.project,
                  expected_error="differs from expected project")
    recovery_started = time.monotonic()
    volume_backup(restored, "restore", backup, expected_domain="example.test", expected_project=stack.project)
    volumes_restored = time.monotonic()
    if rollback_send:
        # Restore access to the queue while its sender is still offline.
        restored.start("web")
        roles = restored.compose("ps", "--services", "--status", "running", capture_output=True, text=True)
        if "sender" in roles.stdout.split():
            raise RuntimeError("Restored sender started before queue reconciliation")
        cancelled = self_host_service_consent.request(restored, "/api/mail/sends/" + quote(rollback_send, safe="")
                + "/cancel", self_host_service_consent.bearer(token), "POST")
        if cancelled != {"jobs_removed": 1, "recipients_cancelled": 1, "already_delivered": 0}:
            raise RuntimeError("Expected to remove exactly the already delivered recipient's queued job")
    restored.start()
    if rollback_session is not None:
        for _ in range(2):
            revoke_session(restored, token, rollback_session, revoked_session_id)
        print("Replayed the post-upgrade session revocation; the old credential is denied on rollback.", flush=True)
    if source_commit:
        verify_release_build(restored, source_commit, ops_token)
    verify_recovered_project(restored)
    backup_draft_fields = WEB_FIELDS if upgrade_to else NATIVE_FIELDS
    if saved_draft:
        verify_draft(restored, token, *saved_draft, backup_draft_fields)
        print("Restored the original draft ID, recipient, subject, layout and attachment bytes.", flush=True)
    if identity is not None:
        kit = run([sys.executable, restored.install / "recovery-kit.py", "status"], env=restored.env,
                  capture_output=True, text=True)
        restored_kit = json.loads(kit.stdout)
        if restored_kit["owner_id"] != expected_owner:
            raise RuntimeError("Restore changed the installation owner")
        if restored_kit["generation"] is not None:
            raise RuntimeError("Restore reactivated a pre-backup owner recovery kit")
    if identity is not None and installation_identity(restored) != identity:
        raise RuntimeError("Cold restore changed the installation identity or founding administrator")
    if service_consent is not None:
        self_host_service_consent.after_restore(restored, token, password, service_consent)
    verify_mailbox(restored, password, token, tls, message, delivered)
    if check_admin:
        verify_shared_delivery(restored, accounts, tls, shared_id, shared_before, "cold recovery")
    if check_browser or check_web_mail:
        from self_host_browser import check_web_mailbox
        # An upgrade rehearsal restores the original release from its cold backup.
        expected_web = None
        if expected_commit and not upgrade_to:
            expected_web = release_version or restored.env["MAILRS_VERSION"].split("@", 1)[0]
        operator = None
        if expected_web and expected_web.startswith("3."):
            read_installation_audit(restored, token, limit=1)
            operator = {"session": restored.audit_session}
        elif check_admin and expected_web:
            operator = {"address": ADMIN_ADDRESS, "password": admin_password}
        check_web_mailbox(restored, ADDRESS, password, DELIVERY_ID, expected_web, operator, draft_fields=backup_draft_fields if saved_draft else None)
    if check_pop3:
        if pop3_delivery_id(restored, password, tls, delivered) != pop_id:
            raise RuntimeError("cold recovery changed the delivered message’s POP3 unique ID")
        print("POP3S returned the original unique ID and message bytes after cold recovery.", flush=True)
    if check_subscriptions:
        change_subscription(restored, ADDRESS, password, tls, "Trash", subscribe=True)
        print("Restored the saved Trash subscription and made the folder visible again.", flush=True)
    mailbox_verified = time.monotonic()
    if not rollback_send:
        verify_reply(restored, queued_reply)
        print("Delivered the outbound reply that was pending at backup time.", flush=True)
    if saved_dav is not None:
        check_dav(restored, ADDRESS, password, saved=saved_dav)
    if stack.env.get("MAILRS_PG_CORE_IMAGE"):
        if initial_schema is not None and pg_schema_version(restored) != initial_schema:
            raise RuntimeError("rollback did not restore the original SQL schema")
        if expected_commit and not upgrade_to:
            verify_backlog_search(restored, token)
        verify_pg_dump(restored)
    if check_admin:
        if verify_admin_access(restored, token, admin_token, revoked_member_token) != grant:
            raise RuntimeError("cold restore changed the original administrator grant audit entry")
        print("Cold restore preserved the complete administrator grant audit entry.", flush=True)
        member_token = restored.login(member_password, MEMBER_ADDRESS)
        check_recovery_setting(restored, member_token, RECOVERY_ADDRESS)
        with imaplib.IMAP4_SSL("localhost", restored.port("core", 993), ssl_context=tls, timeout=10) as imap:
            imap.login(MEMBER_ADDRESS, member_password)
            if read_delivery(imap, MEMBER_MESSAGE_ID) != member_message:
                raise RuntimeError("mail received before password recovery changed")
        print("Verified the registered recovery address, credentials and original message after a cold restore.", flush=True)
    if upgrade_to:
        # Client APPEND strips locally attributed Authentication-Results. A host
        # recovery must retain those original bytes from the upgraded installation.
        with connect_restarted_imap(restored, tls) as imap:
            imap.login(ADDRESS, password)
            if imap.select("INBOX", readonly=True)[0] != "OK" or find_delivery(imap, after_upgrade_id) is not None:
                raise RuntimeError("Restored snapshot unexpectedly contains the post-upgrade delivery")
        restored.compose("stop")
        for _ in range(2):
            restore_delivery_file(restored, ADDRESS, post_upgrade_delivery)
        restored.start()
        with connect_restarted_imap(restored, tls) as imap:
            imap.login(ADDRESS, password)
            delivery_record(imap, after_upgrade_id)
            for _ in range(2):
                reconcile_delivery(imap, "INBOX", after_upgrade_id, post_upgrade_delivery)
        print(f"Rolled back to {restored.env['MAILRS_VERSION']} and reconciled post-upgrade delivery twice without duplication.", flush=True)
    restored_id = f"<{secrets.token_hex(12)}@sender.example.test>"
    deliver_from_peer(restored, password, tls, restored_id)
    send_reply(restored, password, tls, restored_id)
    if rollback_send:
        url = f"http://127.0.0.1:{restored.port('peer', 8025)}/api/v1/messages?limit=100"
        with urlopen(url, timeout=5) as response:
            messages = json.load(response)["messages"]
        if any(item["MessageID"].strip("<>") == rollback_send.strip("<>") for item in messages):
            raise RuntimeError("Rollback sent an already delivered message again")
        print("The restored sender delivered fresh mail without duplicating the reconciled send.", flush=True)
    print("Verified new inbound mail and its signed outbound reply after cold restore.", flush=True)
    mail_exchange_verified = time.monotonic()
    if service_consent is not None:
        origin = f"http://127.0.0.1:{restored.port('web', 3100)}"
        headers, _ = installation_headers(restored, token, origin)
        self_host_service_consent.signed_alias(restored, headers, token, password, ADDRESS, service_consent[0])
    sample_result = {}
    if samples:
        if check_subscriptions and sample.folder != "INBOX":
            change_subscription(restored, sample_address, sample_password, tls, sample.folder, subscribe=True)
            print(f"Verified saved subscription and reopened {sample.folder}.", flush=True)
        recovery_sample.verify_mailbox_sample(restored, sample_address, sample_password, tls, samples,
                                              deleted_parent=check_delete)
        if expected_commit and not upgrade_to:
            verify_sample_dashboard(restored, sample_address, sample_password, samples)
        sample_result = recovery_sample.report(samples)
        sample_result["restore_to_verified_sample_seconds"] = round(time.monotonic() - recovery_started, 2)
    if check_invites:
        check_invite_reply(restored, password, tls, check_forwarded=not upgrade_to)
    if check_admin and (check_browser or check_web_mail) and not upgrade_to:
        check_private_replies(restored, {ADDRESS: password, ADMIN_ADDRESS: admin_password}, tls)
    if check_cold_index:
        check_cold_imap_index(restored, tls)
    verify_public_ports(restored, tls, check_pop3)
    restored.compose("stop")
    # Exercise the volume guard with new containers that reuse the restored data.
    restored.compose("create", "--force-recreate", "--pull", "never")
    volume_backup(restored, "restore", backup, expected_error="requires a fresh mailbox volume")
    sizes = {path.name: path.stat().st_size for path in sorted(backup.glob("*.tar"))}
    print("Cold recovery rehearsal: " + json.dumps({
        "backend": "postgres" if stack.env.get("MAILRS_PG_CORE_IMAGE") else "kevy",
        "source_image": restored.env["MAILRS_VERSION"],
        "archive_bytes": sizes,
        **sample_result,
        "source_sender_stop_seconds": round(sender_stop_seconds, 2),
        "source_remaining_services_stop_seconds": round(services_stop_seconds, 2),
        "backup_copy_seconds": round(copy_seconds, 2),
        "volume_restore_seconds": round(volumes_restored - recovery_started, 2),
        "restore_to_verified_mailbox_seconds": round(mailbox_verified - recovery_started, 2),
        "restore_to_verified_exchange_seconds": round(mail_exchange_verified - recovery_started, 2),
    }), flush=True)
    print("Restored the SMTP delivery, IMAP message with binary attachment and web session on a fresh installation.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version", nargs="?", help="mailrs image version already pulled")
    parser.add_argument("--pg-core-image", help="exercise the PostgreSQL 18 self-host configuration")
    parser.add_argument("--kit-backend", choices=("kevy", "postgres"), help="install an unpacked release with its bundled image digests")
    parser.add_argument("--upgrade-pg-core-image", help="SQL core image to use for the upgraded installation")
    parser.add_argument("--expect-source-commit", help="verify both running services before upgrade and again after rollback")
    parser.add_argument("--source-layout", type=Path, metavar="DIR",
                        help="use the original kit’s deploy/self-host directory for the source and rollback")
    parser.add_argument("--upgrade-to", metavar="VERSION", help="upgrade in place before restoring the original release")
    parser.add_argument("--recovery-messages", type=int, default=0, metavar="COUNT",
                        help="append COUNT messages with 192 KiB attachments and verify each after cold recovery")
    parser.add_argument("--check-management", action="store_true", help="verify V3 passkey management on an empty installation in Chromium")
    parser.add_argument("--check-admin", action="store_true", help="exercise first administrator setup on images that include mailrs-bootstrap-admin")
    parser.add_argument("--check-forwarding", action="store_true", help="verify a confirmed forward and its ARC and DKIM signatures at the destination")
    parser.add_argument("--check-dav-upgrade", action="store_true",
                        help="verify pre-upgrade events and contacts, edit them after upgrade, and check the originals after rollback")
    parser.add_argument("--check-dav", action="store_true", help="discover the calendar and address book, save an event and contact and verify them after fresh-install recovery")
    parser.add_argument("--check-tls-renewal", action="store_true", help="verify automatic certificate renewal with active IMAP and SMTP sessions")
    parser.add_argument("--check-invite-reply", action="store_true", help="verify the signed meeting reply at the organizer and check that a forwarded invitation cannot be answered on the target release")
    parser.add_argument("--check-imap-subscriptions", action="store_true", help="verify saved folder subscriptions through cold restore; both releases must support subscriptions in an upgrade exercise")
    parser.add_argument("--check-drafts", action="store_true", help="save a web draft with an attachment, edit it on the target release, and check the backup version after restore")
    parser.add_argument("--check-imap-delete", action="store_true", help="delete a populated parent before backup and verify its child and mail export after restore")
    parser.add_argument("--check-imap-rename", action="store_true", help="rename the nested sample before backup, reuse the old name and verify all three folders after recovery")
    parser.add_argument("--check-imap-hierarchy", action="store_true", help="restore matching dotted and nested folders and verify their independent message inventories")
    parser.add_argument("--check-imap-folder", action="store_true", help="create a top-level IMAP folder and verify its messages after cold recovery (four by default)")
    parser.add_argument("--check-pop3", action="store_true", help="compare the POP3 unique ID and message bytes before and after cold recovery")
    parser.add_argument("--check-imap-ranges", action="store_true", help="check wildcard and overlapping UID ranges on the target core")
    parser.add_argument("--expect-release-commit", help="verify that the running web service and mailbox core both report this commit and the release version")
    parser.add_argument("--expect-release-version", help="expected embedded version when the candidate uses a local Docker tag")
    parser.add_argument("--check-fraud-rescan", action="store_true", help="verify the target core previews a historical fraud match and preserves its Inbox copy")
    parser.add_argument("--check-reports", action="store_true", help="check the target core’s DMARC failure report against an IMAPS mailbox")
    parser.add_argument("--check-web-mail", action="store_true", help="read a restored message and send signed mail from Chromium")
    parser.add_argument("--check-browser", action="store_true", help="check administrator setup, password recovery and mail exchange in Chromium through Caddy")
    parser.add_argument("--check-macos", action="store_true", help="exercise Mac mail services and the shipping Mac app UI against this installation")
    parser.add_argument("--check-android", action="store_true", help="sign in and send from the local Android emulator")
    parser.add_argument("--check-ios", action="store_true", help="sign in and send from the local iPhone simulator")
    parser.add_argument("--pull", action="store_true", help="pull the images for the exercise")
    args = parser.parse_args()
    if args.expect_source_commit is not None and (not args.upgrade_to or not re.fullmatch(r"[0-9a-f]{40}", args.expect_source_commit)):
        parser.error("--expect-source-commit requires an upgrade and a full source commit")
    if args.source_layout and (not args.upgrade_to or args.kit_backend):
        parser.error("--source-layout requires an explicit source version and --upgrade-to")
    if args.check_dav_upgrade and not args.upgrade_to:
        parser.error("--check-dav-upgrade requires --upgrade-to")
    if args.recovery_messages < 0:
        parser.error("--recovery-messages must be nonnegative")
    if args.kit_backend:
        if args.version or args.pg_core_image:
            parser.error("--kit-backend reads the version and image references from the release kit")
        source = ROOT / "deploy/self-host"
        read_images = runpy.run_path(str(source / "configure.py"))["release_images"]
        try:
            # An upgrade checks the target build, which can differ from this source kit.
            commit_file = source / "COMMIT"
            if not args.upgrade_to and commit_file.exists():
                commit = commit_file.read_text(encoding="ascii").strip()
                if not re.fullmatch(r"[0-9a-f]{40}", commit):
                    raise ValueError("invalid release commit in the installation kit")
                if args.expect_release_commit and args.expect_release_commit != commit:
                    raise ValueError("the requested release commit differs from the installation kit")
                args.expect_release_commit = commit
            args.version, pg = read_images((source / "release-images.txt").read_text(), (source / "VERSION").read_text().strip())
        except (OSError, ValueError) as error:
            parser.error(str(error))
        if args.kit_backend == "postgres":
            args.pg_core_image = pg
    elif not args.version:
        parser.error("supply an image version or select --kit-backend from a release kit")
    if args.expect_release_version and not args.expect_release_commit:
        parser.error("--expect-release-version requires --expect-release-commit")
    if args.check_management and args.upgrade_to:
        parser.error("--check-management exercises a fresh V3 installation")
    if args.check_management and not (shutil.which("age") and shutil.which("age-keygen")):
        parser.error("--check-management requires age and age-keygen on the custodian device")
    v3_audit = args.check_admin and any(
        (version or "").startswith("3.") for version in (args.version, args.upgrade_to, args.expect_release_version)
    )
    if args.check_browser or args.check_web_mail or args.check_management or v3_audit:
        if not (shutil.which("caddy") and shutil.which("node") and (ROOT / "web/node_modules/playwright").is_dir()):
            parser.error("browser checks require Caddy, Node.js and Playwright Chromium installed under web/")
    if args.check_android and (not shutil.which("caddy") or not (ROOT / "android/gradlew").is_file()):
        parser.error("--check-android requires Caddy and the source checkout with the Android emulator")
    if args.check_macos and (sys.platform != "darwin" or not shutil.which("caddy") or not shutil.which("xcodegen")
                             or not shutil.which("xcodebuild") or not all((ROOT / path).is_file() for path in
                                 ("macapp/project.yml", "ios/project.yml", "scripts/mac-build.sh"))):
        parser.error("--check-macos requires the source checkout, Caddy, Xcode and XcodeGen on a Mac with a GUI session")
    if args.check_ios and (sys.platform != "darwin" or not shutil.which("caddy") or not (ROOT / "ios/project.yml").is_file()):
        parser.error("--check-ios requires Caddy and the source checkout on a Mac with the iOS simulator")
    try:
        import dkim
    except ModuleNotFoundError:
        parser.error("install scripts/self-host-requirements.txt in the test Python environment")
    if args.upgrade_pg_core_image and not (args.pg_core_image and args.upgrade_to):
        parser.error("--upgrade-pg-core-image requires --pg-core-image and --upgrade-to")
    if args.pg_core_image and args.upgrade_to and not args.upgrade_pg_core_image:
        parser.error("specify the SQL core image for the target release with --upgrade-pg-core-image")
    if args.upgrade_to == args.version and args.upgrade_pg_core_image == args.pg_core_image:
        parser.error("choose a different application version or SQL core image for the upgrade exercise")
    check_admin = args.check_admin or args.check_browser
    env = dict(os.environ, MAILRS_VERSION=args.version, MAILRS_DOMAIN="example.test",
               MAILRS_HOSTNAME="mail.example.test")
    env.pop("MAILRS_CORE_API_SECRET", None)
    env.pop("MAILRS_PG_CORE_IMAGE", None)
    env.pop("MAILRS_PG_PASSWORD", None)
    if args.pg_core_image:
        env["MAILRS_PG_CORE_IMAGE"] = args.pg_core_image
    if check_admin:
        env.update(MAILRS_RESET_CODE_KEY=secrets.token_hex(32), MAILRS_RESET_ISSUERS=ADMIN_ADDRESS,
                   MAILRS_RESET_CONTACT_NAME="Mail administrator", MAILRS_RESET_CONTACT=ADMIN_ADDRESS)
    else:
        for option in ("MAILRS_RESET_CODE_KEY", "MAILRS_RESET_ISSUERS", "MAILRS_RESET_CONTACT_NAME", "MAILRS_RESET_CONTACT"):
            env.pop(option, None)
    with tempfile.TemporaryDirectory(prefix="mailrs-install-") as name:
        directory = Path(name)
        install = prepare(directory, args.version, args.pg_core_image, args.kit_backend)
        if args.source_layout:
            try:
                copy_service_layout(args.source_layout.resolve(), install, args.pg_core_image)
            except OSError as error:
                parser.error(f"could not load the original service layout: {error}")
        backup = directory / "backup"
        stack, restored = Stack(install, env), Stack(install, env)
        if args.kit_backend:
            run([sys.executable, ROOT / "deploy/self-host/check-release.py",
                 "--expect-backend", args.kit_backend], cwd=install, env=stack.env)
        try:
            if args.pull:
                stack.compose("pull")
                if args.upgrade_to and not args.source_layout:
                    run(["docker", "pull", f"ghcr.io/goliajp/mailrs:{args.upgrade_to}"])
                if args.upgrade_pg_core_image and not args.source_layout:
                    run(["docker", "pull", args.upgrade_pg_core_image])
            exercise(stack, restored, backup, args.upgrade_to, check_admin, args.check_ios, args.check_android,
                     args.check_browser, args.upgrade_pg_core_image, args.check_reports, args.check_imap_ranges, args.expect_release_commit, args.check_tls_renewal, args.check_dav, args.check_forwarding, args.expect_release_version, args.recovery_messages, args.check_dav_upgrade, args.check_fraud_rescan, args.check_imap_subscriptions, args.check_pop3, args.check_imap_folder, check_web_mail=args.check_web_mail, check_hierarchy=args.check_imap_hierarchy or args.check_imap_rename or args.check_imap_delete, check_rename=args.check_imap_rename or args.check_imap_delete, check_delete=args.check_imap_delete, check_drafts=args.check_drafts, check_invites=args.check_invite_reply, check_cold_index=args.kit_backend == "kevy" and not args.upgrade_to, source_layout=args.source_layout, pull_target_layout=bool(args.source_layout and args.pull), check_management=args.check_management, source_commit=args.expect_source_commit, check_macos=args.check_macos)
        except Exception:
            stack.report_failure()
            restored.report_failure()
            raise
        finally:
            try:
                restored.remove()
            finally:
                stack.remove()


def terminate(signum, frame):
    # Let the install and restore projects tear down when a runner cancels the test.
    raise SystemExit(128 + signum)


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, terminate)
    main()
