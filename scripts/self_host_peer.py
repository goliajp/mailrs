"""Inspect the message received by the installation exercise's isolated SMTP peer."""
from email import policy
from email.parser import BytesParser
import json
import re
import shlex
import time
from urllib.request import Request, urlopen


def signing_dns(install):
    owner, dns_class, kind, *pieces = shlex.split((install / "published-dkim.txt").read_text())
    if dns_class != "IN" or kind != "TXT" or not pieces or any(len(p) > 255 for p in pieces):
        raise RuntimeError("setup printed an invalid DKIM TXT record")
    record = "".join(pieces).encode("ascii")

    def lookup(name, timeout=5):
        if name.lower().rstrip(b".") == owner.lower().rstrip(".").encode("ascii"):
            return record
        return None

    return lookup


def verify_dkim(raw, install):
    import dkim

    lookup = signing_dns(install)
    if not dkim.verify(raw, dnsfunc=lookup):
        raise RuntimeError("the peer could not verify the signature with mail._domainkey.example.test")
    changed = raw + b"Changed after delivery.\r\n"
    if dkim.verify(changed, dnsfunc=lookup):
        raise RuntimeError("the signature accepted a changed message body")
    print("Peer verified DKIM for example.test and rejected a changed body.", flush=True)


def peer_message(stack, field, value):
    api = f"http://127.0.0.1:{stack.port('peer', 8025)}/api/v1"
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
        with urlopen(api + "/messages", timeout=5) as response:
            messages = json.load(response)["messages"]
        if field == "MessageID":
            matches = [entry for entry in messages if entry[field].strip("<>") == value]
            if len(matches) > 1:
                raise RuntimeError(f"the SMTP peer received {len(matches)} copies of Message-ID {value}")
        else:
            matches = [entry for entry in messages if entry[field] == value]
        if matches:
            with urlopen(api + "/message/" + matches[0]["ID"] + "/raw", timeout=5) as response:
                return response.read()
        time.sleep(1)
    stack.compose("logs", "--no-color", "--tail", "80", "sender", "peer")
    raise RuntimeError(f"the SMTP peer did not receive the message with {field} {value}")


def verify_mobile_submission(stack, platform, sender):
    raw = peer_message(stack, "Subject", f"Sent from {platform}")
    received = BytesParser(policy=policy.default).parsebytes(raw)
    body = received.get_body(preferencelist=("plain", "html"))
    if (received["From"].addresses[0].addr_spec != sender
            or received["To"].addresses[0].addr_spec != "sender@sender.example.test"
            or body is None or "Mailbox setup confirmed." not in body.get_content()):
        raise RuntimeError(f"the {platform} submission changed before delivery")
    verify_dkim(raw, stack.install)
    print(f"Verified delivery of the message composed in the {platform} app.", flush=True)


def check_forwarding(stack, token, password, deliver):
    """Approve forwarding at the destination and verify what the peer receives."""
    import dkim

    base = f"http://127.0.0.1:{stack.port('web', 3100)}/api/"

    def request(path, method, payload=None):
        body = json.dumps(payload).encode() if payload is not None else None
        headers = {"Authorization": "Bearer " + token, "Content-Type": "application/json"}
        with urlopen(Request(base + path, body, headers, method=method), timeout=10) as response:
            return response.read()

    settings = "settings/forwarding"
    target = "copy@sender.example.test"
    request("auth/confirm", "POST", {"password": password})
    request(settings, "POST", {"address": target, "keep_copy": True})
    notice = BytesParser(policy=policy.default).parsebytes(peer_message(stack, "Subject", "Confirm mail forwarding"))
    body = notice.get_body(preferencelist=("plain",))
    code = re.search(r"mail settings: (\S+)", body.get_content()) if body else None
    if not code or notice["To"].addresses[0].addr_spec != target:
        raise RuntimeError("the destination did not receive its forwarding confirmation")
    request(settings + "/verify", "POST", {"code": code[1]})
    try:
        message_id = "<verified-forward@sender.example.test>"
        deliver(message_id)
        raw = peer_message(stack, "MessageID", message_id.strip("<>"))
        verify_dkim(raw, stack.install)
        verdict, chain, _ = dkim.arc_verify(raw, dnsfunc=signing_dns(stack.install))
        if verdict != b"pass" or len(chain) != 1:
            raise RuntimeError("the forwarded message did not have a valid first-hop ARC chain")
    finally:
        request(settings, "DELETE")
    if json.loads(request(settings, "GET"))["address"]:
        raise RuntimeError("the mailbox still forwards after stopping forwarding")
    print("Verified the retained inbox copy, forwarded DKIM and ARC signatures, and disabled forwarding.", flush=True)
