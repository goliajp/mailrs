#!/usr/bin/env python3
"""Verify the mail client settings published for a Mailrs installation."""

import argparse
import ipaddress
from http.client import HTTPSConnection
import plistlib
import re
import socket
import ssl
import sys
import uuid
from urllib.error import HTTPError
from urllib.parse import urlencode
from urllib.request import build_opener, HTTPRedirectHandler, HTTPSHandler, ProxyHandler, Request, parse_http_list
from xml.etree import ElementTree
from xml.parsers.expat import ExpatError


class HTTPSRedirects(HTTPRedirectHandler):
    # Python 3.9 handles 307 through http_error_302 but has no 308 entry.
    http_error_308 = HTTPRedirectHandler.http_error_302

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if not newurl.lower().startswith("https://"):
            raise ValueError("discovery redirected away from HTTPS")
        if req.get_method() == "POST":
            if code not in (307, 308):
                raise ValueError(f"HTTP {code} redirect does not preserve the Outlook mailbox request")
            return Request(newurl, data=req.data, method="POST",
                           headers={"Content-Type": req.get_header("Content-type")},
                           origin_req_host=req.origin_req_host, unverifiable=True)
        return super().redirect_request(req, fp, 307 if code == 308 else code, msg, headers, newurl)


def hostname(value):
    try:
        value = value.removesuffix(".").encode("idna").decode("ascii").lower()
    except UnicodeError as error:
        raise argparse.ArgumentTypeError("enter a valid DNS hostname") from error
    label = r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?"
    if len(value) > 253 or value.rsplit(".", 1)[-1].isdigit() or not re.fullmatch(rf"{label}(?:\.{label})+", value):
        raise argparse.ArgumentTypeError("enter a DNS hostname such as mail.example.org")
    return value


def host_mapping(value):
    host, separator, address = value.partition("=")
    try:
        if separator:
            return hostname(host), str(ipaddress.ip_address(address))
    except ValueError:
        pass
    raise argparse.ArgumentTypeError("use HOST=IP, for example mail.example.org=192.0.2.10")


class DiscoveryConnection(HTTPSConnection):
    def connect(self):
        super().connect()
        if not ssl.HAS_NEVER_CHECK_COMMON_NAME:
            # On older LibreSSL the handshake always checks Common Name as a fallback.
            try:
                names = self.sock.getpeercert().get("subjectAltName", ())
                if not names:
                    raise ssl.CertificateError("certificate has no Subject Alternative Name")
                ssl.match_hostname({"subjectAltName": names}, self.sock.server_hostname)
            except ValueError:
                self.close()
                raise


class CandidateHTTPS(HTTPSHandler):
    def __init__(self, addresses, tls=None):
        if tls is None:
            tls = ssl.create_default_context()
            tls.set_alpn_protocols(["http/1.1"])
        if ssl.HAS_NEVER_CHECK_COMMON_NAME:
            tls.hostname_checks_common_name = False
        super().__init__(context=tls)
        self.addresses = addresses

    def https_open(self, req):
        def connect(host, **options):
            connection = DiscoveryConnection(host, **options)
            address = self.addresses.get(connection.host.lower())
            if self.addresses and not address:
                raise ValueError(f"no candidate IP supplied for {connection.host}; add --resolve {connection.host}=IP")
            if address:
                # Only change the TCP destination. TLS SNI and certificate
                # validation still use the hostname from the requested URL.
                connection._create_connection = lambda endpoint, *args, **kwargs: socket.create_connection(
                    (address, endpoint[1]), *args, **kwargs)
            return connection

        return self.do_open(connect, req, context=self._context)


def verify(document, domain, mailhost, address=None):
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
            if field == "username" and address:
                if actual in (wanted, address):
                    continue
                raise ValueError(f"{protocol.upper()} username must be {wanted} or {address}")
            if actual != wanted:
                raise ValueError(f"{protocol.upper()} {field} must be {wanted}")


