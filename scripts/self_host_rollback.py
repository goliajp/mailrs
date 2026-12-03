"""Reconcile a known post-upgrade delivery on an isolated rollback mailbox."""
from dataclasses import dataclass
from datetime import datetime
from email.parser import BytesHeaderParser
from hashlib import sha256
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


def restore_delivery_file(stack, address, saved):
    """Restore an inventoried delivery to a stopped, isolated rollback project."""
    local, domain = address.split("@")
    if not all(re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.+-]*", part) for part in (local, domain)):
        raise ValueError("Invalid rollback mailbox")
    digest = sha256(saved.body).hexdigest()
    timestamp = int(datetime.strptime(saved.date.strip('" '), "%d-%b-%Y %H:%M:%S %z").timestamp())
    stack.compose("run", "--rm", "--no-deps", "-T", "--entrypoint", "sh", "core", "-ec", """
        cd "${MAILRS_MAILDIR:?}/$1/$2"
        id="$3.rollback.$4"
        for file in "new/$id" "cur/$id" "cur/$id:2,"*; do
            [ -f "$file" ] || continue
            printf '%s  %s\n' "$4" "$file" | sha256sum --check --status
            exit
        done
        umask 077
        temp=$(mktemp tmp/rollback.XXXXXXXX)
        trap 'rm -f "$temp"' EXIT
        cat > "$temp"
        printf '%s  %s\n' "$4" "$temp" | sha256sum --check --status
        touch -d "@$3" "$temp"
        sync -f "$temp"
        ln "$temp" "new/$id"
        sync -f new
    """, "restore-delivery", domain, local, str(timestamp), digest, input=saved.body)


def reconcile_delivery(imap, folder, message_id, saved):
    if imap.select(folder)[0] != "OK":
        raise RuntimeError("Cannot select rollback target folder")
    current = find_delivery(imap, message_id)
    if current is None or current.body != saved.body:
        raise RuntimeError("Rollback did not restore the exact RFC 5322 bytes")
    if current.date != saved.date:
        raise RuntimeError("Rollback did not preserve the delivery's internal date")
    if current.flags != saved.flags:
        status, data = imap.uid("SEARCH", None, "HEADER", "Message-ID", message_id)
        if status != "OK" or len(data[0].split()) != 1:
            raise RuntimeError("Cannot identify the delivery to restore its flags")
        flags = "(" + b" ".join(saved.flags).decode("ascii") + ")"
        if imap.uid("STORE", data[0].strip(), "FLAGS.SILENT", flags)[0] != "OK":
            raise RuntimeError("Cannot restore the delivery's flags")
    if find_delivery(imap, message_id) != saved:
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
