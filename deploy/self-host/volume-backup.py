#!/usr/bin/env python3
"""Back up or restore the two data volumes of a stopped Mailrs Compose installation."""

import argparse
import hashlib
import json
import os
import re
from pathlib import Path
import subprocess
import sys


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def stores(restoring):
    volumes = {}
    images = {}
    for name, service in (("mailbox", "core"), ("shared", "kevy")):
        ids = output("docker", "compose", "ps", "--all", "--quiet", service).splitlines()
        if len(ids) != 1:
            raise ValueError(f"expected one {service} container in the selected Compose project")
        container, = json.loads(output("docker", "inspect", ids[0]))
        if restoring and container["State"]["Status"] != "created":
            raise ValueError("restore requires a newly created Compose project")
        mount, = [m for m in container["Mounts"] if m["Destination"] == "/data" and m["Type"] == "volume"]
        volume = mount["Name"]
        if output("docker", "ps", "--quiet", "--filter", f"volume={volume}"):
            raise ValueError(f"stop all containers using {volume} before continuing")
        volumes[name] = volume
        images[service] = container["Image"]
    if len(set(volumes.values())) != len(volumes):
        raise ValueError("mailbox and shared must use separate volumes")
    return volumes, images


def run_in_volume(image, volume, writable, command, *args, **io):
    mount = f"type=volume,source={volume},target=/volume,volume-nocopy"
    if not writable:
        mount += ",readonly"
    return subprocess.run(["docker", "run", "--rm", "-i", "--pull=never", "--network=none",
                    "--user=0:0", "--mount", mount, "--entrypoint", command,
                    image, *args], check=True, **io)


def digest(path):
    sha = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            sha.update(chunk)
    return sha.hexdigest()


def backup(directory, volumes, images):
    directory.mkdir(mode=0o700)
    checksums = {}
    for name, volume in volumes.items():
        archive = directory / f"{name}.tar"
        with archive.open("xb") as stream:
            run_in_volume(images["core"], volume, False, "tar", "-cpf", "-", "-C", "/volume", ".", stdout=stream)
        checksums[name] = digest(archive)
    # Write the manifest last so an interrupted backup cannot be restored.
    (directory / "manifest.json").write_text(json.dumps({
        "format": 1, "images": images, "sha256": checksums,
    }, indent=2) + "\n")


def verify(directory):
    manifest = json.loads((directory / "manifest.json").read_text())
    if not isinstance(manifest, dict) or manifest.get("format") != 1:
        raise ValueError("unsupported backup manifest format")
    images = manifest.get("images")
    if not isinstance(images, dict) or set(images) != {"core", "kevy"}:
        raise ValueError("expected core and kevy image IDs in the manifest")
    for image in images.values():
        if not isinstance(image, str) or not re.fullmatch(r"sha256:[0-9a-f]{64}", image):
            raise ValueError("invalid image ID in backup manifest")
    checksums = manifest.get("sha256")
    if not isinstance(checksums, dict) or set(checksums) != {"mailbox", "shared"}:
        raise ValueError("expected mailbox and shared checksums in the manifest")
    for name in ("mailbox", "shared"):
        if digest(directory / f"{name}.tar") != checksums[name]:
            raise ValueError(f"checksum mismatch for {name}.tar")
    return images


def restore(directory, volumes, images):
    if verify(directory) != images:
        raise ValueError("backup core/kevy image IDs differ from the selected containers")
    for name, volume in volumes.items():
        # Docker can populate new volumes with empty directories from the image.
        result = run_in_volume(images["core"], volume, False, "find", "/volume", "!", "-type", "d",
                               "-print", "-quit", stdout=subprocess.PIPE)
        if result.stdout:
            raise ValueError(f"restore requires a fresh {name} volume")
    for name, volume in volumes.items():
        with (directory / f"{name}.tar").open("rb") as stream:
            run_in_volume(images["core"], volume, True, "tar", "-xpf", "-", "-C", "/volume", stdin=stream)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=("backup", "verify", "restore"))
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    os.umask(0o077)
    if args.operation == "verify":
        verify(args.directory)
    else:
        restoring = args.operation == "restore"
        volumes, images = stores(restoring)
        (restore if restoring else backup)(args.directory, volumes, images)
    print(f"{args.operation} complete: {args.directory}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
