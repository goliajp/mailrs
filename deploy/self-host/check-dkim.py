#!/usr/bin/env python3
"""Compare a Mailrs installation's RSA signing key with its DNS TXT record."""

import argparse
import base64
from pathlib import Path
import re
import shlex
import subprocess
import sys

from configure import dkim_record, dkim_value, dns_name, signing_public_key


def published_key(answer, owner):
    status = re.search(r"^;; ->>HEADER<<-.*?status: (\w+),", answer, re.MULTILINE)
    if not status:
        raise ValueError("DNS resolver returned no response header")
    if status[1] == "NXDOMAIN":
        raise ValueError("record name does not exist; check the name and DNS propagation")
    if status[1] != "NOERROR":
        raise ValueError(f"DNS resolver returned {status[1]}; check the resolver or retry")
    aliases = {}
    text_records = {}
    for line in answer.splitlines():
        fields = line.split(None, 4)
        if len(fields) != 5 or fields[2] != "IN":
            continue
        name = fields[0].lower()
        if fields[3] == "TXT":
            text_records.setdefault(name, []).append(fields[4])
        elif fields[3] == "CNAME":
            aliases.setdefault(name, set()).add(fields[4].strip().lower())
    name = owner.lower()
    seen = set()
    while name in aliases:
        if name in seen or len(aliases[name]) != 1 or name in text_records:
            raise ValueError(f"invalid CNAME chain for {owner}")
        seen.add(name)
        name = next(iter(aliases[name]))
    records = text_records.get(name, [])
    if not records:
        raise ValueError(f"no TXT record found for {owner}; check the selector and DNS propagation")
    if len(records) > 1:
        raise ValueError("found multiple TXT records; publish the quoted pieces as one TXT record")
    tags = {}
    for field in "".join(shlex.split(records[0])).strip().rstrip(";").split(";"):
        name, separator, value = field.partition("=")
        name = name.strip()
        if not separator or not name or name in tags:
            raise ValueError("invalid DKIM tag list")
        if name == "v" and tags:
            raise ValueError("DKIM version (v=) must be the first tag")
        tags[name] = value.strip()
    if tags.get("v", "DKIM1") != "DKIM1" or tags.get("k", "rsa") != "rsa":
        raise ValueError("expected a DKIM1 RSA key")
    hashes = [item.strip() for item in tags.get("h", "sha256").split(":")]
    if "sha256" not in hashes:
        raise ValueError("the DNS key does not allow SHA-256; check the h= tag")
    services = [item.strip() for item in tags.get("s", "*").split(":")]
    if not {"email", "*"}.intersection(services):
        raise ValueError("the DNS key does not allow the email service; check the s= tag")
    if not tags.get("p"):
        raise ValueError("missing or empty public key (p=)")
    try:
        return base64.b64decode("".join(tags["p"].split()), validate=True)
    except ValueError as error:
        raise ValueError("invalid base64 in the public key (p=)") from error


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("domain", type=dns_name, help="domain after @ in the mailbox address")
    output = parser.add_mutually_exclusive_group()
    output.add_argument("--print-value", action="store_true",
                        help="print the TXT value for a DNS provider’s single value field")
    output.add_argument("--print-record", action="store_true",
                        help="print the public TXT record for the installed key without querying DNS")
    output.add_argument("--stdin", action="store_true",
                        help="verify dig +noall +comments +answer output from another machine")
    args = parser.parse_args()
    owner = f"mail._domainkey.{args.domain}."
    key = Path(__file__).resolve().parent / "dkim/mail.key"
    public = signing_public_key(key.read_bytes())
    if args.print_value:
        print(dkim_value(public))
        return
    if args.print_record:
        print(dkim_record(args.domain, public))
        return
    try:
        answer = sys.stdin.read() if args.stdin else subprocess.check_output(
            ["dig", "+noall", "+comments", "+answer", "+time=3", "+tries=2", "TXT", owner],
            text=True,
        )
        if published_key(answer, owner) != public:
            raise ValueError("published public key differs from dkim/mail.key")
    except FileNotFoundError:
        sys.exit("Install the dig DNS utility on the mail host and run the check again.")
    except subprocess.CalledProcessError:
        sys.exit(f"{owner} DNS lookup failed; check the host's DNS resolver.")
    except ValueError as error:
        sys.exit(f"{owner} {error}")
    print(f"OK {owner} matches this installation's signing key.")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError) as error:
        sys.exit(str(error))
