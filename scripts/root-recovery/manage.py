#!/usr/bin/env python3
"""Prepare, verify, activate and rotate this installation's offline recovery kit."""

import argparse
import hashlib
import json
import re
import secrets
import shlex
import subprocess
import sys
from pathlib import Path


def run(args, data=None):
    return subprocess.run(args, input=data, stdout=subprocess.PIPE, check=True).stdout


def host(args, **request):
    if args.host.startswith("-"):
        raise SystemExit("Invalid SSH destination")
    request["address"] = args.address
    remote = shlex.join(["python3", "-", json.dumps(request)])
    payload = Path(__file__).with_name("host.py").read_bytes()
    return json.loads(run(["ssh", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes",
                           args.host, remote], payload))


def prepare(args):
    before = host(args, action="status")
    gen = "mailrs.root-recovery." + secrets.token_hex(12)
    kit = dict(version=1, host=args.host, principal=before["principal"], generation=gen,
               previous=before["generation"], codes=["MR-" + secrets.token_hex(16) for _ in range(8)])
    encrypted = run(["age", "--armor", "--recipient", args.recipient], json.dumps(kit).encode())
    run(["devops", "secrets", "set", gen, "--note", "Mailrs offline root recovery kit (age)"], encrypted)
    if run(["devops", "secrets", "get", gen]).strip() != encrypted.strip():
        raise SystemExit("SecretStore read-back failed. The active kit is unchanged.")
    print(f"Kit prepared in DevOps SecretStore: {gen}\nVerify and activate from your trusted device.")


def open_kit(args):
    if not re.fullmatch(r"mailrs\.root-recovery\.[0-9a-f]{24}", args.kit):
        raise SystemExit("Invalid kit identifier")
    encrypted = run(["devops", "secrets", "get", args.kit])
    kit = json.loads(run(["age", "--decrypt", "--identity", args.identity], encrypted))
    codes = kit["codes"]
    if (kit["version"] != 1 or kit["generation"] != args.kit or kit["host"] != args.host
            or len(set(codes)) != 8 or len(codes) != 8
            or not all(re.fullmatch(r"MR-[0-9a-f]{32}", c) for c in codes)):
        raise SystemExit("The recovered kit does not match this installation")
    if kit["principal"].rsplit(":", 1)[0] != args.address:
        raise SystemExit("The recovery kit belongs to another account")
    return kit


def activate(args):
    kit = open_kit(args)
    hashes = [hashlib.sha256(c.encode()).hexdigest() for c in kit["codes"]]
    status = host(args, action="activate", generation=args.kit, previous=kit["previous"],
                  principal=kit["principal"], proofs=hashes)
    print(f"Active kit: {status['generation']} · {status['remaining']} unused codes")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", required=True, help="trusted Mailrs production SSH destination")
    parser.add_argument("--address", required=True, help="active super administrator's primary address")
    commands = parser.add_subparsers(dest="action", required=True)
    commands.add_parser("status", help="show the active kit and remaining codes")
    create = commands.add_parser("prepare", help="encrypt a fresh kit and save it to DevOps SecretStore")
    create.add_argument("--recipient", required=True, help="owner's offline age public key")
    apply = commands.add_parser("activate", help="verify decryption and replace the previous kit")
    apply.add_argument("--kit", required=True)
    apply.add_argument("--identity", required=True, help="local age identity file or hardware identity reference file")
    show = commands.add_parser("code", help="show one offline code on your private terminal")
    show.add_argument("--kit", required=True)
    show.add_argument("--identity", required=True)
    show.add_argument("--number", type=int, choices=range(1, 9), required=True)
    args = parser.parse_args()
    if args.action == "prepare":
        prepare(args)
    elif args.action == "code":
        if not sys.stdout.isatty():
            raise SystemExit("Open a private terminal to display a recovery code.")
        kit = open_kit(args)
        print(kit["codes"][args.number - 1])
    elif args.action == "activate":
        activate(args)
    else:
        current = host(args, action="status")
        print(f"Account: {args.address}\nActive kit: {current['generation'] or 'none'}\nUnused codes: {current['remaining']}")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError:
        sys.exit("Operation failed. Check the active kit with status before retrying.")
