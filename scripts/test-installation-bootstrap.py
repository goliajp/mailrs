#!/usr/bin/env python3
"""Exercise both V3 host bootstrap programs and reopen the shared volume."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import time


def docker(*args):
    return subprocess.check_output(["docker", *args], text=True).strip()


def exercise(bin_dir):
    programs = [bin_dir / name for name in ("mailrs-bootstrap-admin", "mailrs-pg-bootstrap-admin")]
    config = Path("deploy/kevy.toml").resolve(strict=True)
    volume = docker("volume", "create")
    original = None
    try:
        for _ in range(2):
            container = docker("run", "-d", "-p", "127.0.0.1::6379", "-v", f"{volume}:/data",
                               "-v", f"{config}:/etc/kevy/kevy.toml:ro",
                               "ghcr.io/goliajp/kevy:7.0.0")
            try:
                endpoint = docker("port", container, "6379/tcp")
                env = dict(os.environ, MAILRS_KEVY_URL="kevy://" + endpoint)
                # Warm up the network store before exercising the first binary.
                for attempt in range(100):
                    first = subprocess.run([programs[0], "init", "Host-Owner"], env=env,
                                           capture_output=True, text=True)
                    if first.returncode == 0:
                        break
                    if attempt == 99 or "store unavailable" not in first.stderr:
                        raise RuntimeError(first.stderr)
                    time.sleep(0.1)
                if original is None:
                    original = first.stdout
                if first.stdout != original:
                    raise RuntimeError("installation identity changed after reopening the volume")
                for binary in programs:
                    again = subprocess.check_output([binary, "init", "host-owner"], env=env, text=True)
                    if again != original:
                        raise RuntimeError("bootstrap programs returned different identities")
                    counts = subprocess.check_output(
                        [binary, "inventory-web-overrides"], env=env,
                        input='{"items":[{"address":"review@example.test"}]}', text=True,
                    )
                    if json.loads(counts).get("stored_documents") != 0:
                        raise RuntimeError("an empty side-store reported historical override documents")
                    denied = subprocess.run([binary, "init", "different"], env=env,
                                            capture_output=True, text=True)
                    if not denied.returncode or "already initialized" not in denied.stderr:
                        raise RuntimeError("bootstrap did not refuse a replacement")
            finally:
                try:
                    docker("stop", container)
                finally:
                    docker("rm", "-fv", container)
    finally:
        docker("volume", "rm", volume)
    print("Both bootstrap programs retained the same installation and administrator after a cold restart.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", type=Path, default=Path("target/debug"))
    exercise(parser.parse_args().bin_dir.resolve())
