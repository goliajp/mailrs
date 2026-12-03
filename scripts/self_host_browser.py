"""Run browser installation checks through a local HTTPS reverse proxy."""
import base64
from contextlib import contextmanager
from email import policy
from email.parser import BytesParser
import hashlib
import json
import os
import secrets
import socket
import ssl
import subprocess
import sys
import time
from pathlib import Path


def check_web_mailbox(stack, address, password, parent_id, expected_version=None, operator=None, draft_fields=None):
    from self_host_peer import peer_message, verify_dkim

    subject = "Web mail check " + secrets.token_hex(8)
    data = dict(address=address, password=password, subject=subject, expectedVersion=expected_version, operator=operator, draftFields=draft_fields)
    result = browser_check(stack, "self-host-mailbox.mjs", data, stdout=subprocess.PIPE)
    reply_id = json.loads(result.stdout)["replyId"].strip("<>")
    reply_raw = peer_message(stack, "MessageID", reply_id)
    reply = BytesParser(policy=policy.default).parsebytes(reply_raw)
    reply_body = reply.get_body(preferencelist=("plain",))
    for header, expected in (("From", address), ("To", "sender@sender.example.test")):
        if [item.addr_spec for item in reply[header].addresses] != [expected]:
            raise RuntimeError(f"SMTP peer received a web reply with an unexpected {header} address")
    if reply["Subject"] != "Re: Delivery check":
        raise RuntimeError("web reply changed the subject")
    if reply["In-Reply-To"] != parent_id:
        raise RuntimeError("web reply did not reference the selected original message")
    if reply_body is None or not reply_body.get_content().startswith("Reply from the restored inbox."):
        raise RuntimeError("web reply did not contain the submitted text")
    verify_dkim(reply_raw, stack.install)
    raw = peer_message(stack, "Subject", subject)
    message = BytesParser(policy=policy.default).parsebytes(raw)
    body = message.get_body(preferencelist=("plain",))
    if ([item.addr_spec for item in message["From"].addresses] != [address]
            or [item.addr_spec for item in message["To"].addresses] != ["sender@sender.example.test"]
            or body is None or body.get_content().strip() != "Sent from the web inbox."):
        raise RuntimeError("SMTP peer received unexpected mail from the web inbox")
    verify_dkim(raw, stack.install)
    print("Web sign-in, original recipient, reply threading and signed reply and new mail verified.", flush=True)


def recover_in_browser(stack, link, address, password):
    browser_check(stack, "self-host-recovery.mjs", dict(link=link, address=address, password=password))


def release_in_browser(stack, admin, password, address, choice):
    result = browser_check(stack, "self-host-outbound-release.mjs",
                           dict(admin=admin, password=password, address=address, choice=choice, adminSession=stack.audit_session),
                           stdout=subprocess.PIPE)
    return json.loads(result.stdout)


def browser_check(stack, script_name, data, stdout=None):
    host = stack.env["MAILRS_HOSTNAME"]
    with https_proxy(stack, host) as port:
        public_key = subprocess.check_output(["openssl", "x509", "-in", stack.install / "certs/fullchain.pem",
                                              "-pubkey", "-noout"])
        der = subprocess.run(["openssl", "pkey", "-pubin", "-outform", "DER"], input=public_key,
                             capture_output=True, check=True).stdout
        pin = base64.b64encode(hashlib.sha256(der).digest()).decode()
        data.update(host=host, port=port, pin=pin)
        script = Path(__file__).resolve().parents[1] / "web/tests" / script_name
        return subprocess.run(["node", script], input=json.dumps(data), stdout=stdout, text=True,
                              check=True, timeout=90)


@contextmanager
def https_proxy(stack, host):
    web_port = stack.port("web", 3100)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    config = stack.install / "Caddyfile.test"
    config.write_text(f"""{{
    admin off
    grace_period 2s
    auto_https disable_redirects
}}
https://{host}:{port} {{
    bind 127.0.0.1
    tls certs/fullchain.pem certs/privkey.pem
    reverse_proxy 127.0.0.1:{web_port}
}}
""")
    tls = ssl.create_default_context(cafile=str(stack.install / "ca.pem"))
    proc = subprocess.Popen(["caddy", "run", "--config", str(config), "--adapter", "caddyfile"],
                            cwd=stack.install, env=dict(os.environ, XDG_DATA_HOME=str(stack.install / "caddy-data"),
                                                       XDG_CONFIG_HOME=str(stack.install / "caddy-config")),
                            stderr=subprocess.DEVNULL)
    try:
        deadline = time.monotonic() + 20
        while True:
            if proc.poll() is not None:
                raise RuntimeError("the test reverse proxy exited during startup")
            try:
                with socket.create_connection(("127.0.0.1", port), timeout=2) as raw:
                    with tls.wrap_socket(raw, server_hostname=host):
                        break
            except ConnectionRefusedError:
                if time.monotonic() > deadline:
                    raise
                time.sleep(.1)
        try:
            yield port
        except Exception:
            # Sample both hops while this install and its temporary proxy still exist.
            # Use a credential-free readiness request and discard the response body.
            for label, url, options in (
                ("web", f"http://127.0.0.1:{web_port}/api/readiness", ["-H", f"Host: {host}"]),
                ("proxy", f"https://{host}:{port}/api/readiness",
                 ["--resolve", f"{host}:{port}:127.0.0.1", "--cacert", str(stack.install / "ca.pem")]),
            ):
                try:
                    probe = subprocess.run(["curl", "-q", "--noproxy", "*", "--max-time", "3",
                                            "--silent", "--output", os.devnull, "--write-out", "%{http_code}",
                                            *options, url], capture_output=True, text=True, timeout=5)
                    result = f"HTTP {probe.stdout}" if probe.returncode == 0 else f"curl exit {probe.returncode}"
                except (OSError, subprocess.SubprocessError) as error:
                    result = type(error).__name__
                print(f"Readiness after test failure ({label}): {result}", file=sys.stderr)
            raise
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
