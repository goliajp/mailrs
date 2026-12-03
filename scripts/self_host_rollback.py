"""Reconcile a known post-upgrade delivery on an isolated rollback mailbox."""
from dataclasses import dataclass
from email.parser import BytesHeaderParser
import re


@dataclass(frozen=True)
class Delivery:
    body: bytes
    flags: tuple[bytes, ...]
    date: str


def find_delivery(imap, message_id):
    status, data = imap.uid("SEARCH", None, "HEADER", "Message-ID", message_id)
    if status != "OK":
        raise RuntimeError("Cannot inventory the rollback mailbox")
    uids = data[0].split()
    if not uids:
        return None
    if len(uids) != 1:
        raise RuntimeError("Ambiguous post-upgrade delivery")
    status, rows = imap.uid("FETCH", uids[0], "(FLAGS INTERNALDATE BODY.PEEK[])")
    if status != "OK":
        raise RuntimeError("Cannot read the rollback delivery")
    literals = [row for row in rows if isinstance(row, tuple)]
    if len(literals) != 1:
        raise RuntimeError("Expected one complete message literal")
    # IMAP servers may return FLAGS and INTERNALDATE after the body literal.
    metadata = b" ".join(row[0] if isinstance(row, tuple) else row for row in rows if row)
    date = re.search(rb'\bINTERNALDATE ("[^"]+")', metadata, re.IGNORECASE)
    flags_field = re.search(rb"\bFLAGS\s+\(([^)]*)\)", metadata, re.IGNORECASE)
    if not date or not flags_field:
        raise RuntimeError("Post-upgrade delivery lacks its date or flags")
    body = literals[0][1]
    # SEARCH HEADER is a substring query. Only replay the exact inventoried message.
    ids = BytesHeaderParser().parsebytes(body).get_all("Message-ID", [])
    if len(ids) != 1 or ids[0].strip() != message_id:
        raise RuntimeError("Rollback search returned a different Message-ID")
    flags = tuple(sorted(f for f in flags_field[1].split() if f.lower() != b"\\recent"))
    return Delivery(body, flags, date[1].decode("ascii"))


def reconcile_delivery(imap, folder, message_id, saved):
    if imap.select(folder)[0] != "OK":
        raise RuntimeError("Cannot select rollback target folder")
    current = find_delivery(imap, message_id)
    if current is None:
        flags = "(" + b" ".join(saved.flags).decode("ascii") + ")"
        if imap.append(folder, flags, saved.date, saved.body)[0] != "OK":
            raise RuntimeError("Cannot restore post-upgrade delivery")
        current = find_delivery(imap, message_id)
    if current != saved:
        raise RuntimeError("Rollback did not preserve message content, flags and internal date")


def revoke_session(stack, owner_token, session_token, session_id):
    """Apply one owner-scoped revocation and require immediate loss of access."""
    from urllib.error import HTTPError
    from self_host_service_consent import bearer, request

    try:
        request(stack, "/api/auth/sessions/" + session_id, bearer(owner_token), "DELETE")
    except HTTPError as error:
        if error.code != 404:
            raise
    try:
        request(stack, "/api/auth/me", bearer(session_token))
    except HTTPError as error:
        if error.code == 401:
            return
        raise
    raise RuntimeError("Mailbox session survived replay of its revocation")
