#!/usr/bin/env python3
"""Check the mail protocols and certificates on each address of a Mailrs hostname."""

import argparse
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


def check(host, address, service, context, *, connect_port=None):
    port = service if connect_port is None else connect_port
    if service == 993:
        with socket.create_connection((address, port), timeout=8) as tcp:
            with context.wrap_socket(tcp, server_hostname=host) as tls:
                with tls.makefile("rb") as stream:
                    if not stream.readline(8192).upper().startswith(b"* OK "):
                        raise ValueError("missing IMAP greeting")
                return tls.version()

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
        return smtp.sock.version()
    finally:
        smtp.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("hostname", help="public mail hostname, for example mail.example.org")
    args = parser.parse_args()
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
                version = check(args.hostname, address, port, context)
                print(f"OK    {label}  {version}", flush=True)
            except (OSError, ValueError, smtplib.SMTPException) as error:
                print(f"FAIL  {label}  {error}", file=sys.stderr, flush=True)
                failed = True
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
