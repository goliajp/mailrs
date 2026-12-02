"""Offline provisioning rehearsal using real age and isolated control-plane fixtures."""
import argparse
import contextlib
import io
import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import host
import manage


class RecoveryKitTest(unittest.TestCase):
    def test_envelope_rotation_and_idempotent_activation(self):
        with tempfile.TemporaryDirectory() as temp:
            identity = str(Path(temp, "identity"))
            subprocess.run(["age-keygen", "-o", identity], check=True, capture_output=True)
            recipient = manage.run(["age-keygen", "-y", identity]).decode().strip()
            args = argparse.Namespace(host="fixture", address="test@example.invalid", recipient=recipient,
                                      identity=identity, kit=None)
            vault, db = {}, {}
            real_run = manage.run

            def cli(argv, data=None):
                if argv[0] != "devops":
                    return real_run(argv, data)
                if argv[2] == "set":
                    vault[argv[3]] = data
                return vault[argv[3]]

            def kv(cmd, key, *values):
                record = db.get(key, {})
                if cmd == "HGET":
                    return record.get(values[0], "")
                if cmd == "HLEN":
                    return str(len(record))
                if cmd == "HSET":
                    db.setdefault(key, {}).update(zip(values[::2], values[1::2]))
                    return "1"
                if cmd == "RENAME":
                    db[values[0]] = db.pop(key)
                    return "OK"
                if cmd == "DEL":
                    return str(int(db.pop(key, None) is not None))
                self.fail(f"unexpected store operation: {cmd}")

            def directory(path):
                if path == "accounts":
                    return {"items": [{"address": args.address, "active": True, "created_at": 1}]}
                self.assertTrue(path.endswith("/effective-permissions"))
                return {"is_super": True}

            def adapter(args, **request):
                request["address"] = args.address
                output = io.StringIO()
                with patch.object(host.sys, "argv", ["host.py", json.dumps(request)]), \
                     patch.object(host, "directory", return_value=directory), patch.object(host, "kv", kv), \
                     patch.object(host, "open", side_effect=lambda *_: open(Path(temp, "lock"), "a")), \
                     patch.object(host.subprocess, "run"), contextlib.redirect_stdout(output):
                    host.main()
                return json.loads(output.getvalue())

            with patch.object(manage, "host", adapter), patch.object(manage, "run", cli), \
                 contextlib.redirect_stdout(io.StringIO()):
                manage.prepare(args)
                old = next(iter(vault))
                self.assertNotIn(b"MR-", vault[old])
                self.assertTrue(vault[old].startswith(b"-----BEGIN AGE ENCRYPTED FILE-----"))
                self.assertEqual(adapter(args, action="status")["remaining"], 0)
                args.kit = old
                manage.activate(args)
                record = db["mailrs:root-recovery:v1"]
                record.pop(next(k for k in record if k.startswith("proof:")))
                manage.activate(args)
                self.assertEqual(adapter(args, action="status")["remaining"], 7)
                manage.prepare(args)
                args.kit = next(k for k in vault if k != old)
                self.assertEqual(adapter(args, action="status")["remaining"], 7)
                manage.activate(args)
                self.assertEqual(adapter(args, action="status")["remaining"], 8)
                args.kit = old
                with self.assertRaises(SystemExit):
                    manage.activate(args)


if __name__ == "__main__":
    unittest.main()
