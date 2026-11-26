"""Inspect the message received by the installation exercise's isolated SMTP peer."""
import base64
from email import policy
from email.parser import BytesParser
import json
import subprocess
import time
from urllib.request import urlopen


def verify_dkim(raw, install):
    import dkim

    key = subprocess.run(["openssl", "pkey", "-in", install / "dkim/mail.key", "-pubout", "-outform", "DER"],
              check=True, capture_output=True).stdout
    record = b"v=DKIM1; k=rsa; p=" + base64.b64encode(key)

    def lookup(name, timeout=5):
        if name.lower().rstrip(b".") == b"mail._domainkey.example.test":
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
        for entry in messages:
            actual = entry[field]
            if field == "MessageID":
                actual = actual.strip("<>")
            if actual == value:
                with urlopen(api + "/message/" + entry["ID"] + "/raw", timeout=5) as response:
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
