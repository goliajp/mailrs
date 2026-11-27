"""Check the discovery failures that otherwise look like successful HTTP requests."""

import argparse
from io import BytesIO
from unittest.mock import Mock, patch
from pathlib import Path
import runpy
import unittest


checker = runpy.run_path(str(Path(__file__).resolve().parents[1] / "deploy/self-host/check-client-settings.py"))
DOCUMENT = """<clientConfig version="1.1"><emailProvider id="mail.example.org">
<domain>example.org</domain>
<incomingServer type="imap"><hostname>mail.example.org</hostname><port>993</port>
<socketType>SSL</socketType><username>%EMAILADDRESS%</username><authentication>password-cleartext</authentication></incomingServer>
<outgoingServer type="smtp"><hostname>mail.example.org</hostname><port>465</port>
<socketType>SSL</socketType><username>%EMAILADDRESS%</username><authentication>password-cleartext</authentication></outgoingServer>
</emailProvider></clientConfig>"""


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

    def test_public_discovery_validates_fallback_and_reports_both_failures(self):
        check = checker["check_public"]
        urls = ["https://autoconfig.example.org/mail/config-v1.1.xml",
                "https://example.org/.well-known/autoconfig/mail/config-v1.1.xml"]
        opener = Mock()
        with patch.dict(check.__globals__, build_opener=lambda *args: opener):
            opener.open.side_effect = [BytesIO(b"<html/>"), BytesIO(DOCUMENT.encode())]
            self.assertEqual(check(urls, "example.org", "mail.example.org"), urls[1])
            self.assertEqual([call.args[0] for call in opener.open.call_args_list], urls)
            opener.open.side_effect = [OSError("no DNS"), BytesIO(b"x" * 65537)]
            with self.assertRaises(ValueError) as failure:
                check(urls, "example.org", "mail.example.org")
            self.assertIn(f"{urls[0]}: no DNS", str(failure.exception))
            self.assertIn(f"{urls[1]}: discovery document exceeds 64 KiB", str(failure.exception))

    def test_https_redirect_cannot_downgrade_to_http(self):
        with self.assertRaisesRegex(ValueError, "HTTPS"):
            checker["HTTPSRedirects"]().redirect_request(None, None, 302, "", {}, "http://example.org/config.xml")


if __name__ == "__main__":
    unittest.main()
