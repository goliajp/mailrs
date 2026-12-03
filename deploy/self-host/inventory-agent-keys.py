#!/usr/bin/env python3
"""Summarize one 2.x admin account agent-key listing from stdin for migration."""

import json
import sys


def summarize(listing):
    if not isinstance(listing, dict) or not isinstance(listing.get("items"), list):
        raise ValueError("expected one account listing with an items array")
    counts = {"empty_scopes": 0, "contains_admin": 0, "other_nonempty": 0}
    ids = set()
    for number, row in enumerate(listing["items"], 1):
        if not isinstance(row, dict) or type(row.get("id")) is not int or row["id"] <= 0 or row["id"] in ids:
            raise ValueError(f"invalid or duplicate key id at row {number}")
        ids.add(row["id"])
        scopes = row.get("scopes")
        if not isinstance(scopes, list) or not all(isinstance(s, str) and s for s in scopes):
            raise ValueError(f"invalid scope list at row {number}")
        if not scopes:
            counts["empty_scopes"] += 1
        elif "admin" in scopes:
            counts["contains_admin"] += 1
        else:
            counts["other_nonempty"] += 1
    return {"listed_keys": len(ids), **counts}


if __name__ == "__main__":
    try:
        report = summarize(json.load(sys.stdin))
    except (ValueError, UnicodeError) as error:
        sys.exit(f"Inventory failed: {error}")
    print(json.dumps(report, sort_keys=True))
