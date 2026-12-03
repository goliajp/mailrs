"""Exercise service consent on a cold installation and again on fresh volumes."""
import json
import time
import uuid
from email import policy
from email.parser import BytesParser

from self_host_peer import peer_message, verify_dkim
from urllib.error import HTTPError
from urllib.request import Request, urlopen


def request(stack, path, headers, method="GET", data=None, *, response_headers=None):
    origin = f"http://127.0.0.1:{stack.port('web', 3100)}"
    body = None if data is None else json.dumps(data).encode()
    with urlopen(Request(origin + path, body, headers, method=method), timeout=15) as response:
        if response_headers is not None:
            response_headers.update((k.lower(), v) for k, v in response.headers.items())
        raw = response.read()
        return json.loads(raw) if raw else None


def bearer(token):
    return {"Authorization": f"Bearer {token}", "Content-Type": "application/json"}


def grant(stack, owner, service):
    grant_id = str(uuid.uuid4())
    path = "/api/auth/service-grants/" + grant_id
    result = request(stack, path, owner, "PUT", {
        "service_id": service, "actions": ["list_conversations"], "expires_at": int(time.time()) + 86400,
    })
    if result["status"] != "active" or result["id"] != grant_id:
        raise RuntimeError("New mailbox consent was not active")
    secret = request(stack, path + "/credential", owner, "POST", {})["secret"]
    rows = request(stack, "/api/conversations", bearer(secret))
    if not isinstance(rows, list) or any(row["snippet"] for row in rows):
        raise RuntimeError("List-only service did not receive mailbox metadata")
    return grant_id, secret


def before_backup(stack, admin_headers, token, password):
    service = str(uuid.uuid4())
    request(stack, "/api/management/services/" + service, admin_headers, "PUT", {"name": "Backup rehearsal"})
    owner = bearer(token)
    request(stack, "/api/auth/confirm", owner, "POST", {"password": password})
    grant_id, secret = grant(stack, owner, service)
    return service, grant_id, secret


def after_restore(stack, token, password, saved):
    service, grant_id, old_secret = saved
    try:
        request(stack, "/api/conversations", bearer(old_secret))
    except HTTPError as error:
        if error.code != 401:
            raise
    else:
        raise RuntimeError("Restored installation accepted a pre-backup service credential")
    owner = bearer(token)
    rows = request(stack, "/api/auth/service-grants", owner)["items"]
    if not any(row["id"] == grant_id and row["service_id"] == service and row["status"] == "restored" for row in rows):
        raise RuntimeError("Restored mailbox did not retain the invalidated consent")
    request(stack, "/api/auth/confirm", owner, "POST", {"password": password})
    grant(stack, owner, service)
    print("Verified restored consent history, rejection of the old credential and fresh owner consent.", flush=True)

def signed_alias(stack, headers, token, password, mailbox, service):
    """Verify both grants against the signed message a separate SMTP peer receives."""
    owner = bearer(token)
    sender = "ada@" + mailbox.rsplit("@", 1)[1]
    recipient = "sender@sender.example.test"
    management_path = "/api/admin/accounts/" + mailbox + "/send-as"
    original = request(stack, management_path, headers)
    request(stack, "/api/admin/aliases", headers, "POST", {"source_address": sender, "target_address": mailbox})
    request(stack, management_path, headers, "PUT", {"send_as": [*original["send_as"], sender]})
    request(stack, "/api/auth/confirm", owner, "POST", {"password": password})
    path = "/api/auth/service-grants/" + str(uuid.uuid4())
    consent = request(stack, path, owner, "PUT", {"service_id": service, "actions": ["send_mail"],
            "send_as": [sender], "expires_at": int(time.time()) + 600})
    credential = request(stack, path + "/credential", owner, "POST", {})
    secret = credential["secret"]
    parent = "<" + str(uuid.uuid4()) + "@sender.example.test>"
    mail = {"from": "Ada <" + sender + ">", "to": [recipient], "subject": "Service sender rehearsal",
            "in_reply_to": parent, "body": "Sent by Ada."}
    receipt_headers = {}
    result = request(stack, "/api/mail/send", bearer(secret), "POST", mail, response_headers=receipt_headers)
    request_id = uuid.UUID(receipt_headers["x-request-id"])
    rows = request(stack, "/api/admin/audit-log?action=mail.send.service&actor=" + service, headers)["items"]
    matching = [row for row in rows if row["target"] == result["message_id"]]
    if len(matching) != 1 or request_id.version != 4:
        raise RuntimeError("Could not correlate the service receipt with a unique audit record")
    detail = json.loads(matching[0]["detail"])
    expected = {"request_id": str(request_id), "credential_id": credential["credential_id"],
                "grant_id": consent["id"], "mailbox_id": consent["owner"]["mailbox_id"], "from": mail["from"]}
    if any(detail.get(field) != value for field, value in expected.items()):
        raise RuntimeError("Service receipt and sender authorization differ from the installation audit")
    raw = peer_message(stack, "MessageID", result["message_id"].strip("<>"))
    received = BytesParser(policy=policy.default).parsebytes(raw)
    authors = received["From"].addresses
    checks = {
        "From address": len(authors) == 1 and authors[0].addr_spec == sender,
        "From display name": len(authors) == 1 and authors[0].display_name == "Ada",
        "To": len(received["To"].addresses) == 1 and received["To"].addresses[0].addr_spec == recipient,
        "In-Reply-To": received["In-Reply-To"] == parent,
        "References": received["References"] == parent,
    }
    failed = [name for name, ok in checks.items() if not ok]
    if failed:
        raise RuntimeError("Service mail changed the following header fields: " + ", ".join(failed))
    verify_dkim(raw, stack.install)
    request(stack, management_path, headers, "PUT", original)
    try:
        request(stack, "/api/mail/send", bearer(secret), "POST", mail)
    except HTTPError as error:
        if error.code != 403:
            raise
    else:
        raise RuntimeError("Service could still use a withdrawn sender address")
    request(stack, path, owner, "DELETE")
    request(stack, "/api/admin/aliases/" + sender, headers, "DELETE")
    print("Verified the service's signed alias mail at the peer and immediate withdrawal of the sender grant.")
