#!/usr/bin/env python3
"""Create a mailbox on this installation through its private core service."""
import argparse
import getpass
import json
from pathlib import Path
import subprocess
import sys

from configure import dns_name


def mailbox_address(value):
    local, separator, domain = value.partition("@")
    if (not separator or not local or "@" in domain or local in (".", "..")
            or any(ch in "/\\" or ch.isspace() or not ch.isprintable() for ch in local)):
        raise argparse.ArgumentTypeError("enter a mailbox address such as reader@example.org")
    return f"{local}@{dns_name(domain)}"


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("address", type=mailbox_address)
parser.add_argument("--name", default="", help="display name")
args = parser.parse_args()
password = getpass.getpass("New mailbox password: ")
if not password or password != getpass.getpass("Repeat password: "):
    parser.error("enter the same nonempty password twice")
if not 12 <= len(password) <= 1024:
    parser.error("use a password between 12 and 1024 characters")
try:
    common = Path(__file__).with_name("common-passwords.txt").read_text(encoding="utf-8").splitlines()
except OSError:
    sys.exit("Could not read the common-password list. Run create-mailbox.py from the complete installation kit.")
if password.lower() in {word for word in common if word and not word.startswith("#")}:
    parser.error("this password is commonly used; choose another")
payload = {"address": args.address, "display_name": args.name, "password": password}
try:
    result = subprocess.run(
        ["docker", "compose", "exec", "-T", "core", "sh", "-ec",
         'domains=$(printf "%s" "${MAILRS_LOCAL_DOMAINS:?missing configured mail domains}" | '
         'tr "[:upper:]" "[:lower:]" | tr -d "[:space:]"); case ",$domains," in '
         '*",$1,"*) ;; *) printf wrong-domain; exit 0 ;; esac; '
         'curl -sS -o /dev/null -w "%{http_code}" -H "Authorization: Bearer $MAILRS_CORE_API_SECRET" '
         '-H "Content-Type: application/json" --data-binary @- http://localhost:3301/v1/admin/accounts',
         'create-mailbox', args.address.rsplit('@', 1)[1]],
        cwd=Path(__file__).resolve().parent, input=json.dumps(payload), text=True,
        stdout=subprocess.PIPE,
    )
except OSError as error:
    sys.exit(f"Could not run Docker Compose: {error}")
if result.returncode:
    sys.exit("Could not reach the mailbox service. Check docker compose ps and retry.")
status = result.stdout.strip()
if status == "wrong-domain":
    sys.exit("This email domain is not served by this installation. Check the address and MAILRS_DOMAIN.")
if status == "409":
    sys.exit("This mailbox address is already in use or awaiting deletion.")
if status not in ("200", "201", "204"):
    sys.exit(f"Mailbox creation failed (HTTP {status}). Check the core service logs.")
print(f"Created mailbox {args.address}")
