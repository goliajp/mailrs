#!/usr/bin/env python3
"""Exercise a fresh kevy installation and restore it to a second Compose project.

Requires Docker Compose, OpenSSL and the release images in the local Docker store.
Run scripts/test-self-host.py VERSION from any directory.
"""

import argparse
from email import policy
from email.message import EmailMessage
from email.parser import BytesParser
import imaplib
import json
import os
from pathlib import Path
import secrets
import shutil
import smtplib
import ssl
import subprocess
import sys
import tempfile
import time
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[1]
ADDRESS = "reader@example.test"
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


def prepare(directory):
    install = directory / "self-host"
    install.mkdir()
    shutil.copyfile(ROOT / "deploy/kevy.toml", directory / "kevy.toml")
    shutil.copyfile(ROOT / "deploy/self-host/compose.yml", install / "compose.yml")
    shutil.copyfile(ROOT / "deploy/self-host/create-mailbox.py", install / "create-mailbox.py")
    (install / "certs").mkdir()
    (install / "dkim").mkdir()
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
                                      "subjectAltName=DNS:localhost,DNS:sender.example.test\n")
    run(["openssl", "x509", "-req", "-in", "leaf.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
         "-CAcreateserial", "-days", "1", "-extfile", "leaf.ext", "-out", "certs/fullchain.pem"],
        cwd=install, stderr=subprocess.DEVNULL)
    run(["openssl", "genrsa", "-out", "dkim/mail.key", "2048"], cwd=install)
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
    environment:
      SSL_CERT_FILE: /peer-ca.pem
    volumes: ["./ca.pem:/peer-ca.pem:ro"]
  receiver:
    ports: !override ["127.0.0.1::25", "127.0.0.1::587"]
  core:
    ports: !override ["127.0.0.1::993"]
  web:
    ports: !override ["127.0.0.1::3100"]
