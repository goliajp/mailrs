"""Verify mailbox access recovery and the restored installation’s Compose settings."""
from email import policy
from email.parser import BytesParser
from html.parser import HTMLParser
import json
import secrets
import subprocess
from urllib.error import HTTPError
from urllib.parse import parse_qs, urlsplit
from urllib.request import Request, urlopen

from self_host_peer import peer_message, verify_dkim

ADMIN_ADDRESS = "admin@example.test"
MEMBER_ADDRESS = "member@example.test"
RECOVERY_ADDRESS = "recovery@sender.example.test"


def verify_recovered_project(stack):
    """A new shell must still select the recovered project and its image overrides."""
    checks = {}
    for args in (("config", "--hash", "*"), ("ps", "--quiet", "core")):
        checks[args] = stack.compose(*args, capture_output=True, text=True).stdout.splitlines()
    env_file = stack.install / ".env"
    settings = ("COMPOSE_PROJECT_NAME", "COMPOSE_FILE")
    lines = [line for line in env_file.read_text().splitlines() if line.partition("=")[0] not in settings]
    lines.extend(f"{key}={stack.env[key]}" for key in settings)
    env_file.write_text("\n".join(lines) + "\n")
    fresh = {k: v for k, v in stack.env.items() if k not in settings}

    for args, expected in checks.items():
        actual = subprocess.check_output(["docker", "compose", *args], cwd=stack.install,
                                         env=fresh, text=True).splitlines()
        if not expected or sorted(actual) != sorted(expected):
            raise RuntimeError("the installation .env did not select the recovered services and core container")
    print("A fresh shell selected the recovered core container and the same service configuration.", flush=True)


class MailLinks(HTMLParser):
    def __init__(self):
        super().__init__()
        self.targets = []

    def handle_starttag(self, tag, attrs):
        if tag == "a":
            self.targets.append(dict(attrs).get("href"))


def check_code_recovery(stack, base, operator_headers, issuer_headers, password):
    member_token = stack.login(password, MEMBER_ADDRESS)
    new_password = secrets.token_urlsafe(32) + "aA1!"
    with urlopen(Request(base + "/admin/password-clear", json.dumps({"addresses": [MEMBER_ADDRESS]}).encode(),
                         operator_headers), timeout=10):
        pass
    try:
        stack.login(password, MEMBER_ADDRESS)
    except HTTPError as error:
        notice = json.load(error)
        if error.code != 401 or notice.get("error") != "password_cleared" or notice["contact"]["address"] != ADMIN_ADDRESS:
            raise RuntimeError("the cleared account did not receive the configured recovery contact") from error
    else:
        raise RuntimeError("the cleared password still signed in")
    try:
        with urlopen(Request(base + "/auth/me", headers={"Authorization": f"Bearer {member_token}"}), timeout=10):
            pass
    except HTTPError as error:
        if error.code != 401:
            raise
    else:
        raise RuntimeError("the cleared account's previous session still worked")
    with urlopen(Request(base + "/reset-codes/" + MEMBER_ADDRESS, method="POST", headers=issuer_headers), timeout=10) as response:
        code = json.load(response)["code"]
    reset = {"address": MEMBER_ADDRESS, "code": code, "new_password": new_password}
    with urlopen(Request(base + "/auth/password-reset", json.dumps(reset).encode(),
                         {"Content-Type": "application/json"}), timeout=10):
        pass
    stack.login(new_password, MEMBER_ADDRESS)
    print("Verified administrator-assisted recovery, the recovery contact and previous session revocation.", flush=True)
    return new_password, member_token


def check_recovery_setting(stack, token, expected):
    url = f"http://127.0.0.1:{stack.port('web', 3100)}/api/auth/recovery-email"
    with urlopen(Request(url, headers={"Authorization": f"Bearer {token}"}), timeout=10) as response:
        if json.load(response) != {"recovery_email": expected}:
            raise RuntimeError("the mailbox recovery setting differs from the registered address")


def check_email_recovery(stack, base, password, check_browser):
    recovery = RECOVERY_ADDRESS
    token = stack.login(password, MEMBER_ADDRESS)
    check_recovery_setting(stack, token, None)
    headers = {"Authorization": f"Bearer {token}", "Content-Type": "application/json"}
    for path, payload in [
        ("/auth/confirm", {"password": password}),
        ("/auth/recovery-email", {"recovery_email": recovery}),
    ]:
        with urlopen(Request(base + path, json.dumps(payload).encode(), headers), timeout=10):
            pass

    check_recovery_setting(stack, token, recovery)
    public = {"Content-Type": "application/json"}
    claim = {"address": MEMBER_ADDRESS, "recovery_email": recovery}
    with urlopen(Request(base + "/auth/forgot-password", json.dumps(claim).encode(), public), timeout=10):
        pass
    raw = peer_message(stack, "Subject", "Password reset request")
    received = BytesParser(policy=policy.default).parsebytes(raw)
    if received["To"].addresses[0].addr_spec != recovery:
        raise RuntimeError("password reset mail did not reach the configured recovery address")
    verify_dkim(raw, stack.install)
    text = received.get_body(preferencelist=("plain",)).get_content()
    link, = [urlsplit(line.strip()) for line in text.splitlines() if line.strip().startswith("https://")]
    html = received.get_body(preferencelist=("html",))
    links = MailLinks()
    if html is not None:
        links.feed(html.get_content())
        links.close()
    if links.targets != [link.geturl()]:
        raise RuntimeError("HTML and plain-text recovery mail must link to the same reset form")
    # Compare with the operator's input so a dropped Compose setting fails the exercise.
    origin = stack.env.get("MAILRS_PUBLIC_BASE_URL") or "https://" + stack.env["MAILRS_HOSTNAME"]
    expected = urlsplit(origin.rstrip("/") + "/reset-password")
    if (link.scheme, link.netloc, link.path) != ("https", expected.netloc, expected.path):
        raise RuntimeError("password reset mail points to the wrong installation")
    reset_token, = parse_qs(link.query)["token"]
    new_password = secrets.token_urlsafe(32) + "aA1!"
    if check_browser:
        from self_host_browser import recover_in_browser
        recover_in_browser(stack, link.geturl(), MEMBER_ADDRESS, new_password)
    else:
        reset = {"token": reset_token, "new_password": new_password}
        with urlopen(Request(base + "/auth/reset-password", json.dumps(reset).encode(), public), timeout=10):
            pass
    stack.login(new_password, MEMBER_ADDRESS)
    print("Verified recovery through the registered address and the installation's reset link.", flush=True)
    return new_password
