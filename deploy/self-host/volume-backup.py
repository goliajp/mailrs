#!/usr/bin/env python3
"""Back up or restore the data volumes of a stopped Mailrs Compose installation."""

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
import re
from pathlib import Path
import subprocess
import sys
from urllib.parse import urlsplit


APPLICATION_SERVICES = ("receiver", "sender", "web", "fetch")


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def service_container(service):
    ids = output("docker", "compose", "ps", "--all", "--quiet", service).splitlines()
    if len(ids) != 1:
        raise ValueError(f"expected one {service} container in the selected Compose project")
    container, = json.loads(output("docker", "inspect", ids[0]))
    return container


def stores(restoring):
    core = service_container("core")
    config = core["Config"]
    env = dict(entry.split("=", 1) for entry in config["Env"] if "=" in entry)
    domains = env.get("MAILRS_LOCAL_DOMAINS", "")
    source = {"project": config["Labels"]["com.docker.compose.project"],
              "domains": [d.strip().lower() for d in domains.split(",") if d.strip()]}
    services = [("mailbox", "core", "/data", core),
                ("shared", "kevy", "/data", service_container("kevy"))]
    entrypoint = config.get("Entrypoint") or []
    pg_url = env.get("MAILRS_PG_URL", "")
    if pg_url or (entrypoint and Path(entrypoint[0]).name == "mailrs-pg-core"):
        if urlsplit(pg_url).hostname != "postgres":
            raise ValueError("the volume tool supports the bundled PostgreSQL service; back up an external database separately")
        services.append(("postgres", "postgres", "/var/lib/postgresql", service_container("postgres")))

    images = {}
    volumes = {}
    for name, service, destination, container in services:
        if restoring and container["State"]["Status"] != "created":
            raise ValueError("restore requires a newly created Compose project")
        mounts = [m for m in container["Mounts"] if m["Destination"] == destination and m["Type"] == "volume"]
        if len(mounts) != 1:
            raise ValueError(f"expected a named volume mounted at {destination} on {service}")
        volume = mounts[0]["Name"]
        if output("docker", "ps", "--quiet", "--filter", f"volume={volume}"):
            raise ValueError(f"stop all containers using {volume} before continuing")
        volumes[name] = volume
        images[service] = container["Image"]
    if len(set(volumes.values())) != len(volumes):
        raise ValueError("each store must use a separate volume")
    for service in APPLICATION_SERVICES:
        container = service_container(service)
        if restoring and container["State"]["Status"] != "created":
            raise ValueError("restore requires a newly created Compose project")
        images[service] = container["Image"]
    return volumes, images, source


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


def backup(directory, volumes, images, source):
    started = datetime.now(timezone.utc).isoformat(timespec="seconds")
    directory.mkdir(mode=0o700)
    checksums = {}
    for name, volume in volumes.items():
        archive = directory / f"{name}.tar"
        with archive.open("xb") as stream:
            run_in_volume(images["core"], volume, False, "tar", "-cpf", "-", "-C", "/volume", ".", stdout=stream)
        checksums[name] = digest(archive)
    # Write the manifest last so an interrupted backup cannot be restored.
    (directory / "manifest.json").write_text(json.dumps({
        "format": 3, "backend": "postgres" if "postgres" in volumes else "kevy",
        "images": images, "sha256": checksums,
        "source": source, "started_at": started,
    }, indent=2) + "\n")


def verify(directory, expected_domain=None):
    manifest = json.loads((directory / "manifest.json").read_text())
    if not isinstance(manifest, dict) or manifest.get("format") not in (1, 2, 3):
        raise ValueError("unsupported backup manifest format")
    image_names = {"core", "kevy"}
    archive_names = {"mailbox", "shared"}
    version = manifest["format"]
    if version == 3:
        if manifest.get("backend") not in ("kevy", "postgres"):
            raise ValueError("backup manifest does not identify the storage backend")
        image_names.update(APPLICATION_SERVICES)
    if version == 2 or (version == 3 and manifest["backend"] == "postgres"):
        image_names.add("postgres")
        archive_names.add("postgres")
    images = manifest.get("images")
    if not isinstance(images, dict) or set(images) != image_names:
        raise ValueError("backup manifest does not identify every required image")
    for image in images.values():
        if not isinstance(image, str) or not re.fullmatch(r"sha256:[0-9a-f]{64}", image):
            raise ValueError("invalid image ID in backup manifest")
    checksums = manifest.get("sha256")
    if not isinstance(checksums, dict) or set(checksums) != archive_names:
        raise ValueError("backup manifest does not identify every required archive")
    for name in sorted(archive_names):
        if digest(directory / f"{name}.tar") != checksums[name]:
            raise ValueError(f"checksum mismatch for {name}.tar")
    source = manifest.get("source")
    if source is not None:
        if (not isinstance(source, dict) or not isinstance(source.get("project"), str)
                or not isinstance(source.get("domains"), list)
                or not all(isinstance(d, str) for d in source["domains"])):
            raise ValueError("invalid backup source")
        print(f"Backup project {source['project']!r}, domains {source['domains']!r}, "
              f"started {manifest.get('started_at')!r}")
    if expected_domain and (not source or expected_domain.strip().lower() not in source["domains"]):
        raise ValueError(f"backup does not identify the expected domain {expected_domain!r}")
    return images


def restore(directory, volumes, images, expected_domain=None):
    recorded = verify(directory, expected_domain)
    if ("postgres" in recorded) != ("postgres" in images):
        raise ValueError("backup store layout differs from the selected containers")
    for service, image in recorded.items():
        if images.get(service) != image:
            raise ValueError(f"{service} image ID differs from the backup")
    if "sender" not in recorded:
        print("Legacy backup records only the storage service images. "
              "Check the application versions against your saved deployment configuration.", file=sys.stderr)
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
    parser.add_argument("--expect-domain", help="require the backup to identify this email domain")
    args = parser.parse_args()
    if args.expect_domain is not None and (args.operation == "backup" or not args.expect_domain.strip()):
        parser.error("--expect-domain requires verify or restore and a nonempty domain")
    os.umask(0o077)
    if args.operation == "verify":
        verify(args.directory, args.expect_domain)
    else:
        restoring = args.operation == "restore"
        volumes, images, source = stores(restoring)
        if restoring:
            restore(args.directory, volumes, images, args.expect_domain)
        else:
            backup(args.directory, volumes, images, source)
    print(f"{args.operation} complete: {args.directory}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
