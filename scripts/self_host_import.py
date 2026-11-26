"""Verify MBOX migration through the web API and the receiving mailbox's IMAP view."""
from email import policy
from email.message import EmailMessage
from email.parser import BytesParser
import imaplib
import json
from urllib.request import Request, urlopen


def check_mbox_import(stack, address, password, token, tls):
    archive = bytearray()
    attachment = bytes(range(256))
    for label in ("read", "unread", "trash"):
        message = EmailMessage(policy=policy.SMTP)
        message["From"] = "erin@oldmail.net"
        message["To"] = address
        message["Subject"] = f"Migrated {label} message"
        message["Message-ID"] = f"<mbox-{label}@sender.example.test>"
        if label == "read":
            message["Status"] = "RO"
        else:
            message["X-Gmail-Labels"] = "Inbox,Unread" if label == "unread" else "Trash"
        message.set_content("An imported letter.")
        message.add_attachment(attachment, maintype="application", subtype="octet-stream",
                               filename="letter.bin")
        archive.extend(b"From erin@oldmail.net Sat Jan  3 12:00:00 2026\n")
        archive.extend(message.as_bytes())

    url = f"http://127.0.0.1:{stack.port('web', 3100)}/api/mail/import"
    for imported, duplicates in [(2, 0), (0, 2)]:
        req = Request(url, bytes(archive), {"Content-Type": "application/mbox",
                                           "Authorization": f"Bearer {token}"})
        with urlopen(req, timeout=45) as response:
            report = json.load(response)
        expected = {"imported": imported, "skipped_duplicate": duplicates, "skipped_junk_or_trash": 1,
                    "complete": True, "failed": 0, "held": 0, "too_large": 0}
        if any(report.get(key) != value for key, value in expected.items()):
            raise RuntimeError(f"unexpected MBOX import report: {report}")

    with imaplib.IMAP4_SSL("localhost", stack.port("core", 993), ssl_context=tls, timeout=10) as imap:
        imap.login(address, password)
        imap.select("INBOX", readonly=True)
        for label in ("read", "unread", "trash"):
            status, rows = imap.uid("SEARCH", None, "HEADER", "Message-ID", f"<mbox-{label}@sender.example.test>")
            if status != "OK" or len(rows[0].split()) != int(label != "trash"):
                raise RuntimeError(f"unexpected IMAP search result for imported {label} message")
            if label == "trash":
                continue
            status, fetched = imap.uid("FETCH", rows[0], "(FLAGS BODY.PEEK[])")
            if status != "OK" or not isinstance(fetched[0], tuple):
                raise RuntimeError(f"could not read imported {label} message")
            metadata, raw = fetched[0]
            if (b"\\Seen" in imaplib.ParseFlags(metadata)) != (label == "read"):
                raise RuntimeError(f"read state changed for imported {label} message: {metadata!r}")
            msg = BytesParser(policy=policy.default).parsebytes(raw)
            part, = msg.iter_attachments()
            if (msg.get_body().get_content().strip() != "An imported letter."
                    or part.get_filename() != "letter.bin" or part.get_payload(decode=True) != attachment):
                raise RuntimeError(f"content changed for imported {label} message")
    print("Verified MBOX import, retry, read state, body and binary attachments via IMAP.", flush=True)
