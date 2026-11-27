#!/usr/bin/env python3
"""Check anonymous calendar and contact discovery through the public HTTPS proxy."""

import argparse
from http.client import HTTPException, HTTPSConnection
import ipaddress
from pathlib import Path
import re
import socket
import ssl
import sys
from urllib.parse import urljoin
from urllib.request import parse_http_list

from configure import dns_name


def check(host, *, address=None, tls=None):
    tls = tls or ssl.create_default_context()
    if ssl.HAS_NEVER_CHECK_COMMON_NAME:
        tls.hostname_checks_common_name = False
    origin = f"https://{host}"
    destination = f" via {address}" if address is not None else ""
    errors = []
    for path in ("/.well-known/caldav", "/.well-known/carddav", "/dav/"):
        connection = HTTPSConnection(host, timeout=10, context=tls)
        try:
            if address is not None:
                with socket.create_connection((str(address), connection.port), timeout=10) as tcp:
                    connection.sock = tls.wrap_socket(tcp, server_hostname=connection.host)
            else:
                connection.connect()
            if not ssl.HAS_NEVER_CHECK_COMMON_NAME:
                # Older LibreSSL uses the Common Name when the SAN is absent.
                names = connection.sock.getpeercert().get("subjectAltName", ())
                if not names:
                    raise ssl.CertificateError("certificate has no Subject Alternative Name")
                ssl.match_hostname({"subjectAltName": names}, connection.host)
            connection.request("PROPFIND", path, headers={"Depth": "0"})
            response = connection.getresponse()
            if path == "/dav/":
                challenges = response.headers.get_all("WWW-Authenticate", [])
                has_basic = any(re.match(r"Basic\s", item, re.I) for header in challenges for item in parse_http_list(header))
                if response.status != 401 or not has_basic:
                    raise ValueError(f"expected HTTP 401 with a Basic authentication challenge, got HTTP {response.status}")
            else:
                location = response.getheader("Location") or ""
                if response.status != 308 or urljoin(origin + path, location) != origin + "/dav/":
                    raise ValueError(f"expected HTTP 308 to {origin}/dav/, got HTTP {response.status} with Location {location!r}")
            print(f"OK {origin}{path} (HTTP {response.status}){destination}")
        except (HTTPException, OSError, ValueError) as error:
            errors.append(f"{origin}{path}{destination}: {error}")
        finally:
            connection.close()
    if errors:
        raise ValueError("\n".join(errors))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("hostname", type=dns_name, help="public mail hostname")
    parser.add_argument("--address", action="append", type=ipaddress.ip_address, metavar="IP",
                        help="connect to this address before publishing DNS; repeat for multiple addresses")
    parser.add_argument("--ca-file", type=Path, help="trusted root bundle for a private HTTPS installation")
    args = parser.parse_args()
    try:
        tls = ssl.create_default_context(cafile=args.ca_file)
    except (OSError, ValueError) as error:
        sys.exit(str(error))
    failed = False
    for address in dict.fromkeys(args.address or [None]):
        try:
            check(args.hostname, address=address, tls=tls)
        except ValueError as error:
            print(error, file=sys.stderr)
            failed = True
    sys.exit(int(failed))
