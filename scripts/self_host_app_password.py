"""Check a device password on the client protocols of a disposable installation."""

import base64
import imaplib
import json
import secrets
import smtplib
import subprocess
import sys
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import self_host_authenticator as authenticator


def check_jmap_device(stack, address, authorization, expected_status):
    expect_access = expected_status == 200
    # Exercise the proxy-to-web hop from the trusted loopback address. Feed
    # the device credential to curl on stdin so it stays out of process lists.
    def request(route, payload=None):
        args = ["exec", "-T", "web", "curl", "--silent", "--show-error", "--max-time", "10",
                "--config", "-", "--header", "X-Forwarded-Proto: https",
                "--write-out", "\\n%{http_code}", "http://127.0.0.1:3100" + route]
        if payload is not None:
            args.extend(["--header", "Content-Type: application/json", "--data-binary", json.dumps(payload)])
        response = stack.compose(*args, input=f'header = "Authorization: {authorization}"\n',
                                 capture_output=True, text=True)
        body, code = response.stdout.rsplit("\n", 1)
        if int(code) != expected_status:
            raise RuntimeError(f"JMAP {route} returned HTTP {code}")
        return json.loads(body) if expect_access else None

    session = request("/.well-known/jmap")
    core = "urn:ietf:params:jmap:core"
    mail = "urn:ietf:params:jmap:mail"
    account = address
    if expect_access:
        public = stack.env.get("MAILRS_PUBLIC_BASE_URL") or "https://" + stack.env["MAILRS_HOSTNAME"]
        if (session["username"] != address or session["primaryAccounts"][mail] != account
                or account not in session["accounts"] or session["apiUrl"] != public.rstrip("/") + "/jmap/api/"):
            raise RuntimeError("JMAP discovery returned the wrong mailbox or public API address")
    call = {"using": [core, mail], "methodCalls": [["Mailbox/get", {"accountId": account}, "folders"]]}
    response = request("/jmap/api/", call)
    if expect_access:
        (method, result, tag), = response["methodResponses"]
        if (method != "Mailbox/get" or tag != "folders" or result["accountId"] != account
                or not any(folder.get("role") == "inbox" for folder in result["list"])):
            raise RuntimeError("JMAP could not open the advertised account's mailbox directory")


def check_app_password(stack, tls):
    address = "device-check@" + stack.env["MAILRS_DOMAIN"]
    password = secrets.token_urlsafe(32)
    subprocess.run([sys.executable, stack.install / "create-mailbox.py", address],
                   env=stack.env, start_new_session=True, text=True, capture_output=True,
                   input=f"{password}\n{password}\n", check=True)
    session = stack.login(password, address)
    origin = f"http://127.0.0.1:{stack.port('web', 3100)}"
    headers = {"Authorization": f"Bearer {session}", "Content-Type": "application/json"}

    def api(method, path, data=None):
        body = json.dumps(data).encode() if data is not None else None
        with urlopen(Request(origin + path, body, headers, method=method), timeout=10) as reply:
            return json.loads(reply.read() or b"null")

    api("POST", "/api/auth/confirm", {"password": password})
    setup_key = authenticator.enroll(stack, api, origin, address, password)
    collection = "/api/auth/app-passwords"
    created = api("POST", collection, {"name": "Release test device"})
    device = created["password"]
    entry = next(item for item in api("GET", collection) if item["id"] == created["id"])
    if "password" in entry:
        raise RuntimeError("device directory returned a password")

    def clients(state):
        expect_access = state == "active"
        unavailable = state == "unavailable"
        with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
            try:
                imap.login(address, device)
            except imaplib.IMAP4.abort:
                raise
            except imaplib.IMAP4.error as error:
                if unavailable and "[UNAVAILABLE]" not in str(error):
                    raise RuntimeError("IMAP did not report a temporary authentication outage") from None
                if expect_access:
                    raise RuntimeError("IMAP rejected the active device password") from None
            else:
                if not expect_access or imap.select("INBOX", readonly=True)[0] != "OK":
                    raise RuntimeError("unexpected IMAP device access")
        with smtplib.SMTP_SSL("localhost", stack.port("receiver", 465), context=tls, timeout=10) as smtp:
            try:
                smtp.login(address, device)
            except smtplib.SMTPAuthenticationError as error:
                if expect_access or error.smtp_code != (454 if unavailable else 535):
                    raise RuntimeError(f"SMTP authentication returned {error.smtp_code}") from None
            else:
                if not expect_access:
                    raise RuntimeError("SMTP unexpectedly accepted the device password")
        basic = base64.b64encode(f"{address}:{device}".encode()).decode()
        failure_status = 503 if unavailable else 401
        check_jmap_device(stack, address, "Basic " + basic, 200 if expect_access else failure_status)
        req = Request(origin + "/dav/", method="PROPFIND", headers={"Depth": "0", "Authorization": "Basic " + basic})
        try:
            with urlopen(req, timeout=10) as reply:
                status = reply.status
        except HTTPError as error:
            status = error.code
        if status != (207 if expect_access else failure_status):
            raise RuntimeError(f"DAV returned {status} for the device password")

    clients("active")
    stack.compose("stop", "kevy")
    stack.start()
    clients("active")
    stack.compose("stop", "kevy")
    try:
        clients("unavailable")
    finally:
        stack.start()
    api("DELETE", collection + "/" + created["id"])
    clients("revoked")
    api("POST", "/api/auth/totp/disable", {"code": authenticator.code(setup_key)})
    if api("GET", "/api/auth/totp/status").get("enabled") is not False:
        raise RuntimeError("authenticator remained enabled after removal")
    stack.login(password, address)
    print("Authenticator enrollment, fresh sign-in challenge and removal verified.", flush=True)
    print("Device password accepted by IMAP, SMTP, DAV and JMAP; new logins refused after revocation.", flush=True)
