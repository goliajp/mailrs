#!/usr/bin/env python3
"""Back up or restore the data volumes of a stopped Mailrs Compose installation."""

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
import re
from pathlib import Path
import ssl
import subprocess
import sys
import tarfile
import tempfile
import time
from urllib.parse import urlsplit

from storage_layout import check_container_mounts, data_volumes, installed_subpath
from configure import ascii_domain, rsa_public_key, signing_public_key


APPLICATION_SERVICES = ("receiver", "sender", "web", "fetch")


def output(*args, timeout=None):
    return subprocess.check_output(args, text=True, timeout=timeout).strip()


def service_container(service):
    try:
        ids = output("docker", "compose", "ps", "--all", "--quiet", service, timeout=30).splitlines()
        if len(ids) != 1:
            raise ValueError(f"expected one {service} container in the selected Compose project")
        container, = json.loads(output("docker", "inspect", ids[0], timeout=30))
    except subprocess.TimeoutExpired as error:
        raise ValueError(f"Docker did not return the {service} container state within 30 seconds. "
                         "Check the Docker daemon and confirm the project state before retrying.") from error
    return container


def domain_list(value):
    return [ascii_domain(name.strip()) for name in value.split(",") if name.strip()]


def uses_bundled_postgres(env, entrypoint):
    pg_url = env.get("MAILRS_PG_URL", "")
    if not (pg_url or (entrypoint and Path(entrypoint[0]).name == "mailrs-pg-core")):
        return False
    if urlsplit(pg_url).hostname != "postgres":
        raise ValueError("the volume tool supports the bundled PostgreSQL service; back up an external database separately")
    return True


def stores(restoring):
    core = service_container("core")
    config = core["Config"]
    env = dict(entry.split("=", 1) for entry in config["Env"] if "=" in entry)
    domains = env.get("MAILRS_LOCAL_DOMAINS", "")
    source = {"project": config["Labels"]["com.docker.compose.project"],
              "domains": domain_list(domains)}
    services = [("mailbox", "core", "/data", core),
                ("shared", "kevy", "/data", service_container("kevy"))]
    if uses_bundled_postgres(env, config.get("Entrypoint")):
        services.append(("postgres", "postgres", "/var/lib/postgresql", service_container("postgres")))

    images = {}
    volumes = {}
    subpaths = {}
    for name, service, destination, container in services:
        if restoring and container["State"]["Status"] != "created":
            raise ValueError("restore requires a newly created Compose project")
        check_container_mounts(service, destination, container["Mounts"], container.get("HostConfig", {}).get("Tmpfs"))
        mounts = [m for m in container["Mounts"] if m["Destination"] == destination and m["Type"] == "volume"]
        if len(mounts) != 1:
            raise ValueError(f"expected a named volume mounted at {destination} on {service}")
        if restoring and not mounts[0]["RW"]:
            raise ValueError(f"{service} needs a writable volume at {destination} for recovery")
        volume = mounts[0]["Name"]
        if output("docker", "ps", "--quiet", "--filter", f"volume={volume}"):
            raise ValueError(f"stop all containers using {volume} before continuing")
        subpaths[name] = installed_subpath(container.get("HostConfig", {}).get("Mounts"), destination)
        volumes[name] = volume
        images[service] = container["Image"]
    if len(set(volumes.values())) != len(volumes):
        raise ValueError("each store must use a separate volume")
    applications = {name: service_container(name) for name in APPLICATION_SERVICES}
    for service, container in applications.items():
        if restoring and container["State"]["Status"] != "created":
            raise ValueError("restore requires a newly created Compose project")
        if service != "fetch":
            check_container_mounts(service, "/data", container["Mounts"], container.get("HostConfig", {}).get("Tmpfs"))
            mailbox = [m for m in container["Mounts"]
                       if m["Destination"] == "/data" and m["Type"] == "volume"]
            if [m.get("Name") for m in mailbox] != [volumes["mailbox"]]:
                raise ValueError(f"{service} must mount the core mailbox volume at /data")
            if installed_subpath(container.get("HostConfig", {}).get("Mounts"), "/data") != subpaths["mailbox"]:
                raise ValueError(f"{service} must mount the same mailbox subpath as core at /data")
            if restoring and not mailbox[0]["RW"]:
                raise ValueError(f"{service} needs a writable volume at /data for recovery")
        images[service] = container["Image"]
    return volumes, images, source, applications["sender"], subpaths


