#!/usr/bin/env python3
"""Check the mail protocols and certificates on each address of a Mailrs hostname."""

import argparse
import hashlib
from pathlib import Path
import smtplib
import socket
import ssl
import sys


PORTS = {25: "SMTP STARTTLS", 465: "SMTP TLS", 587: "submission STARTTLS", 993: "IMAPS"}


class AddressSMTP(smtplib.SMTP):
    """Dial one resolved address while checking TLS against the public hostname."""

    def __init__(self, host, address, port, context, implicit_tls):
        self.address = address
        self.context = context
        self.implicit_tls = implicit_tls
        super().__init__(host, port, local_hostname="probe.invalid", timeout=8)

    def _get_socket(self, host, port, timeout):
        sock = socket.create_connection((self.address, port), timeout)
        if self.implicit_tls:
            return self.context.wrap_socket(sock, server_hostname=host)
        return sock


def certificate_fingerprint(path):
    # A full chain starts with the leaf. The other certificates can change
    # independently, and the peer supplies its leaf in DER form.
    pem, end, _ = path.read_text(encoding="ascii").partition("-----END CERTIFICATE-----")
    if not end:
        raise ValueError(f"no PEM certificate found in {path}")
    return hashlib.sha256(ssl.PEM_cert_to_DER_cert(pem + end)).hexdigest()


class CertificateMismatch(ValueError):
    """The trusted peer served a different leaf from the expected certificate."""


def checked_version(tls, expected):
    if expected is not None:
        actual = hashlib.sha256(tls.getpeercert(binary_form=True)).hexdigest()
        if actual != expected:
            raise CertificateMismatch(f"leaf certificate SHA-256 {actual}; expected {expected}")
    return tls.version()


def check(host, address, service, context, *, connect_port=None, expected=None):
    port = service if connect_port is None else connect_port
    if service == 993:
        with socket.create_connection((address, port), timeout=8) as tcp:
            with context.wrap_socket(tcp, server_hostname=host) as tls:
                with tls.makefile("rb") as stream:
                    if not stream.readline(8192).upper().startswith(b"* OK "):
                        raise ValueError("missing IMAP greeting")
                return checked_version(tls, expected)

    smtp = AddressSMTP(host, address, port, context, implicit_tls=service == 465)
    try:
        if smtp.ehlo()[0] != 250:
            raise ValueError("SMTP EHLO failed")
        if service != 465:
            smtp.starttls(context=context)
            if smtp.ehlo()[0] != 250:
                raise ValueError("SMTP EHLO after STARTTLS failed")
        if service in (465, 587):
            mechanisms = smtp.esmtp_features.get("auth", "").upper().split()
            if not {"PLAIN", "LOGIN"}.intersection(mechanisms):
                raise ValueError("submission does not advertise password authentication over TLS")
        return checked_version(smtp.sock, expected)
    finally:
        smtp.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("hostname", help="public mail hostname, for example mail.example.org")
    parser.add_argument("--expect-cert", type=Path, metavar="FULLCHAIN.PEM",
                        help="require every port and address to serve this leaf certificate")
    args = parser.parse_args()
    try:
        expected = certificate_fingerprint(args.expect_cert) if args.expect_cert else None
    except (ValueError, OSError) as error:
        parser.error(str(error))
    try:
        records = socket.getaddrinfo(args.hostname, None, type=socket.SOCK_STREAM)
        context = ssl.create_default_context()
    except OSError as error:
        parser.exit(1, f"{args.hostname}: {error}\n")

    failed = False
    for address in dict.fromkeys(record[4][0] for record in records):
        for port, protocol in PORTS.items():
            label = f"{args.hostname}  {address}  {port} {protocol}"
            try:
                version = check(args.hostname, address, port, context, expected=expected)
                print(f"OK    {label}  {version}", flush=True)
            except (OSError, ValueError, smtplib.SMTPException) as error:
                print(f"FAIL  {label}  {error}", file=sys.stderr, flush=True)
                failed = True
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
