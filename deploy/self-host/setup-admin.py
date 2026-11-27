#!/usr/bin/env python3
"""Grant the first administrator access on a running installation."""
import argparse
import fcntl
import os
from pathlib import Path
import signal
import subprocess
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("address", help="exact address of an existing mailbox")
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

    try:
        subprocess.run([*compose, "stop", "web", "receiver", "core"], check=True)
        subprocess.run([*compose, "run", "--rm", "--no-deps", "-T", "--entrypoint",
                        "mailrs-bootstrap-admin", "core", address], check=True)
    finally:
        if subprocess.run([*compose, "start", "--wait", "--wait-timeout", "180",
                           "core", "receiver", "web"]).returncode:
            sys.exit("Check docker compose ps and logs. Restore service with docker compose up -d --wait.")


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
