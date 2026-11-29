"""Check the discovery failures that otherwise look like successful HTTP requests."""

import argparse
import plistlib
from email.message import Message
from io import BytesIO
from unittest.mock import Mock, patch
from pathlib import Path
import runpy
import sys
import unittest
import uuid


SELF_HOST = Path(__file__).resolve().parents[1] / "deploy/self-host"
checker = runpy.run_path(str(SELF_HOST / "check-client-settings.py"))
with patch.object(sys, "path", [str(SELF_HOST), *sys.path]):
    check_dav = runpy.run_path(str(SELF_HOST / "check-dav.py"))["check"]

DOCUMENT = """<clientConfig version="1.1"><emailProvider id="mail.example.org">
<domain>example.org</domain>
<incomingServer type="imap"><hostname>mail.example.org</hostname><port>993</port>
<socketType>SSL</socketType><username>%EMAILADDRESS%</username><authentication>password-cleartext</authentication></incomingServer>
<outgoingServer type="smtp"><hostname>mail.example.org</hostname><port>465</port>
<socketType>SSL</socketType><username>%EMAILADDRESS%</username><authentication>password-cleartext</authentication></outgoingServer>
</emailProvider></clientConfig>"""


def apple_profile(identifier, mail):
    profile_id = uuid.uuid5(uuid.NAMESPACE_URL, identifier)
    return {"PayloadType": "Configuration", "PayloadVersion": 1,
            "PayloadIdentifier": identifier, "PayloadUUID": str(profile_id),
            "PayloadContent": [dict(mail, PayloadVersion=1, PayloadIdentifier=identifier + ".mail",
                                    PayloadUUID=str(uuid.uuid5(profile_id, "mail")))]}


