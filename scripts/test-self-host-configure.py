"""Exercise first-install configuration without Docker or live DNS."""

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]


class ConfigureTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.install = Path(directory.name)
        self.script = self.install / "configure.py"
        shutil.copyfile(ROOT / "deploy/self-host/configure.py", self.script)
        (self.install / "VERSION").write_text("2.264.0\n")
        self.env = self.install / ".env"
        self.key = self.install / "dkim/mail.key"

    def configure(self, *extra):
        return subprocess.run([sys.executable, self.script, "--domain", "example.org",
                               "--hostname", "mail.example.org", *extra], capture_output=True)

    def test_two_installers_preserve_one_configuration_and_key(self):
        with ThreadPoolExecutor(max_workers=2) as workers:
            runs = list(workers.map(lambda _: self.configure(), range(2)))
        self.assertEqual(sum(run.returncode == 0 for run in runs), 1)
        settings = self.env.read_bytes()
        material = self.key.read_bytes()
        secret = re.search(rb"^MAILRS_CORE_API_SECRET=([0-9a-f]{64})$", settings, re.M)
        self.assertIsNotNone(secret)
        for run in runs:
            self.assertNotIn(secret[1], run.stdout + run.stderr)
        for path in (self.env, self.key):
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o600)
        self.assertNotEqual(self.configure().returncode, 0)
        self.assertEqual(self.env.read_bytes(), settings)
        self.assertEqual(self.key.read_bytes(), material)
        self.env.unlink()
        self.assertEqual(self.configure().returncode, 0)
        self.assertEqual(self.key.read_bytes(), material)

    def test_invalid_domain_or_tag_leaves_installation_unconfigured(self):
        for args in [("--domain", "example.org\nOTHER=x"),
                     ("--hostname", "https://mail.example.org"), ("--version", "invalid tag")]:
            with self.subTest(args=args):
                self.assertNotEqual(self.configure(*args).returncode, 0)
                self.assertFalse(self.env.exists())
                self.assertFalse(self.key.parent.exists())


if __name__ == "__main__":
    unittest.main()
