"""Resolve the persistent data mounts of a bundled Compose installation."""

from posixpath import normpath
from typing import NamedTuple


class VolumeMount(NamedTuple):
    destination: str
    name: str
    subpath: str


def installed_subpath(options, destination):
    # Docker exposes subpaths on HostConfig.Mounts, separate from the volume name.
    mount = next((m for m in (options or []) if m["Target"] == destination), {})
    return normpath((mount.get("VolumeOptions") or {}).get("Subpath") or ".")


def data_volumes(config, postgres):
    services = config["services"]
    declarations = config.get("volumes", {})

    def volume_at(service, target):
        for mount in services[service].get("volumes", []):
            if mount["target"] == target and mount["type"] == "volume":
                if mount.get("read_only"):
                    raise ValueError(f"{service} needs a writable volume at {target}")
                source = mount.get("source")
                if source and source in declarations:
                    name = declarations[source].get("name") or source
                    subpath = (mount.get("volume") or {}).get("subpath") or ""
                    return VolumeMount(target, name, normpath(subpath or "."))
        raise ValueError(f"expected a named volume mounted at {target} on {service}")

    destinations = {name: "/data" for name in ("core", "receiver", "sender", "web", "kevy")}
    if postgres:
        destinations["postgres"] = "/var/lib/postgresql"
    mounts = {name: volume_at(name, path) for name, path in destinations.items()}
    mailbox = mounts["core"]
    for name in ("receiver", "sender", "web"):
        if mounts[name] != mailbox:
            raise ValueError(f"{name} must mount the core mailbox volume at /data")
    stores = [mounts[name].name for name in ("core", "kevy", "postgres") if name in mounts]
    if len(set(stores)) != len(stores):
        raise ValueError("each store must use a separate volume")
    return mounts
