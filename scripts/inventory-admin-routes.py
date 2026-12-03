#!/usr/bin/env python3
"""Print the Mailrs admin HTTP operation inventory as TSV, from the source tree."""
import csv
import json
from pathlib import Path
import re
import sys


def inventory(root):
    policy = (root / "handlers/route_permissions.rs").read_text()
    constants = dict(re.findall(r'const (\w+): Need = Permission\("([^"]+)"\);', policy))
    table = policy.split("pub const ADMIN_ROUTES:", 1)[1].split("];", 1)[0]
    rules = dict(re.findall(r'\(\s*"(/api/admin[^"]*)",\s*(\w+),?\s*\)', table))
    rows = []
    for file in [root / "router.rs", *sorted((root / "router").glob("*.rs"))]:
        source = re.sub(r"(?m)^\s*//[^\n]*", "", file.read_text())
        for call in re.finditer(r'\.route\(\s*"(/api/admin[^"]*)"\s*,', source):
            path = call[1]
            # Current admin registrations consist of chained verb(handler) calls.
            verbs = re.match(r'\s*((?:\.?(?:axum::routing::)?\w+\(\s*[\w:]+\s*\)\s*)+),?\s*\)', source[call.end():])
            if not verbs or path not in rules:
                raise ValueError(f"review admin registration: {file}:{path}")
            for verb, handler in re.findall(r'(\w+)\(\s*([\w:]+)\s*\)', verbs[1]):
                if verb not in {"get", "put", "post", "delete", "patch", "head", "options"}:
                    raise ValueError(f"review routing method at {path}: {verb}")
                rows.append((path, verb.upper(), handler, constants.get(rules[path], rules[path]),
                             file.relative_to(root).as_posix()))
    if not rows or set(rules) != {r[0] for r in rows} or len({r[:2] for r in rows}) != len(rows):
        raise ValueError("route registry and permission table disagree or contain duplicate operations")
    return sorted(rows)


if __name__ == "__main__":
    writer = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
    rows = inventory(Path(__file__).resolve().parents[1] / "crates/webapi/src")
    spec = json.loads((Path(__file__).resolve().parents[1] / "web/public/openapi.json").read_text())
    documented = {(path, verb.upper()) for path, item in spec["paths"].items()
                  if path.startswith("/api/admin/") for verb in item
                  if verb in {"get", "post", "put", "delete", "patch", "head", "options"}}
    differences = documented.symmetric_difference(r[:2] for r in rows)
    if differences:
        sys.exit(f"review OpenAPI/router operation differences: {sorted(differences)}")
    writer.writerow(["path", "method", "handler", "legacy_route_requirement", "registration",
                     "openapi_security"])
    for path, verb, *details in rows:
        op = spec["paths"][path][verb.lower()]
        security = op.get("security", spec.get("security", []))
        # Preserve OpenAPI alternatives (OR), combined schemes (AND), and scopes.
        writer.writerow([path, verb, *details, json.dumps(security, separators=(",", ":"))])
