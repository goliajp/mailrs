#!/usr/bin/env python3
"""Compare an existing Compose installation with this release kit's Mailrs images."""

import argparse
import json
import re
from pathlib import Path
import subprocess
import sys

from configure import release_images
from storage_layout import check_container_mounts, data_volumes, installed_subpath


def docker(*args):
    return subprocess.check_output(["docker", *args], text=True).strip()


def running_problems(name, expected, config_hash, executable=None):
    containers = docker("compose", "ps", "--all", "--quiet", name).splitlines()
    if not containers:
        return [f"{name}: no container exists in this Compose project"]
    image = docker("image", "inspect", "--format", "{{.Id}}", expected)
    fields = ('{{.State.Status}} {{.Image}} {{if .State.Health}}{{.State.Health.Status}}{{else}}none{{end}} '
              '{{with index .Config.Labels "com.docker.compose.config-hash"}}{{.}}{{else}}missing{{end}} {{.Path}}')
    problems = []
    for container in containers:
        state, current, health, installed_hash, command = docker("inspect", "--format", fields, container).split(maxsplit=4)
        if state != "running":
            problems.append(f"{name}: container {container[:12]} has status {state}")
        elif current != image:
            problems.append(f"{name}: container {container[:12]} is running a different image")
        elif executable and Path(command).name != executable:
            problems.append(f"{name}: container {container[:12]} starts {command}, expected {executable}")
        elif installed_hash != config_hash:
            problems.append(f"{name}: running configuration differs from Compose; review settings and apply with docker compose up -d --wait")
        elif health != "healthy":
            problems.append(f"{name}: container {container[:12]} health check status is {health}")
    return problems


def verify_web_build(version, commit, postgres):
    if commit is not None and not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise ValueError("invalid release commit in the installation kit")
    health = json.loads(docker("compose", "exec", "-T", "web", "curl", "-fsS", "--max-time", "10",
                               "http://localhost:3100/api/health"))
    if not isinstance(health, dict) or health.get("version") != version:
        raise ValueError(f"web: the running service did not report release {version}")
    if commit is not None and health.get("commit") != commit:
        raise ValueError(f"web: the running service did not report release {version} at {commit}")
    expected_pg = True if postgres else None
    if (health.get("ok") is not True or health.get("kevy") is not True
            or "pg" not in health or health["pg"] is not expected_pg):
        raise ValueError("web: storage health does not match the selected mailbox backend")

    spool = health.get("spool")
    count = spool.get("unresolved") if isinstance(spool, dict) else None
    if type(count) is not int or count < 0:
        raise ValueError("core: cannot read the unresolved spool count; check the mailbox volume and core logs")
    if count:
        print(f"{count} queued message(s) await recovery. See ‘Recover an incomplete local delivery’ in README.md.",
              file=sys.stderr)