def verify_outlook(document, mailhost, login="%EMAILADDRESS%"):
    try:
        root = ElementTree.fromstring(document)
    except ElementTree.ParseError as error:
        raise ValueError("invalid Outlook discovery XML") from error
    if root.tag != "{http://schemas.microsoft.com/exchange/autodiscover/responseschema/2006}Autodiscover":
        raise ValueError("expected an Outlook Autodiscover response document")
    namespace = {"a": "http://schemas.microsoft.com/exchange/autodiscover/outlook/responseschema/2006a"}
    account = root.find("a:Response/a:Account", namespace)
    if account is None or account.findtext("a:Action", namespaces=namespace) != "settings":
        raise ValueError("missing Outlook account settings")
    if account.findtext("a:AccountType", namespaces=namespace) != "email":
        raise ValueError("expected Outlook settings for an email account")
    for protocol, port in (("IMAP", "993"), ("SMTP", "465")):
        server = account.find(f"a:Protocol[a:Type='{protocol}']", namespace)
        for field, expected in (("Server", mailhost), ("Port", port), ("SSL", "on"),
                                ("LoginName", login)):
            actual = server.findtext(f"a:{field}", namespaces=namespace) if server is not None else None
            if actual != expected:
                message = f"Outlook {protocol} {field} must be {expected}"
                if field == "LoginName" and actual == "%EMAILADDRESS%":
                    message += "; the server returned the generic template for a mailbox request"
                raise ValueError(message)
        if server.findtext("a:SPA", default="off", namespaces=namespace).strip().lower() != "off":
            raise ValueError(f"Outlook {protocol} settings must disable Secure Password Authentication (SPA)")


def probe_addresses(domain):
    return (f"client-setup-check@{domain}", f"client-setup-second@{domain}")


def check_outlook_discovery(domain, mailhost, *, base=None, opener=None):
    schema = "http://schemas.microsoft.com/exchange/autodiscover/outlook/"
    opener = opener or build_opener(CandidateHTTPS({}), HTTPSRedirects())
    errors = []
    origins = (base,) if base else (f"https://{domain}", f"https://autodiscover.{domain}")
    for origin in origins:
        url = origin + "/autodiscover/autodiscover.xml"
        try:
            # A proxy can cache the first mailbox's settings at this one URL.
            for address in probe_addresses(domain):
                xml = (f'<Autodiscover xmlns="{schema}requestschema/2006"><Request>'
                       f'<EMailAddress>{address}</EMailAddress>'
                       f'<AcceptableResponseSchema>{schema}responseschema/2006a</AcceptableResponseSchema>'
                       '</Request></Autodiscover>').encode()
                request = Request(url, data=xml, headers={"Content-Type": "text/xml; charset=utf-8"})
                with opener.open(request, timeout=10) as response:
                    document = response.read(65537)
                if len(document) > 65536:
                    raise ValueError("discovery document exceeds 64 KiB")
                verify_outlook(document, mailhost, address)
            return url
        except (OSError, ValueError) as error:
            errors.append(f"{url}: {error}")
    raise ValueError("\n".join(errors))