def run_in_volume(image, volume, writable, command, *args, platform=None, **io):
    mount = f"type=volume,source={volume},target=/volume,volume-nocopy"
    if not writable:
        mount += ",readonly"
    attach_input = ["-i"] if "stdin" in io else []
    select_platform = ["--platform", platform] if platform else []
    io.setdefault("stdin", subprocess.DEVNULL)
    return subprocess.run(["docker", "run", "--rm", *select_platform, *attach_input, "--pull=never", "--network=none",
                    "--user=0:0", "--mount", mount, "--entrypoint", command,
                    image, *args], check=True, **io)


def digest(path):
    sha = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            sha.update(chunk)
    return sha.hexdigest()


def save_images(directory):
    """Archive the images the installed containers actually use, even if tags moved."""
    core = service_container("core")
    config = core["Config"]
    env = dict(entry.split("=", 1) for entry in config["Env"] if "=" in entry)
    containers = {"core": core}
    names = ["kevy", *APPLICATION_SERVICES]
    if uses_bundled_postgres(env, config.get("Entrypoint")):
        names.append("postgres")
    containers.update((name, service_container(name)) for name in names)
    directory.mkdir(mode=0o700)
    paths_by_image = {}
    checksums = []
    for source in sorted({container["Image"] for container in containers.values()}):
        archive = directory / image_filename(source)
        # With several unnamed IDs, classic Docker can emit an OCI index
        # referencing only one of them. Keep each export independently loadable.
        subprocess.run(["docker", "image", "save", "-o", archive, source], check=True)
        with tarfile.open(archive, "r:") as saved:
            paths_by_image[source] = list(image_paths(saved))
        checksums.append(f"{digest(archive)}  {archive.name}\n")
    identities = {name: archived_identity(name, container, paths_by_image[container["Image"]])
                  for name, container in containers.items()}
    mapping = directory / "image-identities.json"
    mapping.write_text(json.dumps(identities, indent=2) + "\n")
    checksums.append(f"{digest(mapping)}  {mapping.name}\n")
    (directory / "SHA256SUMS").write_text("".join(checksums))


def image_filename(source):
    if not isinstance(source, str) or not re.fullmatch(r"sha256:[0-9a-f]{64}", source):
        raise ValueError("invalid recovery image ID")
    return source[7:] + ".tar"


def archived_identity(name, container, paths):
    source = container["Image"]
    selected = (container.get("ImageManifestDescriptor") or {}).get("digest")
    # Classic Docker can re-encode the manifest on export. Its container
    # image ID already identifies a single platform configuration exactly.
    matches = [(path, platform) for path, platform in paths
               if source in path and (source == path[-1] or not selected or selected in path)]
    if len(matches) != 1:
        raise ValueError(f"cannot identify one archived platform image for {name}")
    path, platform = matches[0]
    return {"source": source, "ids": path, "platform": platform}


