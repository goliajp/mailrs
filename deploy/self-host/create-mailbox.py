#!/usr/bin/env python3
"""Create a mailbox on this installation through its private core service."""
import argparse
import getpass
import json
from pathlib import Path
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("address")
parser.add_argument("--name", default="", help="display name")
args = parser.parse_args()
password = getpass.getpass("New mailbox password: ")
if not password or password != getpass.getpass("Repeat password: "):
    parser.error("enter the same nonempty password twice")
payload = {"address": args.address, "display_name": args.name, "password": password}
subprocess.run(
    ["docker", "compose", "exec", "-T", "core", "sh", "-ec",
     'curl --fail-with-body -sS -o /dev/null -H "Authorization: Bearer $MAILRS_CORE_API_SECRET" '
     '-H "Content-Type: application/json" --data-binary @- http://localhost:3301/v1/admin/accounts'],
    cwd=Path(__file__).resolve().parent, input=json.dumps(payload).encode(), check=True,
)
print(f"Created mailbox {args.address}")
