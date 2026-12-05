#!/usr/bin/env python3
"""Initialize an installation administrator or migrate a legacy mailbox grant."""
import argparse
import fcntl
import os
from pathlib import Path
import secrets
import signal
import subprocess
import sys
import time
from urllib.parse import quote

from configure import mailbox_address


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--installation", type=Path, default=Path(__file__).resolve().parent,
                        help="directory containing the installation Compose file")
    parser.add_argument("--core-service", choices=("core", "fastcore"), default="core",
                        help="Compose service for independent administrator operations")
    identity = parser.add_mutually_exclusive_group(required=True)
    identity.add_argument("--status", action="store_true", help="show the installation identity as JSON")
    identity.add_argument("address", nargs="?", type=mailbox_address, help="legacy setup with an existing mailbox")
    identity.add_argument("--username", help="initialize the independent V3 administrator")
    identity.add_argument("--add-instance-admin", metavar="USERNAME", help="provision another administrator with instance-wide authority")
    identity.add_argument("--recover", metavar="USERNAME", help="replace this administrator's enrolled factor from the installation host")
    identity.add_argument("--reissue", metavar="USERNAME", help="renew an existing administrator's unfinished enrollment")
    parser.add_argument("--enrollment-file", type=Path, metavar="PATH",
                        help="save a ten-minute first-factor grant in a new private file")
    args = parser.parse_args()
    if args.enrollment_file is None and (args.recover is not None or args.reissue is not None):
        parser.error("Recovery and reissue require --enrollment-file for the new grant")
    if args.enrollment_file is not None:
        if args.status or args.address is not None:
            parser.error("--enrollment-file requires an independent administrator username")
        args.enrollment_file = args.enrollment_file.absolute()
    if args.address is not None and args.core_service != "core":
        parser.error("Legacy mailbox setup requires the self-host core service")
    os.chdir(args.installation)
    if args.address is None:
        command = ["docker", "compose", "run", "--rm", "--no-deps", "-T",
                   "--entrypoint", "mailrs-bootstrap-admin", args.core_service]
        if args.core_service == "fastcore":
            command = ["env", "MAILRS_FASTCORE_PULL_POLICY=never", *command]
        if args.status:
            subprocess.run([*command, "installation-status"], stdin=subprocess.DEVNULL, check=True)
            return
        if args.username is not None:
            subprocess.run([*command, "init", args.username], stdin=subprocess.DEVNULL, check=True)
        elif args.add_instance_admin is not None:
            subprocess.run([*command, "add-instance-admin", args.add_instance_admin], stdin=subprocess.DEVNULL, check=True)
        if args.enrollment_file is not None:
            token = secrets.token_urlsafe(32).encode("ascii") + b"\n"
            fd = os.open(args.enrollment_file, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
            with os.fdopen(fd, "wb") as stream:
                stream.write(token)
                stream.flush()
                os.fsync(stream.fileno())
            # Persist the directory entry as well as the file before retiring the old factor.
            directory = os.open(args.enrollment_file.parent, os.O_RDONLY)
            try:
                os.fsync(directory)
            finally:
                os.close(directory)
            if args.recover is not None:
                action = ["recover", args.recover]
            else:
                name = next(value for value in (args.reissue, args.username, args.add_instance_admin) if value is not None)
                action = ["enroll", name]
            subprocess.run([*command, *action], input=token, check=True)
            print(f"Enrollment grant saved to {args.enrollment_file}. It expires in ten minutes.")
        return
    # Hold the installation directory through restart. A second operator cannot
    # reopen the core while the first grant still owns its storage.
    directory = os.open(".", os.O_RDONLY)
    try:
        try:
            fcntl.flock(directory, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            sys.exit("Administrator setup is already running in this installation.")
        return grant(args.address)
    finally:
        os.close(directory)


def grant(address):
    compose = ["docker", "compose"]
    # HEAD checks this exact account without returning its record.
    url = "http://localhost:3301/v1/admin/accounts/" + quote(address, safe="") + "/credentials"
    probe = subprocess.run([
        *compose, "exec", "-T", "core", "sh", "-ec",
        'command -v mailrs-bootstrap-admin >/dev/null && '
        'curl --silent --show-error --head --max-time 10 --output /dev/null '
        '--write-out "%{http_code}" -H "Authorization: Bearer $MAILRS_CORE_API_SECRET" "$1"',
        "setup-admin", url,
    ], capture_output=True, text=True)
    if probe.returncode:
        sys.exit("Check that the core is running and its image includes curl and mailrs-bootstrap-admin.")
    if probe.stdout.strip() == "404":
        sys.exit("Mailbox not found. Check the exact address or create it with create-mailbox.py first.")
    if probe.stdout.strip() != "200":
        sys.exit(f"Could not verify the mailbox (HTTP {probe.stdout.strip()}). Check the core service.")

    roles = ["web", "receiver", "core"]
    status = subprocess.check_output([*compose, "ps", "--all", "--format", "{{.Service}} {{.State}}",
                                      *roles], text=True)
    running = set()
    for line in status.splitlines():
        role, state = line.split()
        if state == "running":
            running.add(role)
        elif state not in ("created", "exited"):
            sys.exit(f"Check docker compose ps: {role} is {state}. Retry after service state is stable.")
    active = [role for role in roles if role in running]
    if "core" not in active:
        sys.exit("The core must be running before administrator setup.")

    start_help = subprocess.check_output([*compose, "start", "--help"], text=True)
    native_wait = {"--wait", "--wait-timeout"}.issubset(start_help.split())
    start = [*compose, "start"]
    if native_wait:
        start.extend(["--wait", "--wait-timeout", "180"])
    start.extend(reversed(active))

    try:
        subprocess.run([*compose, "stop", *active], check=True)
        subprocess.run([*compose, "run", "--rm", "--no-deps", "-T", "--entrypoint",
                        "mailrs-bootstrap-admin", "core", address], check=True)
    finally:
        if subprocess.run(start).returncode:
            sys.exit("Check docker compose ps and logs. Retry: " + " ".join(start))
        if not native_wait:
            wait_for_health(compose, active)
        resumed = subprocess.check_output([*compose, "ps", "--status", "running", "--services", *active], text=True)
        missing = sorted(set(active).difference(resumed.splitlines()))
        if missing:
            sys.exit("Services missing after restart: " + ", ".join(missing) +
                     ". Inspect docker compose ps --all and restore the affected services.")


def wait_for_health(compose, active):
    deadline = time.monotonic() + 180
    while True:
        status = subprocess.check_output([*compose, "ps", "--all", "--format",
                                          "{{.Service}} {{.State}} {{.Health}}", *active], text=True)
        ready = set()
        for line in status.splitlines():
            role, state, *health = line.split()
            if state == "running" and health == ["healthy"]:
                ready.add(role)
            elif state in ("exited", "dead") or health == ["unhealthy"]:
                sys.exit(f"{role} failed to recover ({line}). Check docker compose logs {role}.")
        pending = sorted(set(active) - ready)
        if not pending:
            return
        if time.monotonic() >= deadline:
            sys.exit("Timed out waiting for healthy services: " + ", ".join(pending) +
                     ". Check docker compose ps and logs.")
        time.sleep(1)


def interrupted(signum, frame):
    raise SystemExit(128 + signum)


if __name__ == "__main__":
    for sig in (signal.SIGHUP, signal.SIGTERM, signal.SIGINT):
        signal.signal(sig, interrupted)
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
    except OSError as error:
        sys.exit(str(error))