def image_paths(saved):
    # A classic store addresses an image by configuration digest. A containerd
    # store can address the same image by its platform manifest or OCI index.
    def walk(descriptor, parents):
        image = descriptor["digest"]
        if not re.fullmatch(r"sha256:[0-9a-f]{64}", image) or image in parents:
            raise ValueError("invalid OCI descriptor in the image archive")
        try:
            member = saved.getmember("blobs/sha256/" + image[7:])
        except KeyError:
            return  # Multi-platform indices can reference platforms not saved locally.
        data = saved.extractfile(member).read()
        if hashlib.sha256(data).hexdigest() != image[7:]:
            raise ValueError("image descriptor checksum mismatch")
        node = json.loads(data)
        path = [*parents, image]
        if "manifests" in node:
            for child in node["manifests"]:
                yield from walk(child, path)
        elif "rootfs" in node:
            yield path, f"{node['os']}/{node['architecture']}"
        elif "config" in node:
            yield from walk(node["config"], path)

    for descriptor in json.load(saved.extractfile("index.json"))["manifests"]:
        yield from walk(descriptor, [])


def check_identities(identities, images):
    if not isinstance(identities, dict) or set(identities) != set(images):
        raise ValueError("recovery image identities do not match the installed services")
    for name, source in images.items():
        entry = identities[name]
        if not isinstance(entry, dict) or entry.get("source") != source:
            raise ValueError(f"{name} image ID differs from the saved recovery image")
        ids = entry.get("ids")
        if (not isinstance(ids, list) or source not in ids or not isinstance(entry.get("platform"), str)
                or not all(isinstance(i, str) and re.fullmatch(r"sha256:[0-9a-f]{64}", i) for i in ids)):
            raise ValueError(f"invalid recovery image identity for {name}")


def verify_image_archive(directory):
    mapping = directory / "image-identities.json"
    checksums = (directory / "SHA256SUMS").read_text().splitlines()
    mapping_sum = f"{digest(mapping)}  {mapping.name}"
    if mapping_sum not in checksums:
        raise ValueError("recovery image identity file checksum mismatch")
    identities = json.loads(mapping.read_text())
    if not isinstance(identities, dict) or not identities or not all(isinstance(entry, dict) for entry in identities.values()):
        raise ValueError("invalid recovery image identities")
    check_identities(identities, {name: entry.get("source") for name, entry in identities.items()})
    archives = sorted({directory / image_filename(entry["source"]) for entry in identities.values()})
    recorded = set(checksums)
    for archive in archives:
        if f"{digest(archive)}  {archive.name}" not in recorded:
            raise ValueError(f"recovery image archive checksum mismatch for {archive.name}")
    if len(checksums) != len(archives) + 1:
        raise ValueError("unexpected entries in recovery image checksums")
    return identities, archives


def load_images(directory, override_dir=None):
    destination = override_dir if override_dir is not None else directory
    if not destination.is_dir():
        raise ValueError(f"Compose override directory does not exist: {destination}")
    identities, archives = verify_image_archive(directory)
    for archive in archives:
        subprocess.run(["docker", "image", "load", "-i", archive], check=True)
    services = {}
    for name, identity in identities.items():
        for image in identity["ids"]:
            result = subprocess.run(["docker", "image", "inspect", "--format", "{{.Id}} {{.Os}}/{{.Architecture}}", image],
                                    capture_output=True, text=True)
            if result.returncode == 0 and result.stdout.strip() == f"{image} {identity['platform']}":
                services[name] = {"image": image, "platform": identity["platform"]}
                break
        else:
            raise ValueError(f"no local image matches the saved {name} image")
    override = destination / "compose.images.json"
    stream = tempfile.NamedTemporaryFile(mode="w", dir=destination, delete=False)
    pending = Path(stream.name)
    try:
        with stream:
            json.dump({"services": services}, stream, indent=2)
            stream.write("\n")
        pending.replace(override)
    finally:
        pending.unlink(missing_ok=True)
    print(f"Recovery Compose override: {override.resolve()}")


def signing_key_digest(service, env, *, for_rotation=False):
    # Match the sender's precedence, including when two sources are configured.
    for name in ("MAILRS_DKIM_PRIVATE_KEY", "MAILRS_DKIM_PRIVATE_KEY_PEM_FILE"):
        if env.get(name) is not None:
            pem = Path(bound_file(service, env[name])).read_bytes()
            break
    else:
        if not env.get("MAILRS_DKIM_PRIVATE_KEY_PEM"):
            raise ValueError("no DKIM signing key configured for the sender")
        pem = env["MAILRS_DKIM_PRIVATE_KEY_PEM"].encode()
    public = signing_public_key(pem) if for_rotation else rsa_public_key(pem)
    return hashlib.sha256(public).hexdigest()


