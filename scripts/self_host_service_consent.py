"""Exercise service consent on a cold installation and again on fresh volumes."""
import json
import time
import uuid
from urllib.error import HTTPError
from urllib.request import Request, urlopen


def request(stack, path, headers, method="GET", data=None):
    origin = f"http://127.0.0.1:{stack.port('web', 3100)}"
    body = None if data is None else json.dumps(data).encode()
    with urlopen(Request(origin + path, body, headers, method=method), timeout=15) as response:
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
