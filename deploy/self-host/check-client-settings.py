#!/usr/bin/env python3
"""Verify the Thunderbird settings published at a Mailrs email domain."""

import argparse
import re
import sys
from urllib.request import build_opener, HTTPRedirectHandler
from xml.etree import ElementTree


class HTTPSRedirects(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if not newurl.lower().startswith("https://"):
            raise ValueError("discovery redirected away from HTTPS")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def hostname(value):
    try:
        value = value.removesuffix(".").encode("idna").decode("ascii").lower()
    except UnicodeError as error:
        raise argparse.ArgumentTypeError("enter a valid DNS hostname") from error
    label = r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?"
    if len(value) > 253 or value.rsplit(".", 1)[-1].isdigit() or not re.fullmatch(rf"{label}(?:\.{label})+", value):
        raise argparse.ArgumentTypeError("enter a DNS hostname such as mail.example.org")
    return value


def verify(document, domain, mailhost):
    try:
        root = ElementTree.fromstring(document)
    except ElementTree.ParseError as error:
        raise ValueError("response is not a valid Thunderbird XML document") from error
    provider = root.find("emailProvider")
    if root.tag != "clientConfig" or root.get("version") != "1.1" or provider is None:
        raise ValueError("expected a Thunderbird clientConfig 1.1 document with an emailProvider")
    if not provider.get("id", "").strip():
        raise ValueError("the email provider has no ID")
    domains = [(item.text or "").strip() for item in provider.findall("domain")]
    if "%EMAILDOMAIN%" not in domains and domain not in {name.lower() for name in domains}:
        raise ValueError(f"the provider does not list {domain}")
    for element, protocol, port in (("incomingServer", "imap", "993"), ("outgoingServer", "smtp", "465")):
        server = provider.find(element)
        if server is None or server.get("type") != protocol:
            raise ValueError(f"expected {protocol.upper()} as the preferred {element}")
        for field, wanted in (("hostname", mailhost), ("port", port), ("socketType", "SSL"),
                              ("username", "%EMAILADDRESS%"), ("authentication", "password-cleartext")):
            actual = server.findtext(field, "").strip()
            if field == "hostname":
                actual = actual.lower().rstrip(".")
            if actual != wanted:
                raise ValueError(f"{protocol.upper()} {field} must be {wanted}")


def check_public(urls, domain, mailhost):
    opener = build_opener(HTTPSRedirects())
    errors = []
    for url in urls:
        try:
            with opener.open(url, timeout=10) as response:
                document = response.read(65537)
            verify_size_and_settings(document, domain, mailhost)
            return url
        except (OSError, ValueError) as error:
            errors.append(f"{url}: {error}")
    raise ValueError("\n".join(errors))


def verify_size_and_settings(document, domain, mailhost):
    if len(document) > 65536:
        raise ValueError("discovery document exceeds 64 KiB")
    verify(document, domain, mailhost)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("domain", type=hostname, help="domain after @ in users' email addresses")
    parser.add_argument("mailhost", type=hostname, help="expected public IMAP and SMTP hostname")
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--stdin", action="store_true", help="verify an XML document supplied on standard input")
    source.add_argument("--subdomain", action="store_true", help="check the autoconfig subdomain instead")
    source.add_argument("--discover", action="store_true", help="accept valid settings at either HTTPS location")
    args = parser.parse_args()
    primary = f"https://{args.domain}/.well-known/autoconfig/mail/config-v1.1.xml"
    subdomain = f"https://autoconfig.{args.domain}/mail/config-v1.1.xml"
    try:
        if args.stdin:
            url = "standard input"
            verify_size_and_settings(sys.stdin.buffer.read(65537), args.domain, args.mailhost)
        else:
            urls = [subdomain] if args.subdomain else [primary]
            if args.discover:
                urls = [subdomain, primary]
            url = check_public(urls, args.domain, args.mailhost)
    except (OSError, ValueError) as error:
        sys.exit(str(error))
    print(f"{url} advertises {args.mailhost} for IMAPS 993 and SMTPS 465 with full-address sign-in.")


if __name__ == "__main__":
    main()
