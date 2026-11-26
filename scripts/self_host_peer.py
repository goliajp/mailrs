"""Inspect the message received by the installation exercise's isolated SMTP peer."""
from email import policy
from email.parser import BytesParser
import json
import shlex
import time
from urllib.request import urlopen


def verify_dkim(raw, install):
    import dkim

    owner, dns_class, kind, *pieces = shlex.split((install / "published-dkim.txt").read_text())
    if dns_class != "IN" or kind != "TXT" or not pieces or any(len(p) > 255 for p in pieces):
        raise RuntimeError("setup printed an invalid DKIM TXT record")
    record = "".join(pieces).encode("ascii")

    def lookup(name, timeout=5):
        if name.lower().rstrip(b".") == owner.lower().rstrip(".").encode("ascii"):
            return record
        return None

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
