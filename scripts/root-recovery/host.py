"""Mailrs hosted installation adapter. Called over authenticated SSH by manage.py."""

import fcntl
import json
import subprocess
import sys
import urllib.parse
import urllib.request
import uuid


def command(*args):
    return subprocess.check_output(args, text=True).strip()


def kv(*args):
    value = command("docker", "exec", "mailrs-kevy", "kevy-cli", "--raw", *args)
    if value.startswith(("ERR ", "(error)", "WRONGTYPE ", "NOAUTH ")):
        raise RuntimeError("Recovery store refused the operation")
    return value


def directory():
    config = json.loads(command("docker", "inspect", "mailrs-webapi-fc"))[0]["Config"]
    env = dict(v.split("=", 1) for v in config["Env"] if "=" in v)

    def get(path):
        req = urllib.request.Request("http://127.0.0.1:3201/v1/admin/" + path,
                                     headers={"Authorization": "Bearer " + env["MAILRS_CORE_API_SECRET"]})
        with urllib.request.urlopen(req, timeout=10) as reply:
            return json.load(reply)
    return get


def main():
    request = json.loads(sys.argv[1])
    address = request["address"]
    get = directory()
    account = next((a for a in get("accounts")["items"] if a["address"] == address and a["active"]), None)
    path = "accounts/" + urllib.parse.quote(address, safe="") + "/effective-permissions"
    if not account or not get(path)["is_super"]:
        raise SystemExit("Choose an active super administrator's primary address.")
    principal = f"{address}:{account['created_at']}"
    key = "mailrs:root-recovery:v1"
    with open("/run/lock/mailrs-root-recovery.lock", "a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        owner = kv("HGET", key, "principal")
        generation = kv("HGET", key, "generation")
        if owner and owner != principal:
            raise SystemExit("A different root administrator already owns this installation.")
        if request["action"] == "activate" and generation != request["generation"]:
            if request["previous"] != generation or request["principal"] != principal:
                raise SystemExit("The account or active kit changed. Prepare a fresh kit.")
            stage = key + ":stage:" + uuid.uuid4().hex
            fields = ["principal", principal, "generation", request["generation"]]
            for digest in request["proofs"]:
                fields.extend([f"proof:{principal}:{digest}", "1"])
            try:
                kv("HSET", stage, *fields)
                if int(kv("HLEN", stage)) != 10:
                    raise RuntimeError("Incomplete kit")
                if kv("RENAME", stage, key) != "OK":
                    raise RuntimeError("Activation failed")
            finally:
                kv("DEL", stage)
            generation = request["generation"]
            subprocess.run(["logger", "-t", "mailrs-root-recovery", "--",
                            f"activated {generation} for {address}"], check=True)
        print(json.dumps(dict(principal=principal, generation=generation,
                              remaining=max(0, int(kv("HLEN", key)) - 2))))


if __name__ == "__main__":
    main()
