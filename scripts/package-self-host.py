#!/usr/bin/env python3
"""Create the versioned self-host installation kit and its SHA-256 checksum."""

import argparse
import gzip
import hashlib
import io
import re
import tarfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FILES = (
    "deploy/kevy.toml",
    "deploy/self-host/README.md",
    "deploy/self-host/compose.yml",
    "deploy/self-host/compose.pg.yml",
    "deploy/self-host/create-mailbox.py",
    "deploy/self-host/configure.py",
    "deploy/self-host/check-mail-ports.py",
    "deploy/self-host/check-client-settings.py",
    "deploy/self-host/volume-backup.py",
    "scripts/test-self-host.py",
    "scripts/self_host_peer.py",
    "scripts/self_host_tls.py",
    "scripts/self_host_dav.py",
    "scripts/self_host_import.py",
    "scripts/self_host_recovery.py",
    "scripts/self-host-requirements.txt",
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version", help="Mailrs image version without the leading v")
    parser.add_argument("output", type=Path, help="destination directory")
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9][A-Za-z0-9.-]*)?", args.version):
        parser.error("expected a release version such as 2.264.0")
    name = f"mailrs-self-host-{args.version}"
    args.output.mkdir(parents=True, exist_ok=True)
    archive = args.output / f"{name}.tar.gz"
    # Only distribute public release inputs. An operator may already have keys
    # and a private .env in their deployment directory.
    entries = {path: (ROOT / path).read_bytes() for path in FILES}
    entries["deploy/self-host/VERSION"] = (args.version + "\n").encode()
    with archive.open("xb") as target, gzip.GzipFile(filename="", fileobj=target, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w|") as tar:
            for path, content in entries.items():
                entry = tarfile.TarInfo(f"{name}/{path}")
                entry.mode = 0o644
                entry.size = len(content)
                tar.addfile(entry, io.BytesIO(content))
    checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
    archive.with_suffix(".gz.sha256").write_text(f"{checksum}  {archive.name}\n")
    print(archive)


if __name__ == "__main__":
    main()
