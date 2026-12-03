#!/usr/bin/env python3
"""Run on the source host. Export completed UTC days as pseudonymized LoginEvent JSONL."""
import argparse
from datetime import datetime, timedelta, timezone
from ipaddress import IPv4Address, IPv6Address, ip_address
import json
import subprocess
import sys

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--container", default="mailrs-kevy")
parser.add_argument("--days", type=int, default=37)
args = parser.parse_args()
if not 1 <= args.days <= 90:
    parser.error("--days must be between 1 and 90")


def read(*command):
    return subprocess.check_output(
        ["docker", "exec", args.container, "kevy-cli", "--raw", *map(str, command)],
        text=True,
    ).rstrip("\n")


accounts = {}
networks = {4: {}, 6: {}}
hosts = {}


def source_alias(value):
    ip = ip_address(value)
    if isinstance(ip, IPv6Address) and ip.ipv4_mapped:
        ip = ip.ipv4_mapped
    bits = 8 if ip.version == 4 else 64
    net = int(ip) >> bits
    mapping = networks[ip.version]
    number = mapping.setdefault(net, len(mapping))
    if ip.version == 6:
        return str(IPv6Address((0xfd00 << 112) | (number << 64)))
    local = hosts.setdefault(net, {})
    return str(IPv4Address((number << 8) | local.setdefault(int(ip), len(local))))


today = datetime.now(timezone.utc).date()
for offset in range(args.days, 0, -1):
    day = today - timedelta(days=offset)
    key = "auth:events:" + day.strftime("%Y%m%d")
    total = int(read("LLEN", key))
    rows = []
    for start in range(0, total, 500):
        for line in read("LRANGE", key, start, min(start + 499, total - 1)).splitlines():
            event = json.loads(line)
            name = event["account"].strip().lower()
            addr = ""
            if name.count("@") == 1 and "." in name.rsplit("@", 1)[1]:
                addr = f"u{accounts.setdefault(name, len(accounts))}@example.invalid"
            rows.append(dict(product=event["product"], occurred_at=event["occurred_at"],
                             channel=event["channel"], credential=event["credential"],
                             result=event["result"], source_ip=source_alias(event["source_ip"]),
                             account=addr))
    if len(rows) != total or int(read("LLEN", key)) != total:
        raise SystemExit(f"event list changed while reading {day}")
    # Storage prepends newest first. Preserve insertion order for timestamp ties.
    rows.reverse()
    for row in sorted(rows, key=lambda row: row["occurred_at"]):
        print(json.dumps(row, separators=(",", ":")))
    dropped = read("GET", key + ":dropped") or "0"
    print(f"{day} rows={total} dropped={int(dropped)}", file=sys.stderr)