def sender_key_digest(sender, *, for_rotation=False):
    env = dict(entry.split("=", 1) for entry in sender["Config"]["Env"] if "=" in entry)
    # Use the selected sender's actual bind source, independent of the current
    # Compose file. Operators run this tool on the host holding the deployment.
    mounts = [{"source": m["Source"], "target": m["Destination"], "type": m["Type"]} for m in sender["Mounts"]]
    return signing_key_digest({"volumes": mounts}, env, for_rotation=for_rotation)


def check_signing_key(manifest, fingerprint, allow_rotation):
    original = manifest.get("dkim_public_sha256")
    if original is None:
        print("This backup has no DKIM fingerprint. Verify the destination key against public DNS.", file=sys.stderr)
    elif original != fingerprint:
        if not allow_rotation:
            raise ValueError("destination DKIM signing key differs from the backup; restore the original dkim/mail.key "
                             "or confirm an intentional key change with --allow-dkim-rotation")
        print("Using a replacement DKIM key. Verify its DNS record before resuming outbound mail.", file=sys.stderr)


def backup(directory, volumes, images, source, sender, image_directory=None, *, subpaths):
    identities = None
    if image_directory:
        identities, _ = verify_image_archive(image_directory)
        check_identities(identities, images)
    try:
        fingerprint = sender_key_digest(sender)
    except (KeyError, OSError, ValueError, subprocess.CalledProcessError):
        print("Could not read the sender's DKIM public key. Saving the data backup without a DKIM fingerprint.",
              file=sys.stderr)
        fingerprint = None
    started = datetime.now(timezone.utc).isoformat(timespec="seconds")
    directory.mkdir(mode=0o700)
    checksums = {}
    platform = identities["core"]["platform"] if identities else None
    for name, volume in volumes.items():
        archive = directory / f"{name}.tar"
        with archive.open("xb") as stream:
            run_in_volume(images["core"], volume, False, "tar", "-cpf", "-", "-C", "/volume", ".", platform=platform, stdout=stream)
        checksums[name] = digest(archive)
    # Write the manifest last so an interrupted backup cannot be restored.
    (directory / "manifest.json").write_text(json.dumps({
        "format": 5, "volume_subpaths": subpaths,
        "dkim_public_sha256": fingerprint,
        "backend": "postgres" if "postgres" in volumes else "kevy",
        "images": images, "sha256": checksums,
        "source": source, "started_at": started,
        **({"offline_images": identities} if identities else {}),
    }, indent=2) + "\n")


