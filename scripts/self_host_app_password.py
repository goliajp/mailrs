"""Check a device password on the client protocols of a disposable installation."""

import base64
import imaplib
import json
import poplib
import secrets
import smtplib
import socket
import subprocess
import sys
from contextlib import ExitStack
from email import policy
from email.parser import BytesParser
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import self_host_authenticator as authenticator
from self_host_dav import check_dav
from self_host_peer import peer_message, verify_dkim


def check_jmap_device(stack, address, authorization, expected_status, *, send=False):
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

        if send:
            drafts = next(folder["id"] for folder in result["list"] if folder.get("role") == "drafts")
            check_jmap_submission(stack, request, address, drafts)


def check_jmap_submission(stack, request, address, drafts):
    using = ["urn:ietf:params:jmap:" + capability for capability in ("core", "mail", "submission")]

    def call(methods):
        return request("/jmap/api/", {"using": using, "methodCalls": methods})["methodResponses"]

    identities, = call([["Identity/get", {"accountId": address}, "identities"]])
    identity = next(item["id"] for item in identities[1]["list"] if item["email"] == address)
    subject = "JMAP delivery " + secrets.token_hex(8)
    recipient = "reader@sender.example.test"
    body = "Delivery from a JMAP mail app."
    draft = {"mailboxIds": {drafts: True}, "keywords": {"$draft": True},
             "from": [{"email": address}], "to": [{"email": recipient}], "subject": subject,
             "textBody": [{"partId": "1", "type": "text/plain"}], "bodyValues": {"1": {"value": body}}}
    saved, sent = call([
        ["Email/set", {"accountId": address, "create": {"d": draft}}, "draft"],
        ["EmailSubmission/set", {"accountId": address, "create": {"s": {"emailId": "#d", "identityId": identity}}}, "send"],
    ])
    for response, method, key in ((saved, "Email/set", "d"), (sent, "EmailSubmission/set", "s")):
        if response[0] != method or not response[1].get("created", {}).get(key, {}).get("id"):
            raise RuntimeError(f"JMAP {method} did not confirm creation")
    raw = peer_message(stack, "Subject", subject)
    received = BytesParser(policy=policy.default).parsebytes(raw)
    part = received.get_body(preferencelist=("plain",))
    if (received["From"].addresses[0].addr_spec != address or received["To"].addresses[0].addr_spec != recipient
            or part is None or body not in part.get_content()):
        raise RuntimeError("the JMAP submission changed before delivery")
    verify_dkim(raw, stack.install)
    print("JMAP draft submitted and signed message received by the SMTP peer.", flush=True)


def signed_in_sieve(sockets, stack, tls, address, secret):
    def greeting(reader):
        for _ in range(32):
            line = reader.readline(8192)
            if line.startswith(b"OK"):
                return
            if not line.startswith(b'"') or not line.endswith(b"\r\n"):
                break
        raise RuntimeError("Invalid ManageSieve greeting")

    raw = sockets.enter_context(socket.create_connection(("localhost", stack.port("core", 4190)), timeout=10))
    with raw.makefile("rb") as clear:
        greeting(clear)
        raw.sendall(b"STARTTLS\r\n")
        if not clear.readline(8192).startswith(b"OK"):
            raise RuntimeError("ManageSieve refused STARTTLS")
    secure = sockets.enter_context(tls.wrap_socket(raw, server_hostname="localhost"))
    reader = sockets.enter_context(secure.makefile("rb"))
    greeting(reader)
    auth = base64.b64encode(f"\0{address}\0{secret}".encode())
    secure.sendall(b'AUTHENTICATE "PLAIN" "' + auth + b'"\r\n')
    if not reader.readline(8192).startswith(b"OK"):
        raise RuntimeError("ManageSieve rejected the active device")
    return reader