class PublishedSettingsTests(unittest.TestCase):
    def verify(self, xml):
        checker["verify"](xml, "example.org", "mail.example.org")

    def test_domain_and_shared_template(self):
        self.verify(DOCUMENT)
        self.verify(DOCUMENT.replace("<domain>example.org", "<domain>%EMAILDOMAIN%"))

    def test_international_domain_matches_the_installed_settings(self):
        name = checker["hostname"]
        domain = name("bücher.example")
        mailhost = name("Mail.BÜCHER.example.")
        self.assertEqual(domain, "xn--bcher-kva.example")
        self.assertEqual(mailhost, "mail." + domain)
        checker["verify"](DOCUMENT.replace("example.org", domain), domain, mailhost)
        for invalid in ("192.0.2.1", "mail..example", "a" * 64 + ".example"):
            with self.subTest(invalid=invalid), self.assertRaises(argparse.ArgumentTypeError):
                name(invalid)

    def test_website_and_stale_configurations(self):
        for document in ("<html/>", DOCUMENT.replace("<domain>example.org", "<domain>old.example"),
                         DOCUMENT.replace("993", "143"), DOCUMENT.replace("465", "25"),
                         DOCUMENT.replace("<hostname>mail.", "<hostname>old."),
                         DOCUMENT.replace("SSL", "plain"), DOCUMENT.replace("password-cleartext", "none"),
                         DOCUMENT.replace("%EMAILADDRESS%", "%EMAILLOCALPART%")):
            with self.subTest(document=document), self.assertRaises(ValueError):
                self.verify(document)

    def test_apple_mail_rejects_wrong_ports_usernames_and_tls(self):
        mail = {"PayloadType": "com.apple.mail.managed", "EmailAccountType": "EmailTypeIMAP",
                "EmailAddress": "reader@example.org"}
        for direction, port in (("Incoming", 993), ("Outgoing", 465)):
            fields = {"HostName": "mail.example.org", "PortNumber": port, "UseSSL": True,
                      "Username": mail["EmailAddress"], "Authentication": "EmailAuthPassword"}
            mail.update({direction + "MailServer" + field: value for field, value in fields.items()})
        profile = apple_profile("test.mail", mail)
        mail = profile["PayloadContent"][0]
        def check():
            checker["verify_apple"](plistlib.dumps(profile), "mail.example.org", "reader@example.org")
        check()
        for field in ("PayloadIdentifier", "PayloadUUID"):
            with self.subTest(field=field), patch.dict(mail, {field: profile[field]}):
                with self.assertRaisesRegex(ValueError, f"share the same {field}$"):
                    check()
        for payload in (profile, mail):
            for version in (None, 2, "1", True):
                with self.subTest(version=version), patch.dict(payload):
                    if version is None:
                        del payload["PayloadVersion"]
                    else:
                        payload["PayloadVersion"] = version
                    with self.assertRaisesRegex(ValueError, "PayloadVersion"):
                        check()
            for value in (123, "", "invalid", profile["PayloadUUID"] if payload is mail else mail["PayloadUUID"]):
                with self.subTest(value=value), patch.dict(payload, PayloadUUID=value), self.assertRaises(ValueError):
                    check()
        for field, value in (("IncomingMailServerUseSSL", False), ("OutgoingMailServerPortNumber", 25),
                             ("OutgoingMailServerUsername", "reader"), ("IncomingMailServerUseSSL", 1)):
            with self.subTest(field=field), patch.dict(mail, {field: value}), self.assertRaises(ValueError):
                check()

    def test_apple_profile_must_change_with_the_requested_mailbox(self):
        check = checker["check_mail_apps"]
        first, second = checker["probe_addresses"]("example.org")
        mail = {"PayloadType": "com.apple.mail.managed", "EmailAccountType": "EmailTypeIMAP", "EmailAddress": first}
        for direction, port in (("Incoming", 993), ("Outgoing", 465)):
            for field, value in (("HostName", "mail.example.org"), ("PortNumber", port),
                                 ("Username", first), ("Authentication", "EmailAuthPassword"), ("UseSSL", True)):
                mail[direction + "MailServer" + field] = value
        profile = plistlib.dumps(apple_profile("test.mail", mail))

        def cached_response(url, timeout):
            response = BytesIO(profile)
            response.headers = Message()
            response.headers["Content-Type"] = "application/x-apple-aspen-config"
            return response

        opener = Mock()
        opener.open.side_effect = cached_response
        with patch.dict(check.__globals__, verify_outlook=Mock(), check_outlook_discovery=Mock()):
            with self.assertRaisesRegex(ValueError, "Apple account address differs") as error:
                check("https://mail.example.org", "mail.example.org", "example.org", opener=opener)
        self.assertIn(second.replace("@", "%40"), str(error.exception))

        def profiles(ids):
            for address, identifier in zip((first, second, first), ids):
                values = dict(mail, EmailAddress=address, IncomingMailServerUsername=address,
                              OutgoingMailServerUsername=address)
                document = apple_profile(identifier, values)
                if identifier == "duplicate-mail-uuid":
                    document["PayloadContent"][0]["PayloadUUID"] = apple_profile("a", mail)["PayloadContent"][0]["PayloadUUID"]
                response = BytesIO(plistlib.dumps(document))
                response.headers = Message()
                response.headers["Content-Type"] = "application/x-apple-aspen-config"
                yield response

        with patch.dict(check.__globals__, verify_outlook=Mock(), check_outlook_discovery=Mock()):
            for ids, failure in [(("a", "a"), "share a PayloadIdentifier"),
                                 (("a", "b", "c"), "changed when downloading"),
                                 (("a", "duplicate-mail-uuid"), "share a PayloadUUID"),
                                 (("a", "b", "a"), None)]:
                opener.open.side_effect = [BytesIO(b""), *profiles(ids)]
                with self.subTest(ids=ids):
                    if failure:
                        with self.assertRaisesRegex(ValueError, failure):
                            check("https://mail.example.org", "mail.example.org", "example.org", opener=opener)
                    else:
                        check("https://mail.example.org", "mail.example.org", "example.org", opener=opener)

    def test_mail_app_check_reports_failed_template_profile_and_mailbox_request(self):
        check = checker["check_mail_apps"]
        response = BytesIO(b"<html/>")
        response.headers = Message()
        response.headers["Content-Type"] = "text/html"
        opener = Mock()
        opener.open.side_effect = [OSError("connection refused"), response, BytesIO(b"<html/>")]
        with patch.dict(check.__globals__, build_opener=lambda *args: opener), self.assertRaises(ValueError) as raised:
            check("http://127.0.0.1:3100", "mail.example.org", "example.org")
        errors = str(raised.exception).splitlines()
        self.assertEqual(len(errors), 3)
        self.assertIn("/autodiscover/autodiscover.xml: connection refused", errors[0])
        self.assertIn("/.well-known/apple-mobileconfig?", errors[1])
        self.assertIn("content type", errors[1])
        self.assertIn("Outlook mailbox request: http://127.0.0.1:3100/", errors[2])
        request = opener.open.call_args.args[0]
        self.assertEqual(request.get_method(), "POST")
        self.assertIn(b"client-setup-check@example.org", request.data)

    def test_outlook_requires_both_encrypted_protocols(self):
        xml = (b'<Autodiscover xmlns="http://schemas.microsoft.com/exchange/autodiscover/responseschema/2006">'
               b'<Response xmlns="http://schemas.microsoft.com/exchange/autodiscover/outlook/responseschema/2006a">'
               b'<Account><AccountType>email</AccountType><Action>settings</Action>')
        for protocol, port in (("IMAP", 993), ("SMTP", 465)):
            xml += (f"<Protocol><Type>{protocol}</Type><Server>mail.example.org</Server><Port>{port}</Port>"
                    "<SSL>on</SSL><LoginName>%EMAILADDRESS%</LoginName></Protocol>").encode()
        xml += b"</Account></Response></Autodiscover>"
        checker["verify_outlook"](xml, "mail.example.org")
        for document in (xml.replace(b"autodiscover/responseschema", b"autodiscover/other"),
                         xml.replace(b"<AccountType>email</AccountType>", b""),
                         xml.replace(b">email<", b">other<")):
            with self.assertRaises(ValueError):
                checker["verify_outlook"](document, "mail.example.org")
        for protocol in (b"IMAP", b"SMTP"):
            marker = b"<Type>" + protocol + b"</Type>"
            forced_spa = xml.replace(marker, marker + b"<SPA>on</SPA>")
            with self.subTest(protocol=protocol), self.assertRaisesRegex(ValueError, "Secure Password Authentication"):
                checker["verify_outlook"](forced_spa, "mail.example.org")
        with self.assertRaisesRegex(ValueError, "generic template"):
            checker["verify_outlook"](xml, "mail.example.org", "reader@example.org")
        check = checker["check_outlook_discovery"]
        opener = Mock()
        actual = b"client-setup-check@example.org"
        personal = xml.replace(b"%EMAILADDRESS%", actual)
        second = b"client-setup-second@example.org"
        personalized_second = xml.replace(b"%EMAILADDRESS%", second)
        with patch.dict(check.__globals__, build_opener=lambda *args: opener):
            opener.open.side_effect = [BytesIO(xml), BytesIO(personal), BytesIO(personalized_second)]
            self.assertEqual(check("example.org", "mail.example.org"),
                             "https://autodiscover.example.org/autodiscover/autodiscover.xml")
            self.assertEqual(opener.open.call_count, 3)
            for call, address in zip(opener.open.call_args_list, [actual, actual, second]):
                request = call.args[0]
                self.assertEqual(request.get_method(), "POST")
                self.assertIn(b"<EMailAddress>" + address + b"</EMailAddress>", request.data)
            opener.open.reset_mock()
            opener.open.side_effect = [BytesIO(personal), BytesIO(personalized_second)]
            origin = "https://mail.example.org/autodiscover/autodiscover.xml"
            self.assertEqual(check("example.org", "mail.example.org", base="https://mail.example.org"), origin)
            self.assertEqual(opener.open.call_args.args[0].full_url, origin)
            opener.open.side_effect = [BytesIO(personal), BytesIO(personal)]
            with self.assertRaisesRegex(ValueError, "LoginName must be client-setup-second"):
                check("example.org", "mail.example.org", base="https://mail.example.org")
            opener.open.side_effect = [BytesIO(xml)]
            with self.assertRaisesRegex(ValueError, "Outlook IMAP LoginName"):
                check("example.org", "mail.example.org", base="https://mail.example.org")
            opener.open.side_effect = [BytesIO(xml), OSError("no DNS")]
            with self.assertRaisesRegex(ValueError, "LoginName"):
                check("example.org", "mail.example.org")
        for old, new in ((b"SMTP", b"POP3"), (b"465", b"25"), (b">on<", b">off<"),
                         (b"%EMAILADDRESS%", b"%EMAILLOCALPART%")):
            with self.subTest(old=old), self.assertRaises(ValueError):
                checker["verify_outlook"](xml.replace(old, new), "mail.example.org")

    def test_jmap_requires_the_mailbox_password_challenge(self):
        from urllib.error import HTTPError

        base = "https://mail.example.org"
        url = base + "/.well-known/jmap"
        opener = Mock()
        for status, challenge, success in [
            (401, 'Digest realm="one,two", Basic realm="mailrs"', True),
            (401, 'Digest realm="one, Basic realm=mailrs"', False),
            (401, None, False),
            (403, 'Basic realm="mailrs"', False),
            (200, None, False),
        ]:
            headers = Message()
            if challenge:
                headers.add_header("WWW-Authenticate", challenge)
            with self.subTest(status=status, challenge=challenge):
                if status == 200:
                    opener.open.side_effect = None
                    response = BytesIO(b"<html/>")
                    response.status = 200
                    opener.open.return_value = response
                else:
                    opener.open.side_effect = HTTPError(url, status, "test", headers, BytesIO())
                if success:
                    checker["check_jmap"](base, opener=opener)
                else:
                    with self.assertRaisesRegex(ValueError, "expected"):
                        checker["check_jmap"](base, opener=opener)
                opener.open.assert_called_with(url, timeout=10)

    def test_public_discovery_validates_fallback_and_reports_both_failures(self):
        check = checker["check_public"]
        urls = ["https://autoconfig.example.org/mail/config-v1.1.xml",
                "https://example.org/.well-known/autoconfig/mail/config-v1.1.xml"]
        opener = Mock()
        with patch.dict(check.__globals__, build_opener=lambda *args: opener):
            opener.open.side_effect = [BytesIO(b"<html/>"), BytesIO(DOCUMENT.encode()), BytesIO(DOCUMENT.encode())]
            self.assertEqual(check(urls, "example.org", "mail.example.org"), urls[1])
            self.assertEqual([call.args[0] for call in opener.open.call_args_list],
                             [url + "?emailaddress=client-setup-check%40example.org" for url in urls] +
                             [urls[1] + "?emailaddress=client-setup-second%40example.org"])
            opener.open.side_effect = [OSError("no DNS"), BytesIO(b"x" * 65537)]
            with self.assertRaises(ValueError) as failure:
                check(urls, "example.org", "mail.example.org")
            self.assertIn(f"{urls[0]}: no DNS", str(failure.exception))
            self.assertIn(f"{urls[1]}: discovery document exceeds 64 KiB", str(failure.exception))

    def test_mailhost_probe_keeps_the_original_mailbox_domain(self):
        main = checker["main"]
        check = Mock(return_value="https://mail.example.net/.well-known/autoconfig/mail/config-v1.1.xml")
        with patch.object(sys, "argv", ["checker", "--thunderbird-mailhost", "example.org", "mail.example.net"]), \
                patch.dict(main.__globals__, check_public=check), patch("builtins.print"):
            main()
        check.assert_called_once_with([check.return_value], "example.org", "mail.example.net", opener=None)

    def test_personalized_thunderbird_login_matches_both_servers(self):
        address = "client-setup-check@example.org"
        document = DOCUMENT.replace("%EMAILADDRESS%", address)
        url = "https://example.org/.well-known/autoconfig/mail/config-v1.1.xml"
        opener = Mock()
        second = "client-setup-second@example.org"
        for followup, error in ((document.replace(address, second), None),
                                (document, "IMAP username"),
                                (document.replace(address, second, 1), "SMTP username")):
            with self.subTest(error=error):
                opener.open.side_effect = [BytesIO(document.encode()), BytesIO(followup.encode())]
                if error:
                    with self.assertRaisesRegex(ValueError, error):
                        checker["check_public"]([url], "example.org", "mail.example.org", opener=opener)
                else:
                    checker["check_public"]([url], "example.org", "mail.example.org", opener=opener)
        with self.assertRaisesRegex(ValueError, "IMAP username"):
            self.verify(document)

    def test_dav_identifies_broken_redirects_and_missing_authentication_challenges(self):
        import ssl
        import tempfile
        from http.server import BaseHTTPRequestHandler, HTTPServer
        from threading import Thread

        responses = {
            "/.well-known/caldav": (308, "Location", "/dav/"),
            "/.well-known/carddav": (308, "Location", "/dav/"),
            "/dav/": (401, "WWW-Authenticate", 'Digest realm="one,two", Basic realm="mailrs"'),
        }
        requests = []

        class Handler(BaseHTTPRequestHandler):
            def do_PROPFIND(self):
                requests.append((self.path, self.headers["Depth"], self.headers["Authorization"]))
                status, name, value = responses[self.path]
                self.send_response(status)
                self.send_header(name, value)
                self.end_headers()

            def log_message(self, *args):
                pass

        prepare = runpy.run_path(str(Path(__file__).with_name("test-self-host.py")))["prepare"]
        with tempfile.TemporaryDirectory() as tmp, HTTPServer(("127.0.0.1", 0), Handler) as server:
            install = prepare(Path(tmp))
            listener = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            listener.load_cert_chain(install / "certs/fullchain.pem", install / "certs/privkey.pem")
            server.socket = listener.wrap_socket(server.socket, server_side=True)
            trust = ssl.create_default_context(cafile=install / "ca.pem")
            worker = Thread(target=server.serve_forever)
            worker.start()
            try:
                host = f"mail.example.test:{server.server_port}"
                check_dav(host, address="127.0.0.1", tls=trust)
                self.assertEqual(requests, [(path, "0", None) for path in responses])
                responses["/.well-known/caldav"] = (308, "Location", "https://elsewhere.example/dav/")
                responses["/.well-known/carddav"] = (405, "Allow", "GET")
                responses["/dav/"] = (401, "Content-Type", "text/plain")
                with self.assertRaises(ValueError) as failure:
                    check_dav(host, address="127.0.0.1", tls=trust)
                for expected in ("elsewhere.example", "HTTP 405", "Basic authentication challenge"):
                    self.assertIn(expected, str(failure.exception))
                with self.assertRaisesRegex(ValueError, "certificate verify failed"):
                    check_dav(f"wrong.example.test:{server.server_port}", address="127.0.0.1", tls=trust)
            finally:
                server.shutdown()
                worker.join()

    def test_discovery_requires_a_hostname_in_the_certificate_san(self):
        import os
        import ssl
        import subprocess
        import tempfile
        from http.server import BaseHTTPRequestHandler, HTTPServer
        from threading import Thread
        from urllib.request import build_opener, ProxyHandler

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                self.send_response(200)
                self.end_headers()
                self.wfile.write(DOCUMENT.encode())

            def log_message(self, *args):
                pass

        prepare = runpy.run_path(str(Path(__file__).with_name("test-self-host.py")))["prepare"]
        with tempfile.TemporaryDirectory() as tmp, HTTPServer(("127.0.0.1", 0), Handler) as server:
            install = prepare(Path(tmp))
            extensions = (install / "leaf.ext").read_text().splitlines()
            (install / "legacy.ext").write_text("\n".join(line for line in extensions
                                                        if not line.startswith("subjectAltName=")) + "\n")
            subprocess.run(["openssl", "x509", "-req", "-in", "leaf.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
                            "-days", "1", "-extfile", "legacy.ext", "-out", "legacy.pem"],
                           cwd=install, check=True, capture_output=True)
            listener = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            listener.load_cert_chain(install / "legacy.pem", install / "certs/privkey.pem")
            server.socket = listener.wrap_socket(server.socket, server_side=True)
            url = f"https://localhost:{server.server_port}/xml"
            worker = Thread(target=server.serve_forever)
            worker.start()
            try:
                with patch.dict(os.environ, SSL_CERT_FILE=str(install / "ca.pem"), no_proxy="localhost"):
                    mapped = checker["CandidateHTTPS"]({"localhost": "127.0.0.1"}, ssl.create_default_context())
                    for opener in (None, build_opener(ProxyHandler({}), mapped)):
                        with self.subTest(mapped=opener is not None), self.assertRaisesRegex(ValueError, "certificate"):
                            checker["check_public"]([url], "example.org", "mail.example.org", opener=opener)
                for address in (None, "127.0.0.1"):
                    with self.subTest(dav_address=address), self.assertRaisesRegex(ValueError, "certificate"):
                        check_dav(f"localhost:{server.server_port}", address=address,
                                  tls=ssl.create_default_context(cafile=install / "ca.pem"))
            finally:
                server.shutdown()
                worker.join()

    def test_candidate_proxy_keeps_hostname_and_follows_only_mapped_redirects(self):
        import ssl
        import tempfile
        from http.server import BaseHTTPRequestHandler, HTTPServer
        from threading import Thread
        from urllib.request import build_opener, ProxyHandler

        names = []
        hosts = []

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                hosts.append(self.headers["Host"])
                if self.path.partition("?")[0] == "/first":
                    self.send_response(308)
                    self.send_header("Location", f"https://sender.example.test:{self.server.server_port}/xml")
                    self.end_headers()
                else:
                    self.send_response(200)
                    self.end_headers()
                    self.wfile.write(DOCUMENT.encode())

            def log_message(self, *args):
                pass

        prepare = runpy.run_path(str(Path(__file__).with_name("test-self-host.py")))["prepare"]
        with tempfile.TemporaryDirectory() as tmp, HTTPServer(("127.0.0.1", 0), Handler) as server:
            install = prepare(Path(tmp))
            listener = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            listener.load_cert_chain(install / "certs/fullchain.pem", install / "certs/privkey.pem")
            listener.set_servername_callback(lambda sock, name, ctx: names.append(name))
            server.socket = listener.wrap_socket(server.socket, server_side=True)
            trust = ssl.create_default_context(cafile=install / "ca.pem")
            addresses = {"mail.example.test": "127.0.0.1"}
            opener = build_opener(ProxyHandler({}), checker["CandidateHTTPS"](addresses, trust), checker["HTTPSRedirects"]())
            port = server.server_port
            def check(name):
                url = f"https://{name}:{port}/first"
                return checker["check_public"]([url], "example.org", "mail.example.org", opener=opener)
            worker = Thread(target=server.serve_forever)
            worker.start()
            try:
                with self.assertRaisesRegex(ValueError, "no candidate IP supplied for sender.example.test"):
                    check("mail.example.test")
                addresses["sender.example.test"] = "127.0.0.1"
                check("mail.example.test")
                self.assertEqual(names[-2:], ["mail.example.test", "sender.example.test"])
                self.assertEqual(hosts[-2:], [f"{name}:{port}" for name in names[-2:]])
                addresses["wrong.example.test"] = "127.0.0.1"
                with self.assertRaisesRegex(ValueError, "certificate verify failed"):
                    check("wrong.example.test")
            finally:
                server.shutdown()
                worker.join()

    def test_outlook_redirect_keeps_the_mailbox_request(self):
        from urllib.request import Request
        redirect = checker["HTTPSRedirects"]().redirect_request
        request = Request("https://example.org/autodiscover/autodiscover.xml", data=b"<Request/>",
                          headers={"Content-Type": "text/xml; charset=utf-8"})
        target = "https://mail.example.org/autodiscover/autodiscover.xml"
        for status in (307, 308):
            follow = redirect(request, None, status, "", {}, target)
            self.assertEqual((follow.full_url, follow.get_method(), follow.data), (target, "POST", request.data))
            self.assertEqual(follow.get_header("Content-type"), request.get_header("Content-type"))
        for status in (301, 302, 303):
            with self.assertRaisesRegex(ValueError, "does not preserve"):
                redirect(request, None, status, "", {}, target)

    def test_https_redirect_cannot_downgrade_to_http(self):
        with self.assertRaisesRegex(ValueError, "HTTPS"):
            checker["HTTPSRedirects"]().redirect_request(None, None, 302, "", {}, "http://example.org/config.xml")


if __name__ == "__main__":
    unittest.main()