def verify(directory, expected_domain=None, image_directory=None, *, expected_project=None):
    manifest = json.loads((directory / "manifest.json").read_text())
    if not isinstance(manifest, dict) or manifest.get("format") not in (1, 2, 3, 4, 5):
        raise ValueError("unsupported backup manifest format")
    image_names = {"core", "kevy"}
    archive_names = {"mailbox", "shared"}
    version = manifest["format"]
    fingerprint = manifest.get("dkim_public_sha256")
    if version == 5 and "dkim_public_sha256" not in manifest:
        raise ValueError("backup manifest is missing the DKIM fingerprint field")
    if version == 4 or fingerprint is not None:
        if not isinstance(fingerprint, str) or not re.fullmatch(r"[0-9a-f]{64}", fingerprint):
            raise ValueError("backup manifest does not identify the DKIM public key")
    if version >= 3:
        if manifest.get("backend") not in ("kevy", "postgres"):
            raise ValueError("backup manifest does not identify the storage backend")
        image_names.update(APPLICATION_SERVICES)
    if version == 2 or (version >= 3 and manifest["backend"] == "postgres"):
        image_names.add("postgres")
        archive_names.add("postgres")
    if version == 5:
        paths = manifest.get("volume_subpaths")
        if (not isinstance(paths, dict) or set(paths) != archive_names or
                not all(isinstance(path, str) and path and not path.startswith("/") and
                        ".." not in path.split("/") for path in paths.values())):
            raise ValueError("backup manifest does not identify every store subpath")
    images = manifest.get("images")
    if not isinstance(images, dict) or set(images) != image_names:
        raise ValueError("backup manifest does not identify every required image")
    for image in images.values():
        if not isinstance(image, str) or not re.fullmatch(r"sha256:[0-9a-f]{64}", image):
            raise ValueError("invalid image ID in backup manifest")
    if "offline_images" in manifest:
        check_identities(manifest["offline_images"], images)
    checksums = manifest.get("sha256")
    if not isinstance(checksums, dict) or set(checksums) != archive_names:
        raise ValueError("backup manifest does not identify every required archive")
    source = manifest.get("source")
    if source is not None:
        if (not isinstance(source, dict) or not isinstance(source.get("project"), str)
                or not isinstance(source.get("domains"), list)
                or not all(isinstance(d, str) for d in source["domains"])):
            raise ValueError("invalid backup source")
        print(f"Backup project {source['project']!r}, domains {source['domains']!r}, "
              f"started {manifest.get('started_at')!r}")
    if expected_project is not None:
        if source is None:
            raise ValueError("backup does not record the source Compose project")
        if source["project"] != expected_project:
            raise ValueError(f"backup source project {source['project']!r} differs from expected project {expected_project!r}")
    if expected_domain:
        recorded = {ascii_domain(d.strip()) for d in source["domains"]} if source else set()
        if ascii_domain(expected_domain.strip()) not in recorded:
            raise ValueError(f"backup does not identify the expected domain {expected_domain!r}")
    for name in sorted(archive_names):
        if digest(directory / f"{name}.tar") != checksums[name]:
            raise ValueError(f"checksum mismatch for {name}.tar")
    if image_directory is not None:
        identities, _ = verify_image_archive(image_directory)
        if version < 3:
            if ("postgres" in identities) != ("postgres" in images):
                raise ValueError("recovery images use a different storage backend")
            identities = {name: entry for name, entry in identities.items() if name in images}
        check_identities(identities, images)
        for service, saved in manifest.get("offline_images", {}).items():
            supplied = identities[service]
            if saved["platform"] != supplied["platform"] or saved["ids"][-1] != supplied["ids"][-1]:
                raise ValueError(f"{service} archived platform image differs from the backup")
        if version < 3:
            print("Legacy backup records only storage image IDs. Check application versions separately.")
        print("Recovery image checksums and recorded service identities verified.")
    return manifest


def check_target(manifest, images, domains):
    recorded = manifest["images"]
    if manifest.get("source") is not None:
        original = {ascii_domain(d.strip()) for d in manifest["source"]["domains"]}
        if original != {ascii_domain(d.strip()) for d in domains}:
            raise ValueError(f"destination mail domains {sorted(domains)} differ from the backup {sorted(original)}")
    if ("postgres" in recorded) != ("postgres" in images):
        raise ValueError("backup store layout differs from the selected containers")
    for service, image in recorded.items():
        identity = manifest.get("offline_images", {}).get(service, {})
        same_platform_image = (identity.get("source") == image and image in identity.get("ids", [])
                               and images.get(service) in identity["ids"])
        if images.get(service) != image and not same_platform_image:
            raise ValueError(f"{service} image ID differs from the backup")
    if "sender" not in recorded:
        print("Legacy backup records only the storage service images. "
              "Check the application versions against your saved deployment configuration.", file=sys.stderr)


