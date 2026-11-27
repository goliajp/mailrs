#!/usr/bin/env python3
"""Exercise spam-corpus seeding in a disposable self-host PostgreSQL installation."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import runpy
import tempfile

kit = runpy.run_path(str(Path(__file__).with_name("test-self-host.py")))


def request(stack):
    result = stack.compose(
        "exec", "-T", "core", "sh", "-ec",
        'curl -sS -w "\\n%{http_code}" -H "Authorization: Bearer $MAILRS_CORE_API_SECRET" '
        '-X POST http://localhost:3301/v1/admin/maintenance:bayes-bootstrap',
        capture_output=True, text=True,
    )
    body, status = result.stdout.rsplit("\n", 1)
    return int(status), json.loads(body) if body else None


def populate(stack):
    sql = """
        INSERT INTO domains(name) VALUES ('fixture.test');
        INSERT INTO accounts(address,domain)
          VALUES ('reader@fixture.test','fixture.test'),('another@fixture.test','fixture.test');
        INSERT INTO mailboxes(id,user_address,name,uidvalidity,uidnext,highest_modseq)
          VALUES (1,'reader@fixture.test','INBOX',1,10,1),
                 (2,'reader@fixture.test','Junk',1,10,1),
                 (3,'reader@fixture.test','Sent',1,10,1),
                 (4,'another@fixture.test','INBOX',1,10,1);
        INSERT INTO messages(mailbox_id,uid,maildir_id,internal_date,thread_id)
          VALUES (1,1,'held',1,'held'),(1,2,'missing',2,'missing'),
                 (1,3,'old',3,'old'),(1,4,'recent',4,'recent'),
                 (2,1,'automatic',5,'automatic'),(3,1,'sent',6,'sent'),
                 (4,1,'second-held',1,'second-held'),(4,2,'second-ham',2,'second-ham');
        INSERT INTO quarantine_holds(account_address,thread_id)
          VALUES ('reader@fixture.test','held'),('reader@fixture.test','missing'),
                 ('another@fixture.test','second-held');
    """
    stack.compose("exec", "-T", "postgres", "psql", "-v", "ON_ERROR_STOP=1",
                  "-U", "mailrs", "-d", "mailrs", input=sql, text=True)
    stack.compose("exec", "-T", "core", "sh", "-ec", """
        mkdir -p "$MAILRS_MAILDIR"
        cd "$MAILRS_MAILDIR"
        for account in reader another; do
            mkdir -p fixture.test/$account/new
            case $account in
                reader) samples="held old recent automatic sent";;
                another) samples="second-held second-ham";;
            esac
            for sample in $samples; do
                printf 'From: sender@source.test\r\nSubject: Training example\r\n\r\nMessage %s\r\n' "$sample" \
                    > "fixture.test/$account/new/$sample"
            done
        done
    """)


def verify(stack):
    stack.compose("up", "-d", "--pull", "never", "--wait", "core")
    stack.compose("exec", "-T", "core", "sh", "-ec", 'test "$(id -u):$(id -g)" = 10001:10001')
    # This fresh volume was populated by the SQL image first. The sender
    # must be able to create its own spool and liveness directories in it.
    stack.compose("run", "--rm", "--no-deps", "-T", "--entrypoint", "sh", "sender",
                  "-ec", 'test -w /data && test -w /data/maildir')
    assert request(stack) == (200, {"accounts": 0, "ham_trained": 0, "spam_trained": 0})
    for invalid in ("unreadable", "-1"):
        stack.compose("exec", "-T", "kevy", "kevy-cli", "HSET", "bayes:v2:meta",
                      "ham_msgs", invalid, capture_output=True)
        assert request(stack)[0] == 500
    stack.compose("exec", "-T", "kevy", "kevy-cli", "DEL", "bayes:v2:meta", capture_output=True)
    populate(stack)
    with ThreadPoolExecutor(max_workers=2) as pool:
        results = sorted(pool.map(request, [stack, stack]), key=lambda item: item[0])
    assert results == [(200, {"accounts": 2, "ham_trained": 2, "spam_trained": 2}),
                       (409, {"error": "corpus already populated"})], results
    assert request(stack) == (409, {"error": "corpus already populated"})
    for label, expected in (("spam", {"held", "second-held"}), ("ham", {"recent", "second-ham"})):
        result = stack.compose("exec", "-T", "kevy", "kevy-cli", "--raw", "SMEMBERS",
                               "bayes:v2:corpus:" + label, capture_output=True, text=True)
        assert set(result.stdout.splitlines()) == expected, result.stdout
        total = stack.compose("exec", "-T", "kevy", "kevy-cli", "--raw", "HGET",
                              "bayes:v2:meta", label + "_msgs", capture_output=True, text=True)
        assert int(total.stdout) == len(expected), total.stdout


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version")
    parser.add_argument("pg_core_image")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        install = kit["prepare"](Path(directory), args.version, args.pg_core_image)
        stack = kit["Stack"](install, dict(os.environ, MAILRS_PG_CORE_IMAGE=args.pg_core_image))
        try:
            verify(stack)
            print("PostgreSQL spam corpus initialization passed.")
        finally:
            stack.compose("down", "-v", "--remove-orphans")
