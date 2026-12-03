#!/usr/bin/env python3
"""Manage an age-encrypted recovery kit from the installation custodian's device."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import shlex
import subprocess
import sys


def run(command, data=None, cwd=None):
    return subprocess.run(command, input=data, stdin=subprocess.DEVNULL if data is None else None,
                          stdout=subprocess.PIPE, check=True, cwd=cwd).stdout


def host(args, operation, payload=None):
    command = ["docker", "compose", "run", "--rm", "--no-deps", "-T",
               "--entrypoint", "mailrs-bootstrap-admin", args.core_service, operation]
    if args.core_service == "fastcore":
        command = ["env", "MAILRS_FASTCORE_PULL_POLICY=never", *command]
    cwd = args.installation
    if args.ssh:
        if args.ssh.startswith("-") or not args.installation.is_absolute():
            raise ValueError("Use an SSH destination and an absolute installation directory")
        remote = "cd " + shlex.quote(str(cwd)) + " && exec " + shlex.join(command)
        command = ["ssh", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "--", args.ssh, remote]
        cwd = None
    return run(command, None if payload is None else json.dumps(payload).encode(), cwd)


def private_file(path, data):
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "wb") as stream:
        stream.write(data)
        stream.flush()
        os.fsync(stream.fileno())
    directory = os.open(path.parent, os.O_RDONLY)
    try:
        os.fsync(directory)
    finally:
        os.close(directory)


def digest(text):
    return hashlib.sha256(text.encode("ascii")).hexdigest()


def storage_key(generation):
    if not re.fullmatch(r"[0-9a-f]{32}", generation):
        raise ValueError("Invalid recovery generation")
    return "mailrs.installation-recovery." + generation


def read_ciphertext(args, generation):
    if args.file:
        return args.file.read_bytes()
    return run(["devops", "secrets", "get", storage_key(generation)])


def prepare(args):
    status = json.loads(host(args, "kit-status"))
    generation = secrets.token_hex(16)
    kit = {"version": 3, "installation": status["installation"], "owner_id": status.get("owner_id", status["founder"]),
           "previous_epoch": status["epoch"], "generation": generation, "custodian": digest(args.recipient),
           "codes": [secrets.token_hex(32) for _ in range(8)]}
    if args.handoff:
        pending = json.loads(host(args, "kit-handoff-status")).get("offer")
        if not pending or pending["id"] != args.handoff:
            raise ValueError("Ownership offer is no longer current")
        kit["owner_id"] = pending["to_id"]
        kit["handoff"] = args.handoff
    ciphertext = run(["age", "--armor", "--recipient", args.recipient], json.dumps(kit).encode())
    if args.file:
        private_file(args.file, ciphertext)
    else:
        run(["devops", "secrets", "set", storage_key(generation), "--note",
             "Mailrs installation owner recovery kit (age)"], ciphertext)
    if ciphertext.strip() != read_ciphertext(args, generation).strip():
        raise ValueError("Encrypted recovery kit did not survive read-back")
    print(generation)


def open_kit(args):
    storage_key(args.generation)
    ciphertext = read_ciphertext(args, args.generation)
    kit = json.loads(run(["age", "--decrypt", "--identity", str(args.identity)], ciphertext))
    if (kit["version"] != 3 or kit["generation"] != args.generation or len(kit["codes"]) != 8
            or not all(isinstance(code, str) and re.fullmatch(r"[0-9a-f]{64}", code) for code in kit["codes"])
            or len(set(kit["codes"])) != 8):
        raise ValueError("Decrypted kit does not match the requested generation")
    return kit


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--installation", type=Path, default=Path(__file__).resolve().parent)
    parser.add_argument("--core-service", choices=("core", "fastcore"), default="core",
                        help="Compose service that provides the installation administrator executable")
    parser.add_argument("--ssh", help="run the host command over SSH; the age identity stays on this device")
    actions = parser.add_subparsers(dest="action", required=True)
    actions.add_parser("status")
    for name in ("prepare", "activate", "redeem", "stage-handoff"):
        command = actions.add_parser(name)
        store = command.add_mutually_exclusive_group(required=True)
        store.add_argument("--file", type=Path, help="local encrypted kit")
        store.add_argument("--secretstore", action="store_true", help="use DevOps SecretStore")
        if name == "prepare":
            command.add_argument("--handoff", help="prepare for the named ownership offer")
            command.add_argument("--recipient", required=True, help="age public recipient")
        else:
            command.add_argument("--identity", required=True, type=Path)
            command.add_argument("--generation", required=True)
        if name == "stage-handoff":
            command.add_argument("--proof-file", required=True, type=Path, help="new private file for the receiving administrator")
        if name == "redeem":
            command.add_argument("--number", type=int, choices=range(1, 9), required=True)
            command.add_argument("--enrollment-file", type=Path, required=True)
    args = parser.parse_args()
    if args.action == "status":
        print(host(args, "kit-status").decode().strip())
    elif args.action == "prepare":
        prepare(args)
    else:
        kit = open_kit(args)
        codes = kit.pop("codes")
        del kit["version"]
        if "founder" in kit:
            kit["owner_id"] = kit.pop("founder")
        if args.action == "stage-handoff":
            handoff = kit.pop("handoff")
            private_file(args.proof_file, (codes[0] + "\n").encode())
            host(args, "kit-handoff-stage", {"id": handoff, "kit": {**kit, "proofs": [digest(code) for code in codes]}})
            print("Kit staged. Accept the handoff in the administrator console using the private proof file.")
        elif args.action == "activate":
            host(args, "kit-activate", {**kit, "proofs": [digest(code) for code in codes]})
            print("Recovery generation activated:", args.generation)
        else:
            status = json.loads(host(args, "kit-status"))
            if (status.get("owner_id", status["founder"]) != kit["owner_id"]
                    or any(status[key] != kit[key] for key in ("generation", "installation"))):
                raise ValueError("Kit is not active for this installation")
            grant = secrets.token_urlsafe(32)
            private_file(args.enrollment_file, (grant + "\n").encode())
            host(args, "kit-redeem", {"generation": args.generation, "code": codes[args.number - 1],
                                      "enrollment_grant": grant})
            print("Open /admin/enroll within ten minutes. Enrollment file:", args.enrollment_file)


if __name__ == "__main__":
    try:
        main()
    except (OSError, subprocess.CalledProcessError, ValueError, KeyError) as error:
        sys.exit(f"Recovery operation failed ({type(error).__name__}). Check kit status before retrying.")
