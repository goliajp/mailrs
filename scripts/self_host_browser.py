"""Run browser installation checks through a local HTTPS reverse proxy."""
import base64
from contextlib import contextmanager
import hashlib
import json
import os
import socket
import ssl
import subprocess
import time
from pathlib import Path


def recover_in_browser(stack, link, address, password):
    browser_check(stack, "self-host-recovery.mjs", dict(link=link, address=address, password=password))


def release_in_browser(stack, admin, password, address, choice):
    result = browser_check(stack, "self-host-outbound-release.mjs",
                           dict(admin=admin, password=password, address=address, choice=choice),
                           stdout=subprocess.PIPE)
    return json.loads(result.stdout)


def browser_check(stack, script_name, data, stdout=None):
    host = stack.env["MAILRS_HOSTNAME"]
    with https_proxy(stack, host) as port:
        public_key = subprocess.check_output(["openssl", "x509", "-in", stack.install / "certs/fullchain.pem",
                                              "-pubkey", "-noout"])
        der = subprocess.run(["openssl", "pkey", "-pubin", "-outform", "DER"], input=public_key,
                             capture_output=True, check=True).stdout
        pin = base64.b64encode(hashlib.sha256(der).digest()).decode()
        data.update(host=host, port=port, pin=pin)
        script = Path(__file__).resolve().parents[1] / "web/tests" / script_name
        return subprocess.run(["node", script], input=json.dumps(data), stdout=stdout, text=True,
                              check=True, timeout=90)


@contextmanager
def https_proxy(stack, host):
    web_port = stack.port("web", 3100)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    config = stack.install / "Caddyfile.test"
    config.write_text(f"""{{
    admin off
    grace_period 2s
    auto_https disable_redirects
    persist_config off
}}
https://{host}:{port} {{
    bind 127.0.0.1
    tls certs/fullchain.pem certs/privkey.pem
    reverse_proxy 127.0.0.1:{web_port}
}}
""")
    tls = ssl.create_default_context(cafile=str(stack.install / "ca.pem"))
    proc = subprocess.Popen(["caddy", "run", "--config", str(config), "--adapter", "caddyfile"],
                            cwd=stack.install, env=dict(os.environ, XDG_DATA_HOME=str(stack.install / "caddy-data"),
                                                       XDG_CONFIG_HOME=str(stack.install / "caddy-config")),
                            stderr=subprocess.DEVNULL)
    try:
        deadline = time.monotonic() + 20
        while True:
            if proc.poll() is not None:
                raise RuntimeError("the test reverse proxy exited during startup")
            try:
                with socket.create_connection(("127.0.0.1", port), timeout=2) as raw:
                    with tls.wrap_socket(raw, server_hostname=host):
                        break
            except ConnectionRefusedError:
                if time.monotonic() > deadline:
                    raise
                time.sleep(.1)
        yield port
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