def verify_apple(document, mailhost, address):
    try:
        profile = plistlib.loads(document)
    except (ValueError, plistlib.InvalidFileException, ExpatError) as error:
        raise ValueError("invalid Apple Mail configuration profile") from error
    if not isinstance(profile, dict) or profile.get("PayloadType") != "Configuration":
        raise ValueError("missing Apple configuration profile")
    payloads = profile.get("PayloadContent")
    if not isinstance(payloads, list) or len(payloads) != 1 or not isinstance(payloads[0], dict):
        raise ValueError("expected one Apple Mail payload")
    mail = payloads[0]
    if mail.get("PayloadType") != "com.apple.mail.managed" or mail.get("EmailAccountType") != "EmailTypeIMAP":
        raise ValueError("missing Apple IMAP account")
    if mail.get("EmailAddress") != address:
        raise ValueError("Apple account address differs from the requested address")
    for direction, port in (("Incoming", 993), ("Outgoing", 465)):
        for field, expected in (("HostName", mailhost), ("PortNumber", port), ("Username", address),
                                ("Authentication", "EmailAuthPassword"), ("UseSSL", True)):
            actual = mail.get(direction + "MailServer" + field)
            if type(actual) is not type(expected) or actual != expected:
                raise ValueError(f"Apple {direction} mail {field} must be {expected}")
    identities = {"PayloadIdentifier": [], "PayloadUUID": []}
    for payload in (profile, mail):
        version = payload.get("PayloadVersion")
        if type(version) is not int or version != 1:
            raise ValueError("Apple configuration and mail payload must each declare PayloadVersion as integer 1")
        identifier = payload.get("PayloadIdentifier")
        value = payload.get("PayloadUUID")
        if not isinstance(identifier, str) or not identifier.strip():
            raise ValueError("Apple profile or mail payload has no PayloadIdentifier")
        try:
            parsed = uuid.UUID(value) if isinstance(value, str) else None
        except ValueError:
            parsed = None
        if parsed is None or str(parsed) != value.lower():
            raise ValueError("Apple profile or mail payload has an invalid PayloadUUID")
        identities["PayloadIdentifier"].append(identifier)
        identities["PayloadUUID"].append(parsed)
    duplicates = [field for field, (outer, inner) in identities.items() if outer == inner]
    if duplicates:
        raise ValueError(f"Apple profile and mail account share the same {', '.join(duplicates)}")
    return identities


def check_mail_apps(base, mailhost, domain, *, opener=None):
    opener = opener or build_opener(CandidateHTTPS({}), HTTPSRedirects())
    errors = []

    def download(url, content_type=None):
        with opener.open(url, timeout=10) as response:
            if content_type and response.headers.get_content_type() != content_type:
                raise ValueError("expected an Apple configuration profile content type")
            document = response.read(65537)
        if len(document) > 65536:
            raise ValueError("discovery document exceeds 64 KiB")
        return document

    url = base + "/autodiscover/autodiscover.xml"
    try:
        verify_outlook(download(url), mailhost)
    except (OSError, ValueError) as error:
        errors.append(f"{url}: {error}")
    first, second = probe_addresses(domain)
    identifiers = {}
    for address in (first, second, first):
        url = base + "/.well-known/apple-mobileconfig?" + urlencode({"emailaddress": address})
        try:
            identity = verify_apple(download(url, "application/x-apple-aspen-config"), mailhost, address)
            if address in identifiers and identifiers[address] != identity:
                raise ValueError("Apple profile identifier changed when downloading the same mailbox again")
            if address not in identifiers:
                for previous in identifiers.values():
                    for field, values in identity.items():
                        if set(values).intersection(previous[field]):
                            raise ValueError(f"Apple profiles for different mailboxes share a {field}")
            identifiers[address] = identity
        except (OSError, ValueError) as error:
            errors.append(f"{url}: {error}")
            break
    try:
        outlook_url = check_outlook_discovery(domain, mailhost, base=base, opener=opener)
    except ValueError as error:
        errors.append(f"Outlook mailbox request: {error}")
    else:
        print(f"{outlook_url} returned the requested Outlook mailbox settings for {domain}.", flush=True)
    if errors:
        raise ValueError("\n".join(errors))


def check_jmap(base, *, opener=None):
    url = base + "/.well-known/jmap"
    opener = opener or build_opener(CandidateHTTPS({}), HTTPSRedirects())
    try:
        with opener.open(url, timeout=10) as response:
            raise ValueError(f"{url}: expected a mailbox sign-in challenge, got HTTP {response.status}")
    except HTTPError as error:
        with error:
            challenges = error.headers.get_all("WWW-Authenticate", [])
            if error.code != 401 or not any(re.match(r"Basic\s", part, re.I)
                                            for header in challenges for part in parse_http_list(header)):
                raise ValueError(f"{url}: expected HTTP 401 with Basic authentication, got HTTP {error.code}") from error


