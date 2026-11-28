#!/usr/bin/env python3
"""Check the mail protocols and certificates on each address of a Mailrs hostname."""

import argparse
import hashlib
import http.client
import ipaddress
import json
from pathlib import Path
import smtplib
import socket
import ssl
import sys
import time


PORTS = {25: "SMTP STARTTLS", 465: "SMTP TLS", 587: "submission STARTTLS", 993: "IMAPS"}


def mail_ports(include_pop3=False, include_https=False):
    ports = PORTS.copy()
    if include_pop3:
        ports[995] = "POP3S"
    if include_https:
        ports[443] = "HTTPS webmail"
    return ports


def dial(address, port, timeout):
    try:
        return socket.create_connection((address, port), timeout)
    except OSError as error:
        raise OSError(f"TCP connection to {address} on port {port} failed: {error}") from error


class AddressSMTP(smtplib.SMTP):
    """Dial one resolved address while checking TLS against the public hostname."""

    def __init__(self, host, address, port, context, implicit_tls):
        self.address = address
        self.context = context
        self.implicit_tls = implicit_tls
        super().__init__(host, port, local_hostname="probe.invalid", timeout=8)

    def _get_socket(self, host, port, timeout):
        sock = dial(self.address, port, timeout)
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


def tls_summary(tls, expected, min_valid_days):
    if not ssl.HAS_NEVER_CHECK_COMMON_NAME:
        # Older LibreSSL builds always allow Common Name fallback in the handshake.
        ssl.match_hostname({"subjectAltName": tls.getpeercert().get("subjectAltName", ())}, tls.server_hostname)
    if expected is not None:
        actual = hashlib.sha256(tls.getpeercert(binary_form=True)).hexdigest()
        if actual != expected:
            raise CertificateMismatch(f"leaf certificate SHA-256 {actual}; expected {expected}")
    expires = ssl.cert_time_to_seconds(tls.getpeercert()["notAfter"])
    expiry = time.strftime("%Y-%m-%d %H:%M:%S UTC", time.gmtime(expires))
    if expires - time.time() < min_valid_days * 86400:
        raise ValueError(f"certificate expires {expiry}, within the required {min_valid_days} days")
    return f"{tls.version()}  certificate expires {expiry}"


def check_imap(tls, stream):
    if not stream.readline(8192).upper().startswith(b"* OK "):
        raise ValueError("missing IMAP greeting")
    tls.sendall(b"a1 CAPABILITY\r\n")
    supported = False
    for _ in range(64):
        fields = stream.readline(8192).upper().split()
        if fields[:2] == [b"*", b"CAPABILITY"]:
            supported = bool({b"IMAP4REV1", b"IMAP4REV2"}.intersection(fields[2:]))
        elif fields[:2] == [b"A1", b"OK"] and supported:
            break
        elif not fields or fields[0] != b"*":
            raise ValueError("IMAP CAPABILITY failed or omitted the protocol version")
    else:
        raise ValueError("IMAP CAPABILITY response did not finish")


def check_pop3(tls, stream):
    def positive(line):
        return line.endswith(b"\r\n") and line[:-2].split(b" ", 1)[0] == b"+OK"

    if not positive(stream.readline(8192)):
        raise ValueError("missing POP3 greeting")
    tls.sendall(b"CAPA\r\n")
    if not positive(stream.readline(8192)):
        raise ValueError("POP3 CAPA failed")
    uidl = False
    for _ in range(64):
        line = stream.readline(8192)
        if line == b".\r\n":
            if uidl:
                return
            raise ValueError("POP3 CAPA omitted UIDL")
        if not line.endswith(b"\r\n"):
            break
        if line.rstrip().upper() == b"UIDL":
            uidl = True
    raise ValueError("POP3 CAPA response did not finish")