def bound_file(service, container_path):
    # A link inside a directory bind is followed by the container. Its
    # parent and absolute targets may be on different host filesystems.
    path = Path(container_path)
    mounts = {Path(m["target"]): m for m in service.get("volumes", [])}
    current = Path("/")
    pending = list(path.parts[1:]) if path.is_absolute() else []
    links = 0
    while pending:
        part = pending.pop(0)
        if part == "..":
            current = current.parent
            continue
        current /= part
        target = next((p for p in (current, *current.parents) if p in mounts), None)
        if target is None or mounts[target]["type"] != "bind":
            continue
        local = Path(mounts[target]["source"]) / current.relative_to(target)
        if current != target and local.is_symlink():
            links += 1
            if links > 40:
                raise ValueError(f"too many symbolic links in installation file mounted at {container_path}")
            dest = local.readlink()
            current = Path("/") if dest.is_absolute() else current.parent
            pending = list(dest.parts[1:] if dest.is_absolute() else dest.parts) + pending
        elif not pending and local.is_file():
            return local
        elif pending and not local.is_dir():
            break
    raise ValueError(f"missing installation file mounted at {container_path}; check the bind mounts and link targets")


def check_mail_certificate(service_name, cert, hostname, key):
    dates = output("openssl", "x509", "-in", cert, "-noout", "-dates")
    validity = dict(line.split("=", 1) for line in dates.splitlines())
    now = time.time()
    if now < ssl.cert_time_to_seconds(validity["notBefore"]):
        raise ValueError(f"{service_name} TLS certificate is not yet valid; check the recovery host clock and certificate")
    if now >= ssl.cert_time_to_seconds(validity["notAfter"]):
        raise ValueError(f"{service_name} TLS certificate has expired; install a current certificate and matching key")
    # Pin the local certificate for this offline identity check. Public trust
    # and the served chain are checked through the live mail ports after startup.
    alternatives = output("openssl", "x509", "-in", cert, "-noout", "-ext", "subjectAltName")
    if not re.search(r"(?:^|[,\s])DNS:", alternatives):
        raise ValueError(f"{service_name} TLS certificate cannot be verified for {hostname}: missing DNS subjectAltName")
    verification = subprocess.run(["openssl", "verify", "-partial_chain", "-trusted", cert,
                                   "-purpose", "sslserver", "-verify_hostname", hostname, cert],
                                  capture_output=True, text=True)
    if verification.returncode:
        raise ValueError(f"{service_name} TLS certificate cannot be verified for {hostname}: "
                         f"{verification.stderr.strip()}")

    def encrypted_key():
        raise ValueError(f"{service_name} needs an unencrypted TLS private key")

    try:
        ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER).load_cert_chain(cert, key, password=encrypted_key)
    except ssl.SSLError as error:
        if error.reason == "KEY_VALUES_MISMATCH":
            raise ValueError(f"{service_name} TLS private key does not match the certificate") from None
        raise ValueError(f"{service_name} could not load the TLS certificate chain and private key: {error}") from None


def check_recovery_platforms(services, manifest):
    for name, identity in manifest.get("offline_images", {}).items():
        configured = services[name].get("platform") or os.environ.get("DOCKER_DEFAULT_PLATFORM")
        # Older archives record the OS and CPU, without a CPU variant.
        if configured and configured.split("/")[:2] != identity["platform"].split("/")[:2]:
            raise ValueError(f"{name} selects {configured} but the backup contains {identity['platform']}; "
                             "select the override written by load-images")


def check_core_runtime(image, platform):
    selected = ["--platform", platform] if platform else []
    probe = subprocess.run(["docker", "run", "--rm", "--pull=never", "--network=none", "--read-only",
                            *selected, "--entrypoint", "find", image, "/", "-prune"],
                           stdin=subprocess.DEVNULL, capture_output=True, text=True)
    if probe.returncode:
        raise ValueError(f"recovery host could not execute the core image {image} "
                         f"({platform or 'Docker default platform'}); check Docker and CPU support: "
                         f"{probe.stderr.strip()}")


