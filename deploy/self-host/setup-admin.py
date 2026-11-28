#!/usr/bin/env python3
"""Grant the first administrator access on a running installation."""
import argparse
import fcntl
import os
from pathlib import Path
import signal
import subprocess
import sys

from configure import mailbox_address


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("address", type=mailbox_address, help="exact address of an existing mailbox")
    args = parser.parse_args()
    os.chdir(Path(__file__).resolve().parent)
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
    if subprocess.run([*compose, "exec", "-T", "core", "sh", "-ec",
                       "command -v mailrs-bootstrap-admin >/dev/null"]).returncode:
        sys.exit("Check that the core is running and its image includes mailrs-bootstrap-admin.")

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
    if not {"--wait", "--wait-timeout"}.issubset(start_help.split()):
        sys.exit("Update the Docker Compose plugin before administrator setup. "
                 "Its start command must support --wait and --wait-timeout.")

    try:
        subprocess.run([*compose, "stop", *active], check=True)
        subprocess.run([*compose, "run", "--rm", "--no-deps", "-T", "--entrypoint",
                        "mailrs-bootstrap-admin", "core", address], check=True)
    finally:
        if subprocess.run([*compose, "start", "--wait", "--wait-timeout", "180",
                           *reversed(active)]).returncode:
            sys.exit("Check docker compose ps and logs. Retry: docker compose start --wait " + " ".join(reversed(active)))
        resumed = subprocess.check_output([*compose, "ps", "--status", "running", "--services", *active], text=True)
        missing = sorted(set(active).difference(resumed.splitlines()))
        if missing:
            sys.exit("Services missing after restart: " + ", ".join(missing) +
                     ". Inspect docker compose ps --all and restore the affected services.")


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
