#!/usr/bin/env python3
"""Check the mail server's certificate chain, hostname and key before startup."""

import argparse
from pathlib import Path
import ssl
import sys


def check(host, cert, key, ca_file):
    def encrypted_key():
        raise ValueError("the mail service needs a private key it can read without a passphrase")

    server = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    server.load_cert_chain(cert, key, password=encrypted_key)
    client = ssl.create_default_context(cafile=ca_file)
    if ssl.HAS_NEVER_CHECK_COMMON_NAME:
        client.hostname_checks_common_name = False
    # Exchange a TLS handshake in memory. The client sees the exact chain to
    # be installed, even if DNS still points to the previous mail server.
    client_input, client_output = ssl.MemoryBIO(), ssl.MemoryBIO()
    server_input, server_output = ssl.MemoryBIO(), ssl.MemoryBIO()
    peer = server.wrap_bio(server_input, server_output, server_side=True)
    verifier = client.wrap_bio(client_input, client_output, server_hostname=host)
    while True:
        try:
            verifier.do_handshake()
            if not ssl.HAS_NEVER_CHECK_COMMON_NAME:
                ssl.match_hostname({"subjectAltName": verifier.getpeercert().get("subjectAltName", ())}, host)
            return
        except ssl.SSLWantReadError:
            server_input.write(client_output.read())
        try:
            peer.do_handshake()
        except ssl.SSLWantReadError:
            pass
        client_input.write(server_output.read())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("hostname", help="public mail hostname used by clients")
    parser.add_argument("--cert", type=Path, default=Path("certs/fullchain.pem"))
    parser.add_argument("--key", type=Path, default=Path("certs/privkey.pem"))
    parser.add_argument("--ca-file", type=Path, help="trusted root bundle for a private mail installation")
    args = parser.parse_args()
    try:
        check(args.hostname, args.cert, args.key, args.ca_file)
    except ssl.SSLCertVerificationError as error:
        sys.exit(f"TLS check failed for {args.hostname}: {error.verify_message}")
    except ssl.SSLError as error:
        if error.reason == "KEY_VALUES_MISMATCH":
            sys.exit(f"The private key in {args.key} does not match the certificate in {args.cert}.")
        sys.exit(f"Could not use {args.cert} with {args.key}: {error.reason or error}")
    except (OSError, ValueError) as error:
        sys.exit(f"TLS check failed for {args.hostname} ({args.cert}, {args.key}): {error}")
    print(f"OK {args.hostname}: trusted certificate chain and matching private key.")


if __name__ == "__main__":
    main()
