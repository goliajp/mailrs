#!/usr/bin/env python3
"""Create a mailbox on this installation through its private core service."""
import argparse
import getpass
import json
from pathlib import Path
import subprocess
import sys

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("address")
parser.add_argument("--name", default="", help="display name")
args = parser.parse_args()
password = getpass.getpass("New mailbox password: ")
if not password or password != getpass.getpass("Repeat password: "):
    parser.error("enter the same nonempty password twice")
payload = {"address": args.address, "display_name": args.name, "password": password}
try:
    result = subprocess.run(
        ["docker", "compose", "exec", "-T", "core", "sh", "-ec",
         'curl -sS -o /dev/null -w "%{http_code}" -H "Authorization: Bearer $MAILRS_CORE_API_SECRET" '
         '-H "Content-Type: application/json" --data-binary @- http://localhost:3301/v1/admin/accounts'],
        cwd=Path(__file__).resolve().parent, input=json.dumps(payload), text=True,
        stdout=subprocess.PIPE,
    )
except OSError as error:
    sys.exit(f"Could not run Docker Compose: {error}")
if result.returncode:
    sys.exit("Could not reach the mailbox service. Check docker compose ps and retry.")
status = result.stdout.strip()
if status == "409":
    sys.exit("This mailbox address is already in use or awaiting deletion.")
if status not in ("200", "201", "204"):
    sys.exit(f"Mailbox creation failed (HTTP {status}). Check the core service logs.")
print(f"Created mailbox {args.address}")
