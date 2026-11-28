"""Exercise the web and native draft request formats against an installed mailbox."""
import json
import secrets
from urllib.request import Request, urlopen


FILE = bytes(range(256))
BODY = "Delivery notes\n\n\n---\n\n\n📬"
LAYOUT = [{"type": "text", "utf16_length": 14}, {"type": "divider"}, {"type": "text", "utf16_length": 2}]


WEB_FIELDS = {"subject": "Delivery notes", "to": "reader@example.test"}
NATIVE_FIELDS = {"subject": "Updated delivery notes", "to": "dispatch@example.test"}


def api(base, token, path, data=None, content_type="application/json"):
    headers = {"Authorization": f"Bearer {token}"}
    if data is not None:
        headers["Content-Type"] = content_type
    with urlopen(Request(base + path, data, headers), timeout=15) as response:
        return response.read()


def read_draft(base, token, draft_id):
    rows = json.loads(api(base, token, "/drafts?with_attachments=true"))
    matches = [row for row in rows if row["id"] == draft_id]
    if len(matches) != 1:
        raise RuntimeError("expected the saved draft exactly once")
    return matches[0]


def verify_draft(stack, token, draft_id, attachment, fields):
    base = f"http://127.0.0.1:{stack.port('web', 3100)}/api/mail"
    draft = read_draft(base, token, draft_id)
    expected = {**fields, "body": BODY,
                "body_layout": LAYOUT, "attachments": [attachment]}
    changed = [key for key, value in expected.items() if draft.get(key) != value]
    if changed:
        raise RuntimeError(f"reopened draft {draft_id} differs in {', '.join(changed)}")
    if api(base, token, "/draft-attachments/" + attachment["blob_id"]) != FILE:
        raise RuntimeError("the reopened draft attachment changed")


def create_web_draft(stack, token):
    base = f"http://127.0.0.1:{stack.port('web', 3100)}/api/mail"
    boundary = secrets.token_hex(24)
    part = (f'--{boundary}\r\nContent-Disposition: form-data; name="file"; filename="notes.bin"\r\n'
            'Content-Type: application/octet-stream\r\n\r\n').encode()
    upload = api(base, token, "/draft-attachments", part + FILE + f"\r\n--{boundary}--\r\n".encode(),
                 f"multipart/form-data; boundary={boundary}")
    attachment = json.loads(upload)
    if (attachment["name"], attachment["content_type"], attachment["size"]) != (
            "notes.bin", "application/octet-stream", len(FILE)):
        raise RuntimeError("the uploaded file has unexpected metadata")
    web = {**WEB_FIELDS, "body": BODY,
           "body_layout": LAYOUT, "attachments": [attachment]}
    draft_id = json.loads(api(base, token, "/drafts", json.dumps(web).encode()))["id"]
    verify_draft(stack, token, draft_id, attachment, WEB_FIELDS)
    return draft_id, attachment


def edit_native_draft(stack, token, draft_id, attachment):
    base = f"http://127.0.0.1:{stack.port('web', 3100)}/api/mail"
    # Native editors read the server body and attachment list but send no editor boundaries.
    saved = read_draft(base, token, draft_id)
    native = {"id": draft_id, **NATIVE_FIELDS,
              "body": saved["body"], "attachments": saved["attachments"]}
    updated = json.loads(api(base, token, "/drafts", json.dumps(native).encode()))
    if updated["id"] != draft_id:
        raise RuntimeError("editing the draft created a second draft")
    verify_draft(stack, token, draft_id, attachment, NATIVE_FIELDS)
    print("Verified a web draft after a native-format edit, including layout and attachment bytes.", flush=True)
