"""Write an IMAP folder of attachment messages and verify every restored byte."""

from dataclasses import dataclass
from email import policy
from email.message import EmailMessage
import hashlib
import imaplib
import os
import re

FOLDER = "INBOX"


@dataclass
class Sample:
    uid_validity: bytes
    uids: list[bytes]
    internal_dates: dict[bytes, bytes]
    digests: list[bytes]
    total_bytes: int


def inventory(imap):
    status, _ = imap.select(FOLDER, readonly=True)
    if status != "OK":
        raise RuntimeError("could not select the recovery sample folder")
    _, validity = imap.response("UIDVALIDITY")
    status, result = imap.uid("SEARCH", None, "ALL")
    if status != "OK" or not validity or not validity[0] or not result or result[0] is None:
        raise RuntimeError("could not read the recovery sample UID inventory")
    return validity[0], result[0].split()


def internal_dates(imap, uids):
    status, rows = imap.uid("FETCH", "1:*", "(UID INTERNALDATE)")
    dates = {}
    if status != "OK":
        raise RuntimeError("could not fetch recovery sample INTERNALDATE values")
    for row in rows:
        if not isinstance(row, bytes):
            continue
        uid = re.search(rb'\bUID (\d+)\b', row)
        date = re.search(rb'\bINTERNALDATE "([^"]+)"', row)
        if uid and date:
            dates[uid[1]] = date[1]
    if set(dates) != set(uids):
        raise RuntimeError("incomplete INTERNALDATE inventory for recovery sample")
    return dates


def seed(stack, address, password, tls, count):
    digests = []
    total = 0
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=30) as imap:
        imap.login(address, password)
        if inventory(imap)[1]:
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
            if imap.append(FOLDER, None, None, raw)[0] != "OK":
                raise RuntimeError(f"could not append recovery sample {index}")
            digests.append(hashlib.sha256(raw).digest())
            total += len(raw)
        validity, uids = inventory(imap)
        if len(uids) != count or len(set(uids)) != count:
            raise RuntimeError("source folder did not retain all recovery samples")
        dates = internal_dates(imap, uids)
    print(f"Stored {count} recovery messages ({total} RFC 5322 bytes).", flush=True)
    return Sample(validity, uids, dates, digests, total)


def verify(stack, address, password, tls, sample):
    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=30) as imap:
        imap.login(address, password)
        if inventory(imap) != (sample.uid_validity, sample.uids):
            raise RuntimeError("cold restore changed the sample folder's UIDVALIDITY or message UIDs")
        if internal_dates(imap, sample.uids) != sample.internal_dates:
            raise RuntimeError("cold restore changed a sample message's INTERNALDATE")
        if len(sample.uids) != len(sample.digests):
            raise RuntimeError("missing source message digests for the recovery sample")
        for uid, expected in zip(sample.uids, sample.digests):
            status, rows = imap.uid("FETCH", uid, "(BODY.PEEK[])")
            bodies = [row[1] for row in rows if isinstance(row, tuple)]
            if status != "OK" or len(bodies) != 1 or hashlib.sha256(bodies[0]).digest() != expected:
                raise RuntimeError(f"cold restore changed the message at UID {uid.decode()}")
    print(f"Verified {len(sample.uids)} restored UIDs, INTERNALDATE values and full-message SHA-256 digests.", flush=True)
