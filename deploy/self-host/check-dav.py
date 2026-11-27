#!/usr/bin/env python3
"""Check anonymous calendar and contact discovery through the public HTTPS proxy."""

import argparse
from http.client import HTTPException, HTTPSConnection
import re
import sys
from urllib.parse import urljoin
from urllib.request import parse_http_list

from configure import dns_name


def check(host):
    origin = f"https://{host}"
    errors = []
    for path in ("/.well-known/caldav", "/.well-known/carddav", "/dav/"):
        connection = HTTPSConnection(host, timeout=10)
        try:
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
            print(f"OK {origin}{path} (HTTP {response.status})")
        except (HTTPException, OSError, ValueError) as error:
            errors.append(f"{origin}{path}: {error}")
        finally:
            connection.close()
    if errors:
        raise ValueError("\n".join(errors))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("hostname", type=dns_name, help="public mail hostname")
    try:
        check(parser.parse_args().hostname)
    except ValueError as error:
        sys.exit(str(error))
