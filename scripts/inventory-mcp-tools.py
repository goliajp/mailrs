#!/usr/bin/env python3
"""List the mounted MCP methods, their credential gate and handler location."""
import re
from pathlib import Path

root = Path(__file__).resolve().parents[1]
directory = root / "crates/webapi/src/handlers/mcp"
service = (directory / "mod.rs").read_text()
scopes = (directory / "scopes.rs").read_text()
table = scopes.split("const TOOL_CATEGORIES:", 1)[1].split("];", 1)[0]
entries = re.findall(r'\("([^"]+)", (Read|Write|Admin)\)', table)
categories = dict(entries)
if len(entries) != len(categories):
    raise SystemExit("duplicate entry in TOOL_CATEGORIES")
routers = set(re.findall(r"Self::(tool_router_\w+)\(\)", service))
methods = {}
for source in sorted(directory.glob("tools*.rs")):
    code = source.read_text()
    router = re.search(r"#\[tool_router\(router = (\w+)", code)
    if not router or router[1] not in routers:
        raise SystemExit(f"unexpected or unmounted tool router in {source}")
    routers.remove(router[1])
    for declaration in code.split("#[tool(")[1:]:
        attr, _, body = declaration.partition(")]")
        handler = re.match(r"\s*async fn (\w+)\(", body)
        if not handler or re.search(r'\bname\s*=', attr):
            raise SystemExit(f"unrecognized tool declaration in {source}")
        name = handler[1]
        category = "Mock" if name.startswith("mock_") else categories.pop(name, None)
        if not category or name in methods:
            raise SystemExit(f"uncategorized or duplicate method: {name}")
        methods[name] = (category, str(source.relative_to(root)))
if categories or routers:
    raise SystemExit(f"unmatched entries: {sorted(categories)} {sorted(routers)}")
management = directory.parent / "management_login/mcp.rs"
registration = (root / "crates/webapi/src/router/rest.rs").read_text()
if not re.search(r'\.route\(\s*"/api/management/mcp",\s*post\(management::mcp::handle\)', registration):
    raise SystemExit("management MCP is not mounted")
print("method\tcredential_category\thandler_source\ttransport")
for name, fields in sorted(methods.items()):
    print(name, *fields, "/mcp", sep="\t")
for declaration in management.read_text().split("#[tool(")[1:]:
    attr, _, body = declaration.partition(")]")
    handler = re.match(r"\s*async fn (\w+)\(", body)
    if not handler or re.search(r"\bname\s*=", attr):
        raise SystemExit("unrecognized management tool declaration")
    print(handler[1], "RecentInstanceAdmin", management.relative_to(root), "/api/management/mcp", sep="\t")
