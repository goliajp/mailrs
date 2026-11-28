"""Resolve the persistent data mounts of a bundled Compose installation."""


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
                    return declarations[source].get("name") or source
        raise ValueError(f"expected a named volume mounted at {target} on {service}")

    destinations = {name: "/data" for name in ("core", "receiver", "sender", "web", "kevy")}
    if postgres:
        destinations["postgres"] = "/var/lib/postgresql"
    mounts = {name: (path, volume_at(name, path)) for name, path in destinations.items()}
    mailbox = mounts["core"][1]
    for name in ("receiver", "sender", "web"):
        if mounts[name][1] != mailbox:
            raise ValueError(f"{name} must mount the core mailbox volume at /data")
    stores = [mounts[name][1] for name in ("core", "kevy", "postgres") if name in mounts]
    if len(set(stores)) != len(stores):
        raise ValueError("each store must use a separate volume")
    return mounts