def check_restore_subpaths(manifest, subpaths):
    if manifest["format"] < 5:
        return
    for store, original in manifest["volume_subpaths"].items():
        if subpaths.get(store) != original:
            raise ValueError(f"{store} backup uses volume subpath {original!r}, but destination uses "
                             f"{subpaths.get(store)!r}; match the source mount before restoring")


def preflight(directory, expected_domain, allow_rotation=False, *, expected_project=None):
    manifest = verify(directory, expected_domain, expected_project=expected_project)
    config = json.loads(output("docker", "compose", "config", "--format", "json"))
    services = config["services"]
    core = services["core"]
    env = core["environment"]
    names = ["core", "kevy", *APPLICATION_SERVICES]
    postgres = uses_bundled_postgres(env, core.get("entrypoint"))
    mounts = data_volumes(config, postgres)
    subpaths = {"mailbox": mounts["core"].subpath, "shared": mounts["kevy"].subpath}
    check_recovery_platforms(services, manifest)
    if postgres:
        names.append("postgres")
        subpaths["postgres"] = mounts["postgres"].subpath
    check_restore_subpaths(manifest, subpaths)
    images = {name: output("docker", "image", "inspect", "--format", "{{.Id}}", services[name]["image"])
              for name in names}
    check_target(manifest, images, domain_list(env.get("MAILRS_LOCAL_DOMAINS", "")))
    bound_file(services["kevy"], "/etc/kevy/kevy.toml")
    for name in ("core", "receiver"):
        service = services[name]
        cert = bound_file(service, service["environment"]["MAILRS_TLS_CERT"])
        key = bound_file(service, service["environment"]["MAILRS_TLS_KEY"])
        check_mail_certificate(name, cert, service["environment"]["MAILRS_HOSTNAME"], key)
    sender = services["sender"]
    check_signing_key(manifest, signing_key_digest(sender, sender["environment"], for_rotation=allow_rotation), allow_rotation)
    check_core_runtime(images["core"], core.get("platform") or os.environ.get("DOCKER_DEFAULT_PLATFORM"))


def restore(directory, volumes, images, domains, sender, expected_domain=None, allow_rotation=False, *, subpaths, expected_project=None):
    manifest = verify(directory, expected_domain, expected_project=expected_project)
    check_target(manifest, images, domains)
    check_restore_subpaths(manifest, subpaths)
    if manifest.get("dkim_public_sha256") is not None or allow_rotation:
        check_signing_key(manifest, sender_key_digest(sender, for_rotation=allow_rotation), allow_rotation)
    platform = manifest.get("offline_images", {}).get("core", {}).get("platform")
    for name, volume in volumes.items():
        # Docker can populate new volumes with empty directories from the image.
        result = run_in_volume(images["core"], volume, False, "find", "/volume", "!", "-type", "d",
                               "-print", "-quit", platform=platform, stdout=subprocess.PIPE)
        if result.stdout:
            raise ValueError(f"restore requires a fresh {name} volume")
    completed = []
    for name, volume in volumes.items():
        print(f"Restoring {name}.tar to {volume}", flush=True)
        try:
            with (directory / f"{name}.tar").open("rb") as stream:
                run_in_volume(images["core"], volume, True, "tar", "-xpf", "-", "-C", "/volume",
                              platform=platform, stdin=stream)
        except (OSError, subprocess.CalledProcessError, KeyboardInterrupt) as error:
            if isinstance(error, subprocess.CalledProcessError):
                cause = f"the Docker extraction command exited with status {error.returncode}"
            elif isinstance(error, KeyboardInterrupt):
                cause = "interrupted"
            else:
                cause = str(error)
            raise ValueError(
                f"Restore stopped at {name}.tar: {cause}. Completed stores: {', '.join(completed) or 'none'}. "
                f"The destination volume {volume} may be incomplete. Keep this project stopped, "
                "fix the error and restore all stores into fresh volumes."
            ) from error
        completed.append(name)


