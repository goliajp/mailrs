"""Enroll a disposable account with an independent time-based authenticator."""

import base64
import hashlib
import hmac
import json
import struct
import time
from urllib.parse import parse_qs, urlsplit
from urllib.request import Request, urlopen


def code(key):
    counter = struct.pack(">Q", int(time.time()) // 30)
    secret = base64.b32decode(key + "=" * (-len(key) % 8))
    digest = hmac.digest(secret, counter, hashlib.sha1)
    offset = digest[-1] & 15
    number = int.from_bytes(digest[offset:offset + 4], "big") & 0x7fffffff
    return f"{number % 1_000_000:06}"


def enroll(api, origin, address, password):
    setup = api("POST", "/api/auth/totp/setup", {})
    uri = urlsplit(setup["otpauth_url"])
    params = parse_qs(uri.query)
    key = setup["secret"]
    if (uri.scheme, uri.netloc, params.get("secret")) != ("otpauth", "totp", [key]):
        raise RuntimeError("the authenticator URI and manual setup key disagree")
    if api("POST", "/api/auth/totp/enable", {"code": code(key)}).get("success") is not True:
        raise RuntimeError("authenticator enrollment failed")
    if api("GET", "/api/auth/totp/status").get("enabled") is not True:
        raise RuntimeError("enrollment status did not change")

    def login(extra):
        body = json.dumps({"address": address, "password": password, **extra}).encode()
        request = Request(origin + "/api/auth/login", body, {"Content-Type": "application/json"})
        with urlopen(request, timeout=10) as reply:
            return json.load(reply)

    challenge = login({})
    if challenge.get("requires_totp") is not True or challenge.get("token"):
        raise RuntimeError("fresh web sign-in did not request a verification code")
    session = login({"totp_code": code(key)})
    if session.get("address") != address or not session.get("token"):
        raise RuntimeError("fresh web sign-in with the authenticator failed")
    return key
