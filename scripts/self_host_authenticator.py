"""Enroll a disposable account with an independent time-based authenticator."""

import base64
import hashlib
import hmac
import json
import struct
import time
from urllib.error import HTTPError
from urllib.parse import parse_qs, urlsplit
from urllib.request import Request, urlopen


def code(key):
    counter = struct.pack(">Q", int(time.time()) // 30)
    secret = base64.b32decode(key + "=" * (-len(key) % 8))
    digest = hmac.digest(secret, counter, hashlib.sha1)
    offset = digest[-1] & 15
    number = int.from_bytes(digest[offset:offset + 4], "big") & 0x7fffffff
    return f"{number % 1_000_000:06}"


def enroll_management(origin, headers):
    def post(path, body):
        req = Request(origin + "/api/management/authenticator/" + path,
                      json.dumps(body).encode(), headers, method="POST")
        with urlopen(req, timeout=10) as response:
            return json.load(response)

    setup = post("start", {})
    codes = post("finish", {"flow": setup["flow"], "code": code(setup["secret"])})["backup_codes"]
    if len(codes) != 8 or len(set(codes)) != 8:
        raise RuntimeError("Administrator enrollment did not issue eight distinct backup codes")
    try:
        with urlopen(Request(origin + "/api/management/session", headers=headers), timeout=10):
            raise RuntimeError("Previous management session survived authenticator enrollment")
    except HTTPError as error:
        if error.code != 401:
            raise
    return codes[0]


def enroll(stack, api, origin, address, password):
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

    stack.compose("stop", "kevy")
    try:
        started = time.monotonic()
        try:
            login({})
        except TimeoutError as error:
            raise RuntimeError("sign-in did not return an HTTP response within 10 seconds while shared Kevy was stopped") from error
        except HTTPError as error:
            if error.code not in (500, 503) or error.headers.get_all("Set-Cookie"):
                raise RuntimeError(f"unexpected sign-in response during storage outage: HTTP {error.code}") from None
            elapsed = time.monotonic() - started
            print(f"Shared Kevy outage: sign-in returned HTTP {error.code} in {elapsed:.3f}s without a session cookie.", flush=True)
        else:
            raise RuntimeError("sign-in succeeded while authenticator storage was offline")
    finally:
        stack.start()

    challenge = login({})
    if challenge.get("requires_totp") is not True or challenge.get("token"):
        raise RuntimeError("fresh web sign-in did not request a verification code")
    session = login({"totp_code": code(key)})
    if session.get("address") != address or not session.get("token"):
        raise RuntimeError("fresh web sign-in with the authenticator failed")
    recovery = setup["recovery_codes"][0]
    recovered = login({"totp_code": recovery})
    if recovered.get("address") != address or not recovered.get("token"):
        raise RuntimeError("sign-in with the saved recovery code failed")
    try:
        login({"totp_code": recovery})
    except HTTPError as error:
        if error.code != 401:
            raise
    else:
        raise RuntimeError("the recovery code could be used twice")
    print("Authenticator storage outage refused sign-in; the first request after restart required the enrolled factor.", flush=True)
    return key
