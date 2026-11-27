"""Exercise certificate renewal and established client connections on a disposable installation."""

import imaplib
import runpy
import smtplib
import subprocess
import time
from pathlib import Path


def check_renewal(stack, tls, address, password, check_pop3=False):
    install = stack.install
    probe = runpy.run_path(str(Path(__file__).resolve().parents[1] / "deploy/self-host/check-mail-ports.py"))
    issued = install / "renewed.pem"
    key = install / "renewed.key"
    subprocess.run(["openssl", "req", "-new", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=localhost",
                    "-keyout", key, "-out", "renewed.csr"], cwd=install, check=True, capture_output=True)
    subprocess.run(["openssl", "x509", "-req", "-in", "renewed.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
                    "-days", "2", "-extfile", "leaf.ext", "-out", issued], cwd=install, check=True, capture_output=True)
    expected = probe["certificate_fingerprint"](issued)
    if expected == probe["certificate_fingerprint"](install / "certs/fullchain.pem"):
        raise RuntimeError("test certificate did not change")
    # Match the original fixture permissions even on hosts with a private umask.
    issued.chmod((install / "certs/fullchain.pem").stat().st_mode & 0o777)
    key.chmod((install / "certs/privkey.pem").stat().st_mode & 0o777)
    ports = {p: stack.port("core" if p in (993, 995) else "receiver", p) for p in probe["mail_ports"](check_pop3)}
    with imaplib.IMAP4_SSL("localhost", ports[993], ssl_context=tls, timeout=10) as imap, \
            smtplib.SMTP_SSL("localhost", ports[465], context=tls, timeout=10) as smtp:
        imap.login(address, password)
        smtp.login(address, password)
        key.replace(install / "certs/privkey.pem")
        issued.replace(install / "certs/fullchain.pem")
        deadline = time.monotonic() + 100
        while True:
            if imap.noop()[0] != "OK" or smtp.noop()[0] != 250:
                raise RuntimeError("an authenticated connection was interrupted during certificate renewal")
            try:
                for port, mapped in ports.items():
                    probe["check"]("mail.example.test", "127.0.0.1", port, tls,
                                   connect_port=mapped, expected=expected)
            except probe["CertificateMismatch"] as error:
                if time.monotonic() >= deadline:
                    raise RuntimeError(f"port {port} still serves the previous certificate") from error
                time.sleep(3)
                continue
            break
    print("The selected mail ports adopted the renewed certificate; authenticated IMAP and SMTP sessions survived.", flush=True)
