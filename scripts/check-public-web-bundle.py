#!/usr/bin/env python3
"""Compare the published entry page and every Vite asset with the release build."""

import hashlib
from http.client import HTTPConnection, HTTPException, HTTPSConnection
from pathlib import Path
import sys
from urllib.parse import quote, urlsplit


def verify(dist, origin):
    url = urlsplit(origin)
    if (url.scheme not in ("http", "https") or not url.hostname or url.username is not None
            or url.path not in ("", "/") or url.query or url.fragment):
        raise ValueError("expected an HTTP or HTTPS origin")
    connection_type = HTTPSConnection if url.scheme == "https" else HTTPConnection
    connection = connection_type(url.hostname, url.port, timeout=10)
    types = {".js": {"text/javascript", "application/javascript"}, ".css": {"text/css"},
             ".html": {"text/html"}}
    assets = sorted(p for p in (dist / "assets").rglob("*") if p.is_file())
    files = [dist / "index.html", dist / "sw.js", dist / "push-sw.js", *assets]
    try:
        for source in files:
            path = "/" if source == files[0] else "/" + quote(source.relative_to(dist).as_posix())
            connection.request("GET", path, headers={"Accept-Encoding": "identity"})
            response = connection.getresponse()
            if response.status != 200:
                raise ValueError(f"{path}: HTTP {response.status}")
            expected_types = types.get(source.suffix)
            content_type = response.getheader("Content-Type", "").partition(";")[0].strip().lower()
            if expected_types and content_type not in expected_types:
                raise ValueError(f"{path}: unexpected Content-Type {content_type!r}")
            digest = hashlib.sha256()
            for chunk in iter(lambda: response.read(65536), b""):
                digest.update(chunk)
            if digest.digest() != hashlib.sha256(source.read_bytes()).digest():
                raise ValueError(f"{path}: served file differs from the release build")
    finally:
        connection.close()
    print(f"Verified the public entry page, both service workers and all {len(assets)} built assets at {origin}")


if __name__ == "__main__":
    try:
        verify(Path(sys.argv[1]), sys.argv[2])
    except (OSError, HTTPException, ValueError) as error:
        sys.exit(str(error))