def check_installed_volumes(mounts_by_service):
    for service, (destination, expected, subpath) in mounts_by_service.items():
        ids = docker("compose", "ps", "--all", "--quiet", service).splitlines()
        if not ids:
            raise ValueError(f"{service}: no existing container to verify; check the Compose project name")
        for container in ids:
            mounts, options, tmpfs = json.loads(docker("inspect", "--format",
                                               "[{{json .Mounts}},{{json .HostConfig.Mounts}},{{json .HostConfig.Tmpfs}}]", container))
            check_container_mounts(service, destination, mounts, tmpfs)
            current = next((m for m in mounts if m["Destination"] == destination), {})
            if current.get("Type") != "volume" or current.get("Name") != expected:
                installed = current.get("Name") or current.get("Type") or "no mount"
                raise ValueError(f"{service}: {destination} uses {installed}, but Compose selects {expected}; "
                                 "restore the installed volume mapping before upgrading")
            actual_subpath = installed_subpath(options, destination)
            if actual_subpath != subpath:
                raise ValueError(f"{service}: {destination} uses volume {expected} subpath {actual_subpath}, "
                                 f"but Compose selects subpath {subpath}; restore the installed volume mapping")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--show-settings", action="store_true", help="print the target image settings for .env")
    mode.add_argument("--running", action="store_true", help="also verify each Mailrs container is running the expected image and healthy")
    parser.add_argument("--check-installed-backend", action="store_true",
                        help="compare the selected backend with the existing core container before an upgrade")
    parser.add_argument("--check-configured-volumes", action="store_true",
                        help="verify writable named volumes for the bundled storage layout before startup")
    parser.add_argument("--check-installed-volumes", action="store_true",
                        help="compare configured data volumes with mounts on the existing containers")
    parser.add_argument("--expect-backend", choices=("kevy", "postgres"),
                        help="require Compose to select this mailbox backend")
    args = parser.parse_args()

    kit = Path(__file__).resolve().parent
    version = (kit / "VERSION").read_text().strip()
    try:
        image_list = (kit / "release-images.txt").read_text(encoding="ascii")
    except FileNotFoundError:
        raise ValueError("This kit is missing release-images.txt. Use the published installation kit "
                         "for this version to verify the Mailrs image digests.") from None
    app, pg = release_images(image_list, version)
    config = json.loads(docker("compose", "config", "--format", "json"))
    services = config["services"]
    command = services["core"].get("entrypoint") or []
    backend = Path(command[0]).name if command else ""
    if backend not in ("mailrs-fastcore", "mailrs-pg-core"):
        raise ValueError("cannot identify the mailbox backend from the core entrypoint")
    selected = "postgres" if backend == "mailrs-pg-core" else "kevy"
    if args.expect_backend and selected != args.expect_backend:
        raise ValueError(f"expected {args.expect_backend} mailbox storage, but Compose selects {selected}; "
                         "check COMPOSE_FILE in the shell and installation .env")
    if args.check_installed_backend:
        containers = docker("compose", "ps", "--all", "--quiet", "core").splitlines()
        if len(containers) != 1:
            raise ValueError("expected one existing core container; check the Compose project name and installation directory")
        installed = Path(docker("inspect", "--format", "{{.Path}}", containers[0])).name
        if installed != backend:
            raise ValueError(f"installed core is {installed}, but Compose selects {backend}; check COMPOSE_FILE and restore the original backend selection")
    postgres = selected == "postgres"
    storage = ["kevy"]
    if postgres or "postgres" in services:
        storage.append("postgres")
    for name in storage:
        if not services.get(name, {}).get("image"):
            raise ValueError(f"{name}: missing storage service or image in the Compose installation; check COMPOSE_FILE")

    if args.check_configured_volumes or args.check_installed_volumes:
        mounts = data_volumes(config, postgres)
        if args.check_installed_volumes:
            check_installed_volumes(mounts)

    if args.show_settings:
        print(f"MAILRS_VERSION={app}")
        if postgres:
            print(f"MAILRS_PG_CORE_IMAGE={pg}")
        return

    app_ref = f"ghcr.io/goliajp/mailrs:{app}"
    problems = []
    hashes = dict(line.split() for line in docker("compose", "config", "--hash", "*").splitlines()) if args.running else {}
    roles = {"core": backend, "receiver": "mailrs-receiver", "sender": "mailrs-fastcore-sender",
             "web": "mailrs-webapi", "fetch": "mailrs-fetch"}
    for name, executable in roles.items():
        expected = pg if name == "core" and postgres else app_ref
        if services.get(name, {}).get("image") != expected:
            problems.append(f"{name}: Compose configuration must select {expected}")
        else:
            entrypoint = services[name].get("entrypoint")
            if not isinstance(entrypoint, list) or not entrypoint or Path(entrypoint[0]).name != executable:
                problems.append(f"{name}: Compose must start {executable}; check the service entrypoint")
            elif args.running:
                problems.extend(running_problems(name, expected, hashes[name], executable))
    if args.running:
        for name in storage:
            problems.extend(running_problems(name, services[name]["image"], hashes[name]))
    if problems:
        raise ValueError("\n".join(problems))
    commit_file = kit / "COMMIT"
    if args.running:
        commit = commit_file.read_text(encoding="ascii").strip() if commit_file.exists() else None
        verify_web_build(version, commit, postgres)
        revision = f" at {commit}" if commit is not None else ""
        print(f"Running web service reports {version}{revision} with healthy {selected} storage.")
    print(f"Mailrs {version}: all five Mailrs service images match the release configuration.")
    if args.running:
        print(f"Verified {5 + len(storage)} healthy Compose services against their configured images and service settings.")


if __name__ == "__main__":
    try:
        main()
    except (KeyError, OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
