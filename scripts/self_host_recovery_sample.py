"""Write an IMAP folder of attachment messages and verify every restored byte."""

from contextlib import closing
from dataclasses import dataclass, replace
from email import policy
from email.message import EmailMessage
import hashlib
import imaplib
import json
import mailbox
import os
import re
import shutil
import tempfile
from email.parser import BytesParser
from pathlib import Path
from urllib.request import Request, urlopen

CUSTOM_FOLDER = '"Project receipts"'
SAMPLE_FLAGS = ((), (br"\Seen",), (br"\Flagged",), (br"\Seen", br"\Flagged"))


@dataclass
class Sample:
    uid_validity: bytes
    uids: list[bytes]
    internal_dates: dict[bytes, bytes]
    flags: dict[bytes, set[bytes]]
    digests: list[bytes]
    total_bytes: int
    folder: str
    attachments: dict[str, bytes]

    @property
    def unread(self):
        return sum(br"\seen" not in flags for flags in self.flags.values())


def report(samples):
    main = samples[0]
    return {
        "sample_folder": main.folder.strip('"'),
        "sample_messages": len(main.uids),
        "sample_message_bytes": main.total_bytes,
        "verified_folders": {
            sample.folder.strip('"'): {
                "messages": len(sample.uids),
                "unread": sample.unread,
                "message_bytes": sample.total_bytes,
            }
            for sample in samples
        },
    }


def inventory(imap, folder):
    status, _ = imap.select(folder, readonly=True)
    if status != "OK":
        raise RuntimeError("could not select the recovery sample folder")
    _, validity = imap.response("UIDVALIDITY")
    status, result = imap.uid("SEARCH", None, "ALL")
    if status != "OK" or not validity or not validity[0] or not result or result[0] is None:
        raise RuntimeError("could not read the recovery sample UID inventory")
    return validity[0], result[0].split()


def message_metadata(imap, uids):
    status, rows = imap.uid("FETCH", "1:*", "(UID INTERNALDATE FLAGS)")
    dates = {}
    flags = {}
    if status != "OK":
        raise RuntimeError("could not fetch recovery sample dates and flags")
    for row in rows:
        if not isinstance(row, bytes):
            continue
        uid = re.search(rb'\bUID (\d+)\b', row)
        date = re.search(rb'\bINTERNALDATE "([^"]+)"', row)
        listed = re.search(rb'\bFLAGS \(([^)]*)\)', row, re.IGNORECASE)
        if uid and date and listed:
            flags[uid[1]] = {flag.lower() for flag in listed[1].split()} - {br"\recent"}
            dates[uid[1]] = date[1]
    if set(dates) != set(uids):
        raise RuntimeError("incomplete dates or flags for recovery sample")
    return dates, flags


def confirm_flags(uids, flags):
    for index, uid in enumerate(uids):
        expected = {flag.lower() for flag in SAMPLE_FLAGS[index % len(SAMPLE_FLAGS)]}
        system_flags = {flag for flag in flags[uid] if flag.startswith(b"\\")}
        if system_flags != expected:
            raise RuntimeError(f"unexpected persistent flags on recovery sample UID {uid.decode()}")


def seed(stack, address, password, tls, count, *, folder="INBOX"):
    sample_id = os.urandom(12).hex()
    digests = []
    attachments = {}
    total = 0
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=30) as imap:
        imap.login(address, password)
        if folder != "INBOX" and imap.create(folder)[0] != "OK":
            raise RuntimeError("could not create the recovery sample folder over IMAP")
        if inventory(imap, folder)[1]:
            raise RuntimeError("expected an empty mailbox for the recovery sample")
        imap.close()
        for index in range(count):
            msg = EmailMessage(policy=policy.SMTP)
            msg["From"] = address
            msg["To"] = address
            msg["Message-ID"] = f"<recovery-{sample_id}-{index}@example.test>"
            msg["Subject"] = f"Recovery sample {index}"
            msg.set_content("Attachment for recovery verification.")
            attachment = os.urandom(192 * 1024)
            attachments[str(msg["Message-ID"])] = hashlib.sha256(attachment).digest()
            msg.add_attachment(attachment, maintype="application",
                               subtype="octet-stream", filename=f"sample-{index}.bin")
            raw = msg.as_bytes()
            flags = b"(" + b" ".join(SAMPLE_FLAGS[index % len(SAMPLE_FLAGS)]) + b")"
            if imap.append(folder, flags.decode("ascii"), None, raw)[0] != "OK":
                raise RuntimeError(f"could not append recovery sample {index}")
            digests.append(hashlib.sha256(raw).digest())
            total += len(raw)
        validity, uids = inventory(imap, folder)
        if len(uids) != count or len(set(uids)) != count:
            raise RuntimeError("source folder did not retain all recovery samples")
        dates, flags = message_metadata(imap, uids)
        confirm_flags(uids, flags)
    print(f"Stored {count} recovery messages in {folder} ({total} RFC 5322 bytes).", flush=True)
    return Sample(validity, uids, dates, flags, digests, total, folder, attachments)


def rename_parent(stack, address, password, tls, sample):
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=30) as imap:
        imap.login(address, password)
        if imap.rename('"Project mail"', '"Filed mail"')[0] != "OK":
            raise RuntimeError("could not rename the recovery sample parent over IMAP")
    return replace(sample, folder='"Filed mail/Receipts"')


