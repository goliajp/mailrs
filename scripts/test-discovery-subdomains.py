"""Exercise the installation guide's dedicated discovery sites on loopback using Caddy, OpenSSL and curl."""

import os
from pathlib import Path
import re
import socket
import subprocess
import tempfile
from http.server import BaseHTTPRequestHandler, HTTPServer
from threading import Thread
import unittest


class DiscoverySubdomains(unittest.TestCase):
    def test_documented_sites_forward_client_requests(self):
        readme = Path(__file__).resolve().parents[1] / "deploy/self-host/README.md"
        sites = re.search(r"```caddyfile\n(autoconfig\.example\.org \{.*?)\n```", readme.read_text(), re.S)[1]
        requests = []

        class Origin(BaseHTTPRequestHandler):
            def record(self):
                body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
                requests.append((self.command, self.path, body))
                self.send_response(200)
                self.end_headers()
                self.wfile.write(b"upstream")

            do_GET = do_POST = record

            def log_message(self, *args):
                pass

        with tempfile.TemporaryDirectory() as tmp, HTTPServer(("127.0.0.1", 0), Origin) as origin:
            with socket.socket() as reservation:
                reservation.bind(("127.0.0.1", 0))
                port = reservation.getsockname()[1]
            subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                            "-subj", "/CN=autoconfig.example.org", "-addext",
                            "subjectAltName=DNS:autoconfig.example.org,DNS:autodiscover.example.org",
                            "-out", "cert.pem", "-keyout", "key.pem"], cwd=tmp, capture_output=True, check=True)
            sites = sites.replace("127.0.0.1:3100", f"127.0.0.1:{origin.server_port}")
            sites = sites.replace(".example.org {", f".example.org:{port} {{\n bind 127.0.0.1\n tls cert.pem key.pem")
            Path(tmp, "Caddyfile").write_text("{\n admin off\n auto_https disable_redirects\n}\n" + sites)
            env = dict(os.environ, XDG_CONFIG_HOME=tmp, XDG_DATA_HOME=tmp)
            worker = Thread(target=origin.serve_forever)
            with subprocess.Popen(["caddy", "run", "--config", "Caddyfile"], cwd=tmp, env=env,
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as proxy:
                worker.start()
                try:
                    def fetch(host, path, *options):
                        return subprocess.check_output([
                            "curl", "--silent", "--show-error", "--retry", "3", "--retry-connrefused",
                            "--retry-delay", "1", "--max-time", "5", "--noproxy", "*", "--cacert", "cert.pem",
                            "--resolve", f"{host}:{port}:127.0.0.1", *options, f"https://{host}:{port}{path}",
                        ], cwd=tmp, stderr=subprocess.PIPE)

                    query = "/mail/config-v1.1.xml?emailaddress=reader%2Btag%40example.org"
                    body = "<Request><EMailAddress>reader+tag@example.org</EMailAddress></Request>"
                    self.assertEqual(fetch("autoconfig.example.org", query), b"upstream")
                    self.assertEqual(fetch("autodiscover.example.org", "/AutoDiscover/AutoDiscover.xml",
                                           "--header", "Content-Type: text/xml", "--data-binary", body), b"upstream")
                    for host in ("autoconfig.example.org", "autodiscover.example.org"):
                        self.assertEqual(fetch(host, "/admin", "--write-out", "%{http_code}"), b"404")
                    self.assertEqual(requests, [("GET", query, b""),
                                                ("POST", "/autodiscover/autodiscover.xml", body.encode())])
                finally:
                    proxy.terminate()
                    origin.shutdown()
                    worker.join()


if __name__ == "__main__":
    unittest.main()