""")
    return install


class Stack:
    def __init__(self, install, env):
        self.project = "mailrs-install-" + secrets.token_hex(6)
        self.install = install
        self.env = dict(env, COMPOSE_PROJECT_NAME=self.project, COMPOSE_FILE="compose.yml:test.yml")

    def compose(self, *args, **options):
        return run(["docker", "compose", "-p", self.project, "-f", "compose.yml",
                    "-f", "test.yml", *args], cwd=self.install, env=self.env, **options)

    def start(self):
        self.compose("up", "-d", "--pull", "never", "--wait", "--wait-timeout", "120")

    def port(self, service, port):
        out = self.compose("port", service, str(port), capture_output=True, text=True)
        return int(out.stdout.strip().rsplit(":", 1)[1])

    def login(self, password):
        url = f"http://127.0.0.1:{self.port('web', 3100)}/api/auth/login"
        req = Request(url, json.dumps({"address": ADDRESS, "password": password}).encode(),
                      {"Content-Type": "application/json"})
        with urlopen(req, timeout=10) as response:
            user = json.load(response)
        if user["address"] != ADDRESS or not user["token"]:
            raise RuntimeError("web sign-in failed")
        return user["token"]


def volume_backup(stack, operation, directory, expected_error=None):
    command = [sys.executable, ROOT / "deploy/self-host/volume-backup.py", operation, directory]
    if expected_error is None:
        run(command, cwd=stack.install, env=stack.env)
        return
    result = subprocess.run(command, cwd=stack.install, env=stack.env, capture_output=True, text=True)
    if result.returncode == 0 or expected_error not in result.stderr:
        raise RuntimeError(f"{operation} did not reject the invalid state: {result.stderr}")
    print(f"Confirmed {operation} refuses: {expected_error}", flush=True)


def read_delivery(imap):
    deadline = time.monotonic() + 45
    while time.monotonic() < deadline:
        result, _ = imap.select("INBOX", readonly=True)
        if result != "OK":
            raise RuntimeError("cannot select Inbox")
        result, data = imap.uid("SEARCH", None, "HEADER", "Message-ID", DELIVERY_ID)
        if result != "OK":
            raise RuntimeError("cannot search Inbox")
        matches = data[0].split()
        if matches:
            if len(matches) != 1:
                raise RuntimeError("delivery duplicated")
            result, rows = imap.uid("FETCH", matches[0], "(BODY.PEEK[])")
            if result != "OK" or not isinstance(rows[0], tuple):
                raise RuntimeError("cannot read delivered message")
            return rows[0][1]
        time.sleep(1)
    raise RuntimeError("SMTP accepted the message but it never appeared in Inbox")


def send_reply(stack, password, tls):
    recipient = "sender@sender.example.test"
    reply = EmailMessage()
    reply["From"] = ADDRESS
    reply["To"] = recipient
    reply["Subject"] = "Re: Delivery check"
    reply["In-Reply-To"] = DELIVERY_ID
    reply.set_content("Your message reached our inbox.")
    with smtplib.SMTP("localhost", stack.port("receiver", 587), timeout=15) as smtp:
        smtp.starttls(context=tls)
        smtp.login(ADDRESS, password)
        smtp.send_message(reply)
    api = f"http://127.0.0.1:{stack.port('peer', 8025)}/api/v1"
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
        with urlopen(api + "/messages", timeout=5) as response:
            messages = json.load(response)["messages"]
        if messages:
            with urlopen(api + "/message/" + messages[0]["ID"] + "/raw", timeout=5) as response:
                received = BytesParser(policy=policy.default).parsebytes(response.read())
            if (received["From"] != ADDRESS or received["To"] != recipient
                    or received["In-Reply-To"] != DELIVERY_ID
                    or received.get_content().strip() != reply.get_content().strip()
                    or not received["DKIM-Signature"]):
                raise RuntimeError("the peer received an unexpected or unsigned reply")
            return
        time.sleep(1)
    raise RuntimeError("the SMTP peer did not receive the submitted reply")


def exercise(stack, restored, backup):
    password = secrets.token_urlsafe(32)
    tls = ssl.create_default_context(cafile=str(stack.install / "ca.pem"))
    stack.start()
    message = saved_message()
    volume_backup(stack, "backup", backup, expected_error="stop all containers")
    run([sys.executable, stack.install / "create-mailbox.py", ADDRESS, "--name", "Reader"],
        env=stack.env, start_new_session=True, text=True, input=f"{password}\n{password}\n")
    token = stack.login(password)
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(ADDRESS, password)
        if imap.append("INBOX", None, None, message)[0] != "OK":
            raise RuntimeError("message was not saved")
    with smtplib.SMTP("localhost", stack.port("receiver", 25), timeout=30) as peer:
        peer.starttls(context=tls)
        peer.sendmail("sender@sender.example.test", [ADDRESS], DELIVERY)
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(ADDRESS, password)
        delivered = read_delivery(imap)
        if b"Hello from the SMTP peer." not in delivered:
            raise RuntimeError("delivered message body differs")
    send_reply(stack, password, tls)
    stack.compose("stop")
    volume_backup(stack, "backup", backup)
    restored.compose("create", "--pull", "never")
    # The second archive must pass verification before the first one is extracted.
    archive = backup / "shared.tar"
    size = archive.stat().st_size
    with archive.open("ab") as stream:
        stream.write(b"damaged in transit")
    volume_backup(restored, "restore", backup, expected_error="checksum mismatch for shared.tar")
    with archive.open("r+b") as stream:
        stream.truncate(size)
    volume_backup(restored, "restore", backup)
    volume_backup(restored, "restore", backup, expected_error="requires a fresh mailbox volume")
    restored.start()
    restored.login(password)
    url = f"http://127.0.0.1:{restored.port('web', 3100)}/api/auth/me"
    with urlopen(Request(url, headers={"Authorization": f"Bearer {token}"}), timeout=10) as response:
        if json.load(response)["address"] != ADDRESS:
            raise RuntimeError("shared session missing after restore")
    with imaplib.IMAP4_SSL("localhost", restored.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(ADDRESS, password)
        imap.select("INBOX")
        result, data = imap.fetch("1", "(RFC822)")
        if result != "OK" or message != data[0][1]:
            raise RuntimeError("restored message differs")
        if read_delivery(imap) != delivered:
            raise RuntimeError("the SMTP-delivered message changed during restore")
    print("Restored the SMTP delivery, IMAP message with binary attachment and web session on a fresh installation.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version", help="mailrs image version already pulled")
    args = parser.parse_args()
    env = dict(os.environ, MAILRS_VERSION=args.version, MAILRS_DOMAIN="example.test",
               MAILRS_HOSTNAME="mail.example.test", MAILRS_CORE_API_SECRET=secrets.token_hex(32))
    with tempfile.TemporaryDirectory(prefix="mailrs-install-") as name:
        directory = Path(name)
        install = prepare(directory)
        backup = directory / "backup"
        stack, restored = Stack(install, env), Stack(install, env)
        try:
            exercise(stack, restored, backup)
        finally:
            try:
                restored.compose("down", "-v", "--remove-orphans")
            finally:
                stack.compose("down", "-v", "--remove-orphans")


if __name__ == "__main__":
    main()