def check_deleted_parent(imap):
    parent = '"Filed mail"'
    status, rows = imap.list('""', parent)
    if status != "OK" or not any(isinstance(row, bytes) and row.endswith(parent.encode())
                                 and br"\noselect" in row.lower() for row in rows):
        raise RuntimeError("expected an unselectable parent for the surviving subfolder")
    if imap.select(parent, readonly=True)[0] != "NO":
        raise RuntimeError("deleted parent is still selectable")


def delete_parent(stack, address, password, tls, child):
    parent = '"Filed mail"'
    original = seed(stack, address, password, tls, 1, folder=parent)
    port = stack.port("core", 993)
    with imaplib.IMAP4_SSL("localhost", port, ssl_context=tls, timeout=30) as imap, \
            imaplib.IMAP4_SSL("localhost", port, ssl_context=tls, timeout=30) as selected:
        imap.login(address, password)
        inventory(imap, child.folder)
        if imap.uid("COPY", child.uids[0], parent)[0] != "OK" or len(inventory(imap, parent)[1]) != 2:
            raise RuntimeError("could not prepare the parent with a unique message and a copied message")
        imap.close()
        selected.login(address, password)
        if selected.select(parent)[0] != "OK":
            raise RuntimeError("second client could not select the original folder for writing")
        if imap.delete(parent)[0] != "OK":
            raise RuntimeError("could not delete the personal parent folder")
        check_deleted_parent(imap)

        replacement = seed(stack, address, password, tls, 1, folder=parent)
        if replacement.uid_validity == original.uid_validity:
            raise RuntimeError("recreated folder reused the deleted folder's UIDVALIDITY")
        try:
            # Sequence number 1 exists in both folders. A stale selection must
            # never resolve it against the replacement, even if UIDs differ.
            selected.store("1", "+FLAGS", r"(\Flagged)")
        except imaplib.IMAP4.abort:
            pass  # Closing the session when its selected folder disappears is valid.
        verify(stack, address, password, tls, replacement)
        if imap.delete(parent)[0] != "OK":
            raise RuntimeError("could not delete the replacement folder")
        check_deleted_parent(imap)
    print("A stale IMAP selection could not change mail in a recreated folder.", flush=True)


def verify(stack, address, password, tls, sample):
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=30) as imap:
        imap.login(address, password)
        if sample.folder != "INBOX":
            status, rows = imap.list('""', sample.folder)
            if status != "OK" or not any(isinstance(row, bytes) and row.endswith(sample.folder.encode()) for row in rows):
                raise RuntimeError("sample folder is missing from LIST")
        if inventory(imap, sample.folder) != (sample.uid_validity, sample.uids):
            raise RuntimeError("sample folder UIDVALIDITY or message UIDs differ from the source")
        dates, flags = message_metadata(imap, sample.uids)
        if flags != sample.flags:
            raise RuntimeError("sample flags or keywords differ from the source")
        if dates != sample.internal_dates:
            raise RuntimeError("sample INTERNALDATE differs from the source")
        if len(sample.uids) != len(sample.digests):
            raise RuntimeError("missing source message digests for the recovery sample")
        for uid, expected in zip(sample.uids, sample.digests):
            status, rows = imap.uid("FETCH", uid, "(BODY.PEEK[])")
            bodies = [row[1] for row in rows if isinstance(row, tuple)]
            if status != "OK" or len(bodies) != 1 or hashlib.sha256(bodies[0]).digest() != expected:
                raise RuntimeError(f"message content differs from the source at UID {uid.decode()}")
    print(f"Verified {len(sample.uids)} message UIDs, persistent flags, INTERNALDATE values and full-message SHA-256 digests.", flush=True)

def verify_export(stack, address, password, samples):
    base = f"http://127.0.0.1:{stack.port('web', 3100)}/api"
    headers = {"Authorization": "Bearer " + stack.login(password, address)}
    confirm = Request(base + "/auth/confirm", json.dumps({"password": password}).encode(),
                      {**headers, "Content-Type": "application/json"})
    with urlopen(confirm, timeout=15) as response:
        if response.status != 204:
            raise RuntimeError("export confirmation failed")
    expected = {mid: digest for sample in samples for mid, digest in sample.attachments.items()}
    with tempfile.TemporaryDirectory() as scratch:
        path = Path(scratch) / "export.mbox"
        with urlopen(Request(base + "/mail/export", headers=headers), timeout=60) as response, path.open("wb") as out:
            shutil.copyfileobj(response, out)
        with closing(mailbox.mbox(path, create=False)) as box:
            for key in box.iterkeys():
                message = BytesParser(policy=policy.default).parsebytes(box.get_bytes(key))
                mid = str(message["Message-ID"])
                parts = list(message.iter_attachments())
                if len(parts) != 1 or expected.pop(mid, None) != hashlib.sha256(parts[0].get_payload(decode=True)).digest():
                    raise RuntimeError("MBOX export contained an unexpected message or attachment")
    if expected:
        raise RuntimeError("MBOX export omitted mail from the restored folders")
    print("Verified dotted and nested folder attachments in the MBOX export.", flush=True)


def verify_mailbox_sample(stack, address, password, tls, samples, *, deleted_parent=False):
    for sample in samples:
        verify(stack, address, password, tls, sample)
    if deleted_parent:
        with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=30) as imap:
            imap.login(address, password)
            check_deleted_parent(imap)
    if len(samples) > 1:
        verify_export(stack, address, password, samples)