def invalidate_restored_management(image):
    labels = json.loads(output("docker", "image", "inspect", "--format", "{{json .Config.Labels}}", image)) or {}
    if "io.mailrs.management.after-restore" not in labels:
        return
    if labels["io.mailrs.management.after-restore"] != "1":
        raise ValueError("Unsupported management restore protocol; use the volume tool supplied with this image")
    try:
        subprocess.run(["docker", "compose", "start", "kevy"], check=True)
        deadline = time.monotonic() + 90
        while True:
            container = service_container("kevy")
            state = container["State"]
            if state.get("Health", {}).get("Status") == "healthy":
                break
            if state["Status"] in ("exited", "dead") or time.monotonic() >= deadline:
                raise ValueError("Restored shared storage did not become healthy; keep the installation stopped")
            time.sleep(1)
        subprocess.run(["docker", "run", "--rm", "--pull", "never", "--network", "container:" + container["Id"],
                        "--env", "MAILRS_KEVY_URL=kevy://127.0.0.1:6379", "--entrypoint",
                        "mailrs-bootstrap-admin", image, "after-restore"], check=True)
    finally:
        subprocess.run(["docker", "compose", "stop", "kevy"], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=("backup", "verify", "preflight", "restore", "save-images", "load-images"))
    parser.add_argument("directory", type=Path)
    parser.add_argument("--expect-domain", help="require the backup to identify this email domain")
    parser.add_argument("--expect-project", help="require the source Compose project recorded in the backup")
    parser.add_argument("--override-dir", type=Path, help="write compose.images.json here when loading recovery images")
    parser.add_argument("--images", type=Path, help="match a save-images directory to the data backup during backup or verify")
    parser.add_argument("--allow-dkim-rotation", action="store_true",
                        help="use a replacement signing key during preflight or restore")
    args = parser.parse_args()
    if args.allow_dkim_rotation and args.operation not in ("preflight", "restore"):
        parser.error("--allow-dkim-rotation is for preflight or restore")
    if args.override_dir is not None and args.operation != "load-images":
        parser.error("--override-dir is for load-images")
    if args.images and args.operation not in ("backup", "verify"):
        parser.error("--images is for backup or verify")
    if args.expect_domain is not None and (args.operation in ("backup", "save-images", "load-images") or not args.expect_domain.strip()):
        parser.error("--expect-domain requires verify, preflight or restore and a nonempty domain")
    if args.expect_project is not None and (args.operation not in ("verify", "preflight", "restore") or not args.expect_project.strip()):
        parser.error("--expect-project requires verify, preflight or restore and a nonempty source project")
    os.umask(0o077)
    if args.operation == "save-images":
        save_images(args.directory)
    elif args.operation == "load-images":
        load_images(args.directory, args.override_dir)
    elif args.operation == "verify":
        verify(args.directory, args.expect_domain, args.images, expected_project=args.expect_project)
    elif args.operation == "preflight":
        preflight(args.directory, args.expect_domain, args.allow_dkim_rotation, expected_project=args.expect_project)
    else:
        restoring = args.operation == "restore"
        volumes, images, source, sender, subpaths = stores(restoring)
        if restoring:
            restore(args.directory, volumes, images, source["domains"], sender, args.expect_domain,
                    args.allow_dkim_rotation, subpaths=subpaths, expected_project=args.expect_project)
            try:
                invalidate_restored_management(images["core"])
            except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
                raise ValueError("Volumes were extracted but management session invalidation failed. "
                                 "Keep application services stopped. Resolve the Docker or storage error "
                                 f"and repeat recovery in a fresh project. Cause: {error}") from error
        else:
            backup(args.directory, volumes, images, source, sender, args.images, subpaths=subpaths)
    print(f"{args.operation} complete: {args.directory}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
