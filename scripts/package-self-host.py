#!/usr/bin/env python3
"""Create the versioned self-host installation kit and its SHA-256 checksum."""

import argparse
import gzip
import hashlib
import io
import json
import os
import re
import runpy
import tarfile
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FILES = (
    "LICENSE-APACHE",
    "LICENSE-MIT",
    "crates/fraud/data/jp-bank-names.NOTICE",
    "crates/ocr/models.tsv",
    "deploy/kevy.toml",
    "deploy/self-host/README.md",
    "deploy/self-host/compose.yml",
    "deploy/self-host/compose.pg.yml",
    "deploy/self-host/create-mailbox.py",
    "deploy/self-host/setup-admin.py",
    "deploy/self-host/recovery-kit.py",
    "deploy/self-host/inventory-agent-keys.py",
    "deploy/self-host/common-passwords.txt",
    "deploy/self-host/configure.py",
    "deploy/self-host/check-dkim.py",
    "deploy/self-host/check-tls.py",
    "deploy/self-host/check-dav.py",
    "deploy/self-host/check-mail-ports.py",
    "deploy/self-host/check-client-settings.py",
    "deploy/self-host/check-release.py",
    "deploy/self-host/volume-backup.py",
    "deploy/self-host/storage_layout.py",
    "scripts/test-self-host.py",
    "scripts/test-discovery-subdomains.py",
    "scripts/test-pg-bayes-bootstrap.py",
    "scripts/self_host_browser.py",
    "web/tests/self-host-mailbox.mjs",
    "web/tests/self-host-draft.mjs",
    "web/tests/self-host-recovery.mjs",
    "web/tests/self-host-management.mjs",
    "web/tests/self-host-outbound-release.mjs",
    "web/tests/self-host-smtp-monitor.mjs",
    "scripts/self_host_peer.py",
    "scripts/self_host_tls.py",
    "scripts/self_host_dav.py",
    "scripts/self_host_service_consent.py",
    "scripts/self_host_rollback.py",
    "scripts/self_host_drafts.py",
    "scripts/self_host_app_password.py",
    "scripts/self_host_authenticator.py",
    "scripts/self_host_import.py",
    "scripts/self_host_recovery.py",
    "scripts/self_host_recovery_sample.py",
    "scripts/self-host-requirements.txt",
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version", help="Mailrs image version without the leading v")
    parser.add_argument("output", type=Path, help="destination directory")
    parser.add_argument("--commit", help="full source commit used to build the release images")
    parser.add_argument("--release-images", type=Path, help="bundle the published Mailrs image digest list")
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9][A-Za-z0-9.-]*)?", args.version):
        parser.error("expected a release version such as 2.264.0")
    if len(args.version + "-pg") > 128:
        parser.error("release version exceeds the image tag limit with the PostgreSQL -pg suffix")
    if args.commit is not None and not re.fullmatch(r"[0-9a-f]{40}", args.commit):
        parser.error("expected a full 40-character lowercase release commit")
    name = f"mailrs-self-host-{args.version}"
    args.output.mkdir(parents=True, exist_ok=True)
    archive = args.output / f"{name}.tar.gz"
    # Only distribute public release inputs. An operator may already have keys
    # and a private .env in their deployment directory.
    entries = {path: (ROOT / path).read_bytes() for path in FILES}
    # An extracted kit needs only the browser driver used by this release.
    lock = (ROOT / "web/bun.lock").read_text(encoding="utf-8")
    browser = re.findall(r'^\s*"playwright"\s*:\s*\[\s*"playwright@([0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?)"', lock, re.MULTILINE)
    if len(browser) != 1:
        parser.error("cannot identify the locked Playwright version in web/bun.lock")
    manifest = {"private": True, "dependencies": {"playwright": browser[0]}}
    entries["web/package.json"] = (json.dumps(manifest, indent=2) + "\n").encode()
    entries["deploy/self-host/VERSION"] = (args.version + "\n").encode()
    if args.commit is not None:
        entries["deploy/self-host/COMMIT"] = (args.commit + "\n").encode("ascii")
    guide = "deploy/self-host/README.md"
    release_note = ("This is a pre-release installation kit for testing. "
                    "For production, choose a stable server release with its matching archive and checksum.\n\n"
                    if "-" in args.version else "")
    entries["README.md"] = (f"# Mailrs {args.version} installation kit\n\n{release_note}"
                            f"For a new server, [prepare your host and domain]({guide}#prepare-the-host). "
                            "Run setup from `deploy/self-host`. The default mailbox storage is Kevy. "
                            f"To use [PostgreSQL 18]({guide}#optional-postgresql-18-mailbox-storage), "
                            "choose it when configuring the installation.\n\n"
                            f"For an existing server, follow [Upgrade and roll back]({guide}#upgrade-and-roll-back). "
                            f"To restore a saved installation, see [Backup and recovery]({guide}#backup-and-recovery).\n").encode()
    if args.release_images:
        validate = runpy.run_path(str(ROOT / "deploy/self-host/configure.py"))["release_images"]
        try:
            image_list = args.release_images.read_bytes()
            validate(image_list.decode("ascii"), args.version)
        except (OSError, ValueError) as error:
            parser.error(str(error))
        entries["deploy/self-host/release-images.txt"] = image_list
    with tempfile.TemporaryDirectory(dir=args.output) as scratch:
        staged = Path(scratch) / archive.name
        # Python versions use different gzip defaults. Pin the release encoding.
        with staged.open("xb") as target, gzip.GzipFile(filename="", fileobj=target, mode="wb", compresslevel=9, mtime=0) as compressed:
            with tarfile.open(fileobj=compressed, mode="w|") as tar:
                for path, content in entries.items():
                    entry = tarfile.TarInfo(f"{name}/{path}")
                    entry.mode = 0o644
                    entry.size = len(content)
                    tar.addfile(entry, io.BytesIO(content))
        checksum = hashlib.sha256(staged.read_bytes()).hexdigest()
        receipt = staged.with_suffix(".gz.sha256")
        receipt.write_text(f"{checksum}  {archive.name}\n")
        for item in (staged, receipt):
            dest = args.output / item.name
            if dest.exists() and dest.read_bytes() != item.read_bytes():
                parser.exit(1, f"Existing release file differs: {dest}\n")
        for item in (staged, receipt):
            dest = args.output / item.name
            try:
                os.link(item, dest)
            except FileExistsError:
                if dest.read_bytes() != item.read_bytes():
                    parser.exit(1, f"Existing release file differs: {dest}\n")
    print(archive)


if __name__ == "__main__":
    main()