def check_public(urls, domain, mailhost, *, opener=None):
    opener = opener or build_opener(CandidateHTTPS({}), HTTPSRedirects())
    errors = []
    for url in urls:
        try:
            for address in probe_addresses(domain):
                query = urlencode({"emailaddress": address})
                with opener.open(f"{url}?{query}", timeout=10) as response:
                    document = response.read(65537)
                verify_size_and_settings(document, domain, mailhost, address)
            return url
        except (OSError, ValueError) as error:
            errors.append(f"{url}: {error}")
    raise ValueError("\n".join(errors))


def verify_size_and_settings(document, domain, mailhost, address=None):
    if len(document) > 65536:
        raise ValueError("discovery document exceeds 64 KiB")
    verify(document, domain, mailhost, address)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("domain", type=hostname, help="domain after @ in users' email addresses")
    parser.add_argument("mailhost", type=hostname, help="expected public IMAP and SMTP hostname")
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--stdin", action="store_true", help="verify an XML document supplied on standard input")
    source.add_argument("--subdomain", action="store_true", help="check the autoconfig subdomain instead")
    source.add_argument("--thunderbird-mailhost", action="store_true",
                        help="check Thunderbird settings directly on the mail host for the given email domain")
    source.add_argument("--discover", action="store_true", help="accept valid settings at either HTTPS location")
    source.add_argument("--jmap", action="store_true", help="check the mail host's JMAP sign-in challenge without credentials")
    source.add_argument("--mail-apps", action="store_true", help="check the Outlook and Apple Mail settings on the mail host")
    source.add_argument("--outlook-discovery", action="store_true", help="request settings for a test address through the email domain or its autodiscover host")
    source.add_argument("--outlook-mailhost", action="store_true", help="send the Outlook discovery POST directly to the mail host")
    parser.add_argument("--resolve", type=host_mapping, action="append", default=[], metavar="HOST=IP",
                        help="connect to a candidate IP for this hostname, keeping HTTPS verification; repeat per host")
    parser.add_argument("--ca-file", help="trusted CA bundle for a private HTTPS installation")
    args = parser.parse_args()
    if args.stdin and (args.resolve or args.ca_file):
        parser.error("network options require a network check")
    mappings = dict(args.resolve)
    if len(mappings) != len(args.resolve):
        parser.error("use one candidate IP per hostname per run")
    origin = args.mailhost if args.thunderbird_mailhost else args.domain
    primary = f"https://{origin}/.well-known/autoconfig/mail/config-v1.1.xml"
    subdomain = f"https://autoconfig.{args.domain}/mail/config-v1.1.xml"
    try:
        opener = None
        if mappings or args.ca_file:
            tls = ssl.create_default_context(cafile=args.ca_file)
            opener = build_opener(ProxyHandler({}), CandidateHTTPS(mappings, tls), HTTPSRedirects())
        if args.jmap:
            check_jmap(f"https://{args.mailhost}", opener=opener)
            print(f"JMAP discovery on {args.mailhost} requested mailbox authentication.")
            return
        if args.outlook_discovery or args.outlook_mailhost:
            base = f"https://{args.mailhost}" if args.outlook_mailhost else None
            url = check_outlook_discovery(args.domain, args.mailhost, base=base, opener=opener)
            print(f"{url} returned the requested mailbox login and settings for {args.mailhost}.")
            return
        if args.mail_apps:
            check_mail_apps(f"https://{args.mailhost}", args.mailhost, args.domain, opener=opener)
            print(f"Outlook and Apple Mail advertise {args.mailhost} for IMAPS 993 and SMTPS 465 with full-address sign-in.")
            return
        if args.stdin:
            url = "standard input"
            verify_size_and_settings(sys.stdin.buffer.read(65537), args.domain, args.mailhost)
        else:
            urls = [subdomain] if args.subdomain else [primary]
            if args.discover:
                urls = [subdomain, primary]
            url = check_public(urls, args.domain, args.mailhost, opener=opener)
    except (OSError, ValueError) as error:
        sys.exit(str(error))
    print(f"{url} advertises {args.mailhost} for IMAPS 993 and SMTPS 465 with full-address sign-in.")


if __name__ == "__main__":
    main()
