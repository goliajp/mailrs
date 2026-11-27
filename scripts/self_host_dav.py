"""Exercise calendar and address-book discovery against a disposable installation."""

from base64 import b64encode
from http.client import HTTPConnection
from xml.etree import ElementTree


def check_dav(stack, address, password, *, saved=None, edit=False):
    credentials = b64encode(f"{address}:{password}".encode()).decode()
    port = stack.port("web", 3100)

    def request(method, path, expected, body=b"", **headers):
        if not path or not (path.startswith("/dav/") or path in ("/.well-known/caldav", "/.well-known/carddav")):
            raise RuntimeError(f"unexpected DAV path {path!r}")
        # The test installation exposes the container only on loopback.
        conn = HTTPConnection("127.0.0.1", port, timeout=10)
        try:
            conn.request(method, path, body, headers={"Authorization": "Basic " + credentials, **headers})
            reply = conn.getresponse()
            data = reply.read()
            if reply.status != expected:
                raise RuntimeError(f"{method} {path} returned {reply.status}, expected {expected}")
            return reply.headers, data
        finally:
            conn.close()

    prop = (b'<D:propfind xmlns:D="DAV:"><D:prop><D:current-user-principal/>'
            b'</D:prop></D:propfind>')
    result = {}
    for service, namespace, home_prop, resource, media_type, payload, content in (
        ("caldav", "urn:ietf:params:xml:ns:caldav", "calendar-home-set", "fixture.ics", "text/calendar",
         b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Mailrs//EN\r\nBEGIN:VEVENT\r\nUID:fixture\r\n"
         b"DTSTAMP:20260101T120000Z\r\nDTSTART:20260102T120000Z\r\nSUMMARY:Client setup\r\n"
         b"END:VEVENT\r\nEND:VCALENDAR\r\n", b"SUMMARY:Client setup"),
        ("carddav", "urn:ietf:params:xml:ns:carddav", "addressbook-home-set", "fixture.vcf", "text/vcard",
         b"BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Setup contact\r\nN:Contact;Setup;;;\r\n"
         b"EMAIL:contact@example.test\r\nEND:VCARD\r\n", b"contact@example.test"),
    ):
        headers = {"Content-Type": "application/xml", "Depth": "0"}
        redirect, _ = request("PROPFIND", f"/.well-known/{service}", 308, prop, **headers)
        _, root = request("PROPFIND", redirect["Location"], 207, prop, **headers)
        principal = ElementTree.fromstring(root).findtext(".//{DAV:}current-user-principal/{DAV:}href")
        homes = f'<D:propfind xmlns:D="DAV:" xmlns:H="{namespace}"><D:prop><H:{home_prop}/></D:prop></D:propfind>'
        _, listing = request("PROPFIND", principal, 207, homes.encode(), **headers)
        home = ElementTree.fromstring(listing).findtext(f".//{{{namespace}}}{home_prop}/{{DAV:}}href")
        _, children = request("PROPFIND", home, 207, **{"Depth": "1"})
        member = "calendar" if service == "caldav" else "addressbook"
        collection = next((row.findtext("{DAV:}href") for row in ElementTree.fromstring(children)
                           if row.find(f".//{{DAV:}}resourcetype/{{{namespace}}}{member}") is not None), None)
        if not collection or not collection.endswith("/"):
            raise RuntimeError(f"{home} did not list a {member} collection")
        path = collection + resource
        if saved is None:
            request("PUT", path, 201, payload, **{"Content-Type": media_type, "If-None-Match": "*"})
        metadata, data = request("GET", path, 200)
        if content not in data or (saved is not None and saved[service] != (path, data)):
            raise RuntimeError(f"{service} resource changed or is incomplete")
        if edit:
            changed = b"SUMMARY:Updated appointment" if service == "caldav" else b"updated@example.test"
            revised = data.replace(content, changed)
            old_tag = metadata["ETag"]
            if not old_tag:
                raise RuntimeError(f"{service} resource has no ETag for an edit")
            headers = {"Content-Type": media_type, "If-Match": old_tag}
            request("PUT", path, 204, revised, **headers)
            request("PUT", path, 412, data, **headers)
            metadata, data = request("GET", path, 200)
            if changed not in data or content in data or metadata["ETag"] in (None, old_tag):
                raise RuntimeError(f"{service} edit did not survive the stale client write")
        result[service] = (path, data)
    print("Discovered the calendar and address book and verified both resources.", flush=True)
    return result
