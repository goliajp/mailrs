"""Write an IMAP folder of attachment messages and verify every restored byte."""

from dataclasses import dataclass
from email import policy
from email.message import EmailMessage
import hashlib
import imaplib
import os
import re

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


def seed(stack, address, password, tls, count, *, create_folder=False):
    folder = CUSTOM_FOLDER if create_folder else "INBOX"
    digests = []
    total = 0
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=30) as imap:
        imap.login(address, password)
        if create_folder and imap.create(folder)[0] != "OK":
            raise RuntimeError("could not create the recovery sample folder over IMAP")
        if inventory(imap, folder)[1]:
            raise RuntimeError("expected an empty mailbox for the recovery sample")
        imap.close()
        for index in range(count):
            msg = EmailMessage(policy=policy.SMTP)
            msg["From"] = address
            msg["To"] = address
            msg["Message-ID"] = f"<recovery-{index}@example.test>"
            msg["Subject"] = f"Recovery sample {index}"
            msg.set_content("Attachment for recovery verification.")
            msg.add_attachment(os.urandom(192 * 1024), maintype="application",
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
    return Sample(validity, uids, dates, flags, digests, total, folder)


def verify(stack, address, password, tls, sample):
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=30) as imap:
        imap.login(address, password)
        if sample.folder == CUSTOM_FOLDER:
            status, rows = imap.list('""', sample.folder)
            if status != "OK" or not any(isinstance(row, bytes) and row.endswith(sample.folder.encode()) for row in rows):
                raise RuntimeError("restored client folder is missing from LIST")
        if inventory(imap, sample.folder) != (sample.uid_validity, sample.uids):
            raise RuntimeError("cold restore changed the sample folder's UIDVALIDITY or message UIDs")
        dates, flags = message_metadata(imap, sample.uids)
        if flags != sample.flags:
            raise RuntimeError("cold restore changed persistent flags or keywords on a sample message")
        if dates != sample.internal_dates:
            raise RuntimeError("cold restore changed a sample message's INTERNALDATE")
        if len(sample.uids) != len(sample.digests):
            raise RuntimeError("missing source message digests for the recovery sample")
        for uid, expected in zip(sample.uids, sample.digests):
            status, rows = imap.uid("FETCH", uid, "(BODY.PEEK[])")
            bodies = [row[1] for row in rows if isinstance(row, tuple)]
            if status != "OK" or len(bodies) != 1 or hashlib.sha256(bodies[0]).digest() != expected:
                raise RuntimeError(f"cold restore changed the message at UID {uid.decode()}")
    print(f"Verified {len(sample.uids)} restored UIDs, persistent flags, INTERNALDATE values and full-message SHA-256 digests.", flush=True)
