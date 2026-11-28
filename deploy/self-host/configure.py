#!/usr/bin/env python3
"""Prepare a new Mailrs installation and print its public DKIM DNS record."""

import argparse
import base64
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys
import tempfile


def ascii_domain(value):
    return value.removesuffix(".").encode("idna").decode("ascii").lower()


def dns_name(value):
    try:
        name = ascii_domain(value)
    except UnicodeError as error:
        raise argparse.ArgumentTypeError("invalid DNS name") from error
    labels = name.split(".")
    if (len(name) > 253 or len(labels) < 2 or labels[-1].isdigit()
            or not all(re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", label) for label in labels)):
        raise argparse.ArgumentTypeError("expected a fully qualified DNS name")
    return name


def mailbox_address(value):
    local, separator, domain = value.partition("@")
    if (not separator or not local or "@" in domain or local in (".", "..")
            or any(ch in "/\\" or ch.isspace() or not ch.isprintable() for ch in local)):
        raise argparse.ArgumentTypeError("enter a mailbox address such as reader@example.org")
    return f"{local}@{dns_name(domain)}"


def write_new(path, data):
    # Publish the whole file at once. Another invocation can win the link,
    # but neither a retry nor a concurrent run can replace an installed key.
    with tempfile.NamedTemporaryFile(dir=path.parent) as pending:
        pending.write(data)
        pending.flush()
        os.fsync(pending.fileno())
        os.link(pending.name, path)


def rsa_public_key(pem):
    # The sender reads UTF-8 PEM without a passphrase. OpenSSL also
    # accepts DER and encrypted keys with an empty password by default.
    try:
        lines = pem.decode("utf-8").splitlines()
    except UnicodeDecodeError:
        lines = []
    headers = {"-----BEGIN PRIVATE KEY-----", "-----BEGIN RSA PRIVATE KEY-----"}  # alt:allow-secret (format labels)
    if (headers.isdisjoint(lines)
            or any(line.startswith("Proc-Type:") and "ENCRYPTED" in line for line in lines)):
        raise ValueError("The DKIM signing key must be an unencrypted RSA private key in PEM format.")
    try:
        return subprocess.check_output(["openssl", "rsa", "-inform", "PEM", "-passin", "pass:",
                                        "-pubout", "-outform", "DER"], input=pem, stderr=subprocess.PIPE)
    except subprocess.CalledProcessError:
        raise ValueError("OpenSSL could not read the DKIM signing key as an RSA private key.") from None


def signing_public_key(pem):
    public = rsa_public_key(pem)
    modulus = subprocess.check_output(["openssl", "rsa", "-pubin", "-inform", "DER", "-modulus", "-noout"],
                                      input=public, stderr=subprocess.PIPE)
    bits = int(modulus.strip().split(b"=", 1)[1], 16).bit_length()
    if not 2048 <= bits <= 8192:
        raise ValueError(f"The sender supports RSA signing keys from 2048 to 8192 bits; this key has {bits} bits. "
                         "Keep the existing key and plan a DKIM key rotation before switching traffic.")
    # DKIM rsa-sha256 uses PKCS#1 v1.5 padding. OpenSSL can export the
    # public part of a PSS-only key even though the sender cannot use it.
    try:
        subprocess.run(["openssl", "dgst", "-sha256", "-sign", "/dev/stdin", "-passin", "pass:",
                        "-sigopt", "rsa_padding_mode:pkcs1", os.devnull],
                       input=pem, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, check=True)
    except subprocess.CalledProcessError:
        raise ValueError("The DKIM key cannot sign using RSA PKCS#1 v1.5 with SHA-256. "
                         "Use an unrestricted RSA signing key.") from None
    return public


def dkim_value(public):
    return "v=DKIM1; k=rsa; p=" + base64.b64encode(public).decode("ascii")


def dkim_record(domain, public):
    record = dkim_value(public)
    chunks = " ".join(f'"{record[i:i + 255]}"' for i in range(0, len(record), 255))
    return f"mail._domainkey.{domain}. IN TXT {chunks}"


def release_images(contents, version):
    """Read both immutable references emitted by the release workflow."""
    expected = (f"ghcr.io/goliajp/mailrs:{version}", f"ghcr.io/goliajp/mailrs-pg-core:{version}-pg")
    images = {}
    for line in contents.splitlines():
        tag, sep, digest = line.partition("@")
        if tag not in expected or tag in images or not sep or not re.fullmatch(r"sha256:[a-f0-9]{64}", digest):
            raise ValueError("invalid or mismatched reference in release image list")
        images[tag] = line
    if len(images) != len(expected):
        raise ValueError("release image list must contain both the Mailrs and PostgreSQL core references")
    return images[expected[0]].removeprefix("ghcr.io/goliajp/mailrs:"), images[expected[1]]


EXISTING_ENV = (
    "This installation already has a .env file. Keep it and the existing dkim/mail.key.\n"
    "If setup was interrupted, follow ‘Resume an interrupted setup’ in README.md.\n"
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--domain", required=True, type=dns_name, help="domain for email addresses")
    parser.add_argument("--hostname", required=True, type=dns_name, help="public hostname of the mail server")
    parser.add_argument("--version", help="Mailrs image tag (defaults to VERSION in the installation kit)")
    parser.add_argument("--release-images", type=Path, help="pin Mailrs images using the image list from this release")
    storage = parser.add_mutually_exclusive_group()
    storage.add_argument("--postgres", action="store_true", help="select the PostgreSQL 18 core for this release")
    storage.add_argument("--pg-core-image", help="select PostgreSQL 18 using this SQL core image")
    args = parser.parse_args()
    if args.pg_core_image and not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9./_:@-]*", args.pg_core_image):
        parser.error("invalid PostgreSQL core image reference")
    install = Path(__file__).resolve().parent
    env = install / ".env"
    if os.path.lexists(env):
        parser.exit(1, EXISTING_ENV)
    version = args.version
    if version is None:
        version_file = install / "VERSION"
        if not version_file.is_file():
            parser.error("supply --version when installing from a source checkout")
        version = version_file.read_text().strip()
    if not re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_.-]{0,127}(?:@sha256:[a-f0-9]{64})?", version):
        parser.error("invalid mail image tag")

    pg_image = args.pg_core_image
    if args.postgres:
        if len(version) > 125 or not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9][A-Za-z0-9.-]*)?", version):
            parser.error("--postgres needs a release version; use --pg-core-image for a custom or digest-pinned installation")
        pg_image = f"ghcr.io/goliajp/mailrs-pg-core:{version}-pg"

    image_list = args.release_images
    bundled_images = install / "release-images.txt"
    if image_list is None and args.version is None and os.path.lexists(bundled_images):
        image_list = bundled_images
    if image_list is not None:
        if (args.release_images and args.pg_core_image) or "@" in version:
            parser.error("--release-images supplies the digests; select the SQL core with --postgres")
        try:
            version, pinned_pg = release_images(image_list.read_text(encoding="ascii"), version)
        except (OSError, ValueError) as error:
            parser.error(str(error))
        if args.postgres:
            pg_image = pinned_pg

    key = install / "dkim/mail.key"
    key.parent.mkdir(mode=0o700, exist_ok=True)
    if not key.exists():
        private = subprocess.check_output(["openssl", "genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048"],
                                          stderr=subprocess.PIPE)
        try:
            write_new(key, private)
        except FileExistsError:
            pass
    public = signing_public_key(key.read_bytes())
    (install / "certs").mkdir(mode=0o700, exist_ok=True)
    contents = (f"MAILRS_VERSION={version}\nMAILRS_HOSTNAME={args.hostname}\n"
                f"MAILRS_DOMAIN={args.domain}\nMAILRS_CORE_API_SECRET={secrets.token_hex(32)}\n")
    if pg_image:
        contents += ("COMPOSE_FILE=compose.yml:compose.pg.yml\n"
                     f"MAILRS_PG_CORE_IMAGE={pg_image}\n"
                     f"MAILRS_PG_PASSWORD={secrets.token_hex(32)}\n")
    try:
        write_new(env, contents.encode())
    except FileExistsError:
        parser.exit(1, EXISTING_ENV)
    backend = "PostgreSQL 18" if pg_image else "Kevy"
    print(f"Configured {args.hostname} for {args.domain} with {backend} mailbox storage.")
    if image_list == bundled_images and not args.pg_core_image:
        selected = "postgres" if pg_image else "kevy"
        print(f"Before starting services, run: python3 check-release.py --expect-backend {selected} --check-configured-volumes")
        print(f"After docker compose up -d --wait, run: python3 check-release.py --running --expect-backend {selected}")
    print("Install the certificate chain in certs/fullchain.pem and its key in certs/privkey.pem.")
    print(f"Follow the file permissions in README.md, then run: python3 check-tls.py {args.hostname}")
    print(f"After publishing the record below, check it with: python3 check-dkim.py {args.domain}")
    print("Publish this DNS record:")
    print(dkim_record(args.domain, public))


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError:
        sys.exit("OpenSSL could not generate or read the RSA signing key. Check dkim/mail.key and its permissions.")
    except (OSError, ValueError) as error:
        sys.exit(str(error))