def check(host, address, service, context, *, connect_port=None, expected=None, min_valid_days=0):
    port = service if connect_port is None else connect_port
    if service == 443:
        with dial(address, port, 8) as tcp, context.wrap_socket(tcp, server_hostname=host) as tls:
            summary = tls_summary(tls, expected, min_valid_days)
            # Keep both SNI and the HTTP Host on the mail name while dialing this IP.
            connection = http.client.HTTPSConnection(host, context=context)
            connection.sock = tls
            try:
                connection.request("GET", "/api/readiness", headers={"Accept": "application/json"})
                with connection.getresponse() as response:
                    if response.status != 200:
                        raise ValueError(f"webmail readiness returned HTTP {response.status}")
                    body = response.read(65537)
                    if len(body) > 65536:
                        raise ValueError("webmail readiness response exceeds 64 KiB")
                    try:
                        readiness = json.loads(body)
                    except ValueError:
                        raise ValueError("webmail readiness did not return JSON; check the HTTPS proxy route") from None
                    if not isinstance(readiness, dict) or readiness.get("status") != "ready":
                        raise ValueError("webmail did not report ready")
            finally:
                connection.close()
            return summary + "  webmail ready"

    if service in (993, 995):
        with dial(address, port, 8) as tcp:
            with context.wrap_socket(tcp, server_hostname=host) as tls:
                with tls.makefile("rb") as stream:
                    if service == 993:
                        check_imap(tls, stream)
                    else:
                        check_pop3(tls, stream)
                return tls_summary(tls, expected, min_valid_days)

    smtp = AddressSMTP(host, address, port, context, implicit_tls=service == 465)
    try:
        if smtp.ehlo()[0] != 250:
            raise ValueError("SMTP EHLO failed")
        if service != 465:
            advertised = smtp.esmtp_features.get("auth", "").upper().split()
            if {"LOGIN", "PLAIN"}.intersection(advertised):
                raise ValueError("SMTP advertises password authentication before STARTTLS")
            smtp.starttls(context=context)
            if smtp.ehlo()[0] != 250:
                raise ValueError("SMTP EHLO after STARTTLS failed")
        if service in (465, 587):
            mechanisms = smtp.esmtp_features.get("auth", "").upper().split()
            if not {"PLAIN", "LOGIN"}.intersection(mechanisms):
                raise ValueError("submission does not advertise password authentication over TLS")
        return tls_summary(smtp.sock, expected, min_valid_days)
    finally:
        smtp.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("hostname", help="public mail hostname, for example mail.example.org")
    parser.add_argument("--address", action="append", type=ipaddress.ip_address, metavar="IP",
                        help="probe this IP before publishing DNS; repeat to check multiple addresses")
    parser.add_argument("--ca-file", type=Path, help="trusted root bundle for a private mail installation")
    parser.add_argument("--expect-cert", type=Path, metavar="FULLCHAIN.PEM",
                        help="require every port and address to serve this leaf certificate")
    parser.add_argument("--min-valid-days", type=int, default=0, metavar="DAYS",
                        help="require at least this many days of leaf certificate validity on every endpoint")
    parser.add_argument("--check-pop3", action="store_true", help="also verify POP3 over TLS on port 995 and its UIDL capability")
    parser.add_argument("--check-https", action="store_true",
                        help="also check the HTTPS proxy certificate and Mailrs readiness on port 443")
    args = parser.parse_args()
    if args.min_valid_days < 0:
        parser.error("--min-valid-days must be nonnegative")
    try:
        expected = certificate_fingerprint(args.expect_cert) if args.expect_cert else None
    except (ValueError, OSError) as error:
        parser.error(str(error))
    try:
        if args.address:
            addresses = [str(ip) for ip in args.address]
        else:
            records = socket.getaddrinfo(args.hostname, None, type=socket.SOCK_STREAM)
            addresses = [record[4][0] for record in records]
        if not addresses:
            parser.exit(1, f"{args.hostname}: no mail server addresses resolved\n")
        context = ssl.create_default_context(cafile=args.ca_file)
        if ssl.HAS_NEVER_CHECK_COMMON_NAME:
            context.hostname_checks_common_name = False
    except OSError as error:
        parser.exit(1, f"{args.hostname}: {error}\n")

    failed = False
    for address in dict.fromkeys(addresses):
        for port, protocol in mail_ports(args.check_pop3, args.check_https).items():
            label = f"{args.hostname}  {address}  {port} {protocol}"
            try:
                summary = check(args.hostname, address, port, context, expected=expected,
                                min_valid_days=args.min_valid_days)
                print(f"OK    {label}  {summary}", flush=True)
            except (OSError, ValueError, smtplib.SMTPException, http.client.HTTPException) as error:
                print(f"FAIL  {label}  {error}", file=sys.stderr, flush=True)
                failed = True
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