def revoke_connected_device(stack, tls, api, address, created, retained):
    with ExitStack() as sockets:
        def imap_client(secret):
            client = imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10)
            sockets.callback(client.shutdown)
            client.login(address, secret)
            if client.select("INBOX", readonly=True)[0] != "OK":
                raise RuntimeError("Could not open the device inbox")
            return client

        old = imap_client(created["password"])
        other = imap_client(retained["password"])
        smtp = smtplib.SMTP_SSL("localhost", stack.port("receiver", 465), context=tls, timeout=10)
        sockets.callback(smtp.close)
        smtp.ehlo()
        smtp.auth("PLAIN", lambda challenge=None: f"\0{address}\0{created['password']}")
        pop = poplib.POP3_SSL("localhost", stack.port("core", 995), context=tls, timeout=10)
        sockets.callback(pop.close)
        pop.user(address)
        pop.pass_(created["password"])
        sieve = signed_in_sieve(sockets, stack, tls, address, created["password"])
        api("DELETE", "/api/auth/app-passwords/" + created["id"])
        if not old.readline().startswith(b"* BYE") or smtp.getreply()[0] != 421:
            raise RuntimeError("Revocation did not close the established IMAP and SMTP sessions")
        if not pop.file.readline(8192).startswith(b"-ERR Signed out") or not sieve.readline(8192).startswith(b"BYE"):
            raise RuntimeError("Revocation did not close the established POP3 and ManageSieve sessions")
        if other.noop()[0] != "OK":
            raise RuntimeError("Revoking one device interrupted the other device")
    print("Revoked device signed out of open IMAP, POP3, ManageSieve and SMTP connections; second device stayed connected.", flush=True)


def check_app_password(stack, tls, *, require_live_revocation):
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
    retained = api("POST", collection, {"name": "Retained test device"}) if require_live_revocation else None
    device = created["password"]
    entry = next(item for item in api("GET", collection) if item["id"] == created["id"])
    if "password" in entry:
        raise RuntimeError("device directory returned a password")

    authorization = "Basic " + base64.b64encode(f"{address}:{device}".encode()).decode()

    def clients(state, *, send=False, dav_path="/dav/"):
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
                # smtplib.login tries each advertised mechanism after a refusal.
                # This probe is one sign-in and must produce exactly one decision.
                smtp.ehlo()
                smtp.auth("PLAIN", lambda challenge=None: f"\0{address}\0{device}")
            except smtplib.SMTPAuthenticationError as error:
                if expect_access or error.smtp_code != (454 if unavailable else 535):
                    raise RuntimeError(f"SMTP authentication returned {error.smtp_code}") from None
            else:
                if not expect_access:
                    raise RuntimeError("SMTP unexpectedly accepted the device password")
        if state == "revoked":
            # Verify that the mailbox owner can still authenticate after the two
            # device refusals, before testing HTTP with the revoked credential.
            body = json.dumps({"address": address, "password": password,
                               "totp_code": authenticator.code(setup_key)}).encode()
            req = Request(origin + "/api/auth/login", body, {"Content-Type": "application/json"})
            with urlopen(req, timeout=10) as reply:
                fresh = json.load(reply)
            if fresh.get("address") != address or not fresh.get("token"):
                raise RuntimeError("the owner's authenticator did not grant a fresh sign-in")
        failure_status = 503 if unavailable else 401
        check_jmap_device(stack, address, authorization, 200 if expect_access else failure_status, send=send)
        req = Request(origin + dav_path, method="PROPFIND", headers={"Depth": "0", "Authorization": authorization})
        try:
            with urlopen(req, timeout=10) as reply:
                status = reply.status
        except HTTPError as error:
            status = error.code
        if status != (207 if expect_access else failure_status):
            raise RuntimeError(f"DAV returned {status} for the device password")

    clients("active", send=True)
    dav_items = check_dav(stack, address, device)
    stack.compose("stop", "kevy")
    stack.start()
    clients("active")
    check_dav(stack, address, device, saved=dav_items, edit=True)
    print("Device password read and updated the original event and contact after shared storage restarted.", flush=True)
    stack.compose("stop", "kevy")
    try:
        clients("unavailable")
    finally:
        stack.start()
    if retained is None:
        api("DELETE", collection + "/" + created["id"])
    else:
        revoke_connected_device(stack, tls, api, address, created, retained)
        api("DELETE", collection + "/" + retained["id"])
    clients("revoked", dav_path=dav_items["caldav"][0])
    print("Revoked device password refused on the saved calendar event URL.", flush=True)
    api("POST", "/api/auth/totp/disable", {"code": authenticator.code(setup_key)})
    if api("GET", "/api/auth/totp/status").get("enabled") is not False:
        raise RuntimeError("authenticator remained enabled after removal")
    stack.login(password, address)
    print("Authenticator enrollment, fresh sign-in challenge and removal verified.", flush=True)
    print("Device password accepted by IMAP, SMTP, DAV and JMAP; new logins refused after revocation.", flush=True)
