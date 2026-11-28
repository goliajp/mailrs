"""Check pre-DNS address selection and IMAP protocol replies."""

from contextlib import redirect_stderr, redirect_stdout
import http.client
import io
from pathlib import Path
import runpy
import socket
import ssl
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
import unittest
from unittest.mock import Mock, patch


probe = runpy.run_path(str(Path(__file__).resolve().parents[1] / "deploy/self-host/check-mail-ports.py"))
main = probe["main"]


class MailPortTests(unittest.TestCase):
    def test_certificate_files_can_be_checked_before_startup(self):
        root = Path(__file__).resolve().parents[1]
        prepare = runpy.run_path(str(root / "scripts/test-self-host.py"))["prepare"]
        checker = root / "deploy/self-host/check-tls.py"
        with tempfile.TemporaryDirectory() as directory:
            install = prepare(Path(directory))
            for host, options, success in [
                ("mail.example.test", ["--ca-file", "ca.pem"], True),
                ("wrong.example.test", ["--ca-file", "ca.pem"], False),
                ("mail.example.test", [], False),
                ("mail.example.test", ["--ca-file", "ca.pem", "--key", "dkim/mail.key"], False),
            ]:
                with self.subTest(host=host, options=options):
                    result = subprocess.run([sys.executable, checker, host, *options],
                                            cwd=install, capture_output=True, timeout=5)
                    self.assertEqual(result.returncode == 0, success, result.stderr)

    def test_recovery_probe_trusts_the_selected_private_ca_and_checks_the_hostname(self):
        prepare = runpy.run_path(str(Path(__file__).with_name("test-self-host.py")))["prepare"]
        with tempfile.TemporaryDirectory() as directory, socket.create_server(("127.0.0.1", 0)) as listener:
            install = prepare(Path(directory))
            server = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            server.load_cert_chain(install / "certs/fullchain.pem", install / "certs/privkey.pem")
            listener.settimeout(5)

            def serve():
                conn, _ = listener.accept()
                with conn:
                    conn.settimeout(5)
                    try:
                        tls = server.wrap_socket(conn, server_side=True)
                    except ssl.SSLError:
                        return
                    with tls, tls.makefile("rb") as peer:
                        tls.sendall(b"* OK ready\r\n")
                        self.assertEqual(peer.readline(80), b"a1 CAPABILITY\r\n")
                        tls.sendall(b"* CAPABILITY IMAP4rev1\r\na1 OK done\r\n")

            def connect(*args, **options):
                return probe["check"](*args, connect_port=listener.getsockname()[1], **options)

            trust = ["--ca-file", str(install / "ca.pem")]
            legacy_cert = install / "cn-only.pem"
            legacy_extensions = install / "cn-only.ext"
            legacy_extensions.write_text("\n".join(line for line in (install / "leaf.ext").read_text().splitlines()
                                                   if not line.startswith("subjectAltName=")) + "\n")
            subprocess.run(["openssl", "x509", "-req", "-in", "leaf.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
                            "-days", "1", "-extfile", legacy_extensions, "-out", legacy_cert],
                           cwd=install, check=True, capture_output=True)
            checker = Path(__file__).resolve().parents[1] / "deploy/self-host/check-tls.py"
            local = subprocess.run([sys.executable, checker, "localhost", "--ca-file", "ca.pem",
                                    "--cert", legacy_cert], cwd=install, capture_output=True)
            self.assertEqual(local.returncode, 1, local.stderr)
            self.assertIn(b"TLS check failed", local.stderr)
            cases = [("mail.example.test", trust, 0), ("mail.example.test", [], 1),
                     ("wrong.example.test", trust, 1), ("localhost", trust, 1)]
            for host, options, expected in cases:
                if host == "localhost":
                    server.load_cert_chain(legacy_cert, install / "certs/privkey.pem")
                with self.subTest(host=host, options=options), ThreadPoolExecutor(1) as pool:
                    peer = pool.submit(serve)
                    with patch.dict(main.__globals__, PORTS={993: "IMAPS"}, check=connect), \
                         patch("sys.argv", ["probe", host, "--address", "127.0.0.1", *options]), \
                         redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                        self.assertEqual(main(), expected)
                    peer.result(timeout=6)

    def test_optional_pop3_probe_checks_tls_and_requires_a_complete_uidl_response(self):
        self.assertNotIn(995, probe["mail_ports"]())
        self.assertEqual(probe["mail_ports"](True)[995], "POP3S")
        prepare = runpy.run_path(str(Path(__file__).with_name("test-self-host.py")))["prepare"]
        with tempfile.TemporaryDirectory() as directory, socket.create_server(("127.0.0.1", 0)) as listener:
            install = prepare(Path(directory))
            cert = install / "certs/fullchain.pem"
            server = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            server.load_cert_chain(cert, install / "certs/privkey.pem")
            client = ssl.create_default_context(cafile=str(install / "ca.pem"))
            expected = probe["certificate_fingerprint"](cert)
            listener.settimeout(5)

            def serve(reply):
                conn, _ = listener.accept()
                with conn, server.wrap_socket(conn, server_side=True) as tls, tls.makefile("rb") as peer:
                    tls.settimeout(5)
                    tls.sendall(b"+OK ready\r\n")
                    self.assertEqual(peer.readline(80), b"CAPA\r\n")
                    tls.sendall(reply)

            for reply, pin, failure in (
                (b"+OK\r\nUSER\r\nUIDL\r\n.\r\n", expected, None),
                (b"+OK\r\nUIDL\r\n.\r\n", "0" * 64, "SHA-256"),
                (b"+OK\r\nUSER\r\n.\r\n", expected, "omitted UIDL"),
                (b"+OK\r\nUIDL\r\n", expected, "did not finish"),
                (b"-ERR unavailable\r\n", expected, "CAPA failed"),
            ):
                with self.subTest(reply=reply, pin=pin), ThreadPoolExecutor(1) as pool:
                    peer = pool.submit(serve, reply)
                    args = dict(connect_port=listener.getsockname()[1], expected=pin)
                    if failure:
                        with self.assertRaisesRegex(ValueError, failure):
                            probe["check"]("mail.example.test", "127.0.0.1", 995, client, **args)
                    else:
                        self.assertIn("certificate expires", probe["check"](
                            "mail.example.test", "127.0.0.1", 995, client, **args))
                    peer.result(timeout=6)

    def test_https_checks_the_named_virtual_host_and_mailbox_readiness(self):
        self.assertNotIn(443, probe["mail_ports"]())
        self.assertIn(443, probe["mail_ports"](include_https=True))
        prepare = runpy.run_path(str(Path(__file__).with_name("test-self-host.py")))["prepare"]
        host = "mail.example.test"
        with tempfile.TemporaryDirectory() as directory, socket.create_server(("127.0.0.1", 0)) as listener:
            install = prepare(Path(directory))
            cert = install / "certs/fullchain.pem"
            server = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            server.load_cert_chain(cert, install / "certs/privkey.pem")
            names = []
            server.set_servername_callback(lambda _, name, __: names.append(name))
            client = ssl.create_default_context(cafile=str(install / "ca.pem"))
            pin = probe["certificate_fingerprint"](cert)
            listener.settimeout(5)

            def serve(status, body):
                conn, _ = listener.accept()
                with conn, server.wrap_socket(conn, server_side=True) as tls, tls.makefile("rb") as stream:
                    tls.settimeout(5)
                    self.assertEqual(stream.readline(), b"GET /api/readiness HTTP/1.1\r\n")
                    self.assertEqual(http.client.parse_headers(stream)["Host"], host)
                    tls.sendall(f"HTTP/1.1 {status} test\r\nContent-Length: {len(body)}\r\n\r\n".encode() + body)

            with ThreadPoolExecutor(1) as pool:
                for status, body, error in [(200, b'{"status":"ready"}', None), (503, b'', "HTTP 503"),
                                            (200, b'<html>Welcome</html>', "did not return JSON"),
                                            (200, b'{"status":"starting"}', "did not report ready")]:
                    with self.subTest(status=status, body=body):
                        peer = pool.submit(serve, status, body)
                        args = dict(connect_port=listener.getsockname()[1], expected=pin)
                        if error:
                            with self.assertRaisesRegex(ValueError, error):
                                probe["check"](host, "127.0.0.1", 443, client, **args)
                        else:
                            self.assertIn("webmail ready", probe["check"](host, "127.0.0.1", 443, client, **args))
                        peer.result(timeout=6)
                        self.assertEqual(names[-1], host)

    def test_all_selected_addresses_are_checked_even_when_one_fails(self):
        def connect(host, address, service, context, *, expected, min_valid_days):
            self.assertEqual(host, "mail.example.org")
            if address == "::1" and service == 587:
                raise ConnectionRefusedError("refused")
            return "TLSv1.3"

        checks = Mock(side_effect=connect)
        with patch.dict(main.__globals__, check=checks), patch.object(socket, "getaddrinfo") as dns, \
             patch("sys.argv", ["probe", "mail.example.org", "--address", "127.0.0.1", "--address", "::1",
                                "--address", "127.0.0.1", "--check-https"]), redirect_stdout(io.StringIO()) as out, \
             redirect_stderr(io.StringIO()) as errors:
            self.assertEqual(main(), 1)
        dns.assert_not_called()
        self.assertEqual(checks.call_count, 10)
        self.assertEqual(out.getvalue().count("OK    "), 9)
        self.assertIn("::1  443 HTTPS webmail", out.getvalue())
        self.assertIn("::1  587", errors.getvalue())

    def test_connect_timeout_identifies_the_tcp_stage_for_each_protocol(self):
        with patch.object(socket, "create_connection", side_effect=socket.timeout("timed out")):
            for port in probe["mail_ports"](True):
                with self.subTest(port=port), self.assertRaisesRegex(
                    OSError, f"TCP connection to 127.0.0.1 on port {port} failed: timed out"
                ):
                    probe["check"]("mail.example.test", "127.0.0.1", port, Mock())

    def test_minimum_certificate_validity_includes_the_exact_deadline(self):
        tls = Mock()
        tls.server_hostname = "mail.example.test"
        tls.getpeercert.return_value = {"subjectAltName": (("DNS", tls.server_hostname),), "notAfter": "Jan  2 00:00:00 2030 GMT"}
        tls.version.return_value = "TLSv1.3"
        expires = 1893542400
        for offset, ok in [(86401, True), (86400, True), (86399, False)]:
            with self.subTest(offset=offset), patch("time.time", return_value=expires - offset):
                if ok:
                    self.assertIn("2030-01-02 00:00:00 UTC", probe["tls_summary"](tls, None, 1))
                else:
                    with self.assertRaisesRegex(ValueError, "expires"):
                        probe["tls_summary"](tls, None, 1)

    def test_password_authentication_is_only_advertised_after_tls(self):
        check = probe["check"]
        for service in (25, 587):
            smtp = Mock(esmtp_features={"auth": "plain LOGIN"})
            smtp.ehlo.return_value = (250, b"ok")
            with self.subTest(service=service), patch.dict(check.__globals__, AddressSMTP=Mock(return_value=smtp)):
                with self.assertRaisesRegex(ValueError, "before STARTTLS"):
                    check("mail.example.org", "127.0.0.1", service, Mock())
                smtp.starttls.assert_not_called()
                smtp.close.assert_called_once()

    def test_greeting_alone_or_a_rejected_capability_cannot_pass(self):
        for reply in (b"", b"a1 OK done\r\n", b"* CAPABILITY IMAP4rev1\r\na1 NO denied\r\n"):
            with self.subTest(reply=reply), self.assertRaises(ValueError):
                probe["check_imap"](Mock(), io.BytesIO(b"* OK ready\r\n" + reply))
        for version in (b"IMAP4rev1", b"IMAP4rev2"):
            tcp = Mock()
            probe["check_imap"](tcp, io.BytesIO(b"* OK ready\r\n* CAPABILITY " + version + b"\r\na1 OK done\r\n"))
            tcp.sendall.assert_called_once_with(b"a1 CAPABILITY\r\n")


if __name__ == "__main__":
    unittest.main()
