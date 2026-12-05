"""Exercise first-install configuration without Docker or live DNS."""

from concurrent.futures import ThreadPoolExecutor
import fcntl
import json
import os
from pathlib import Path
import re
import runpy
import shlex
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import Mock, patch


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

    def test_release_kit_contains_installation_browser_checks(self):
        version = "3.0.0-rc.1"
        archive = Path(subprocess.check_output(
            [sys.executable, ROOT / "scripts/package-self-host.py", version, self.install], text=True).strip())
        with tarfile.open(archive) as kit:
            for script in (ROOT / "web/tests").glob("self-host-*.mjs"):
                with self.subTest(script=script.name):
                    member = f"mailrs-self-host-{version}/web/tests/{script.name}"
                    self.assertEqual(kit.extractfile(member).read(), script.read_bytes())

    def test_management_rehearsal_preserves_the_founder_and_retires_the_named_operator(self):
        exercise = runpy.run_path(str(ROOT / "scripts/test-self-host.py"))["check_empty_installation_management"]
        stack = Mock(install=self.install, env={"MAILRS_HOSTNAME": "mail.example.test"})
        events = []

        def compose(*args, **options):
            events.append(args[-3:] if args[0] == "run" else args[:1])
            if args[-1].endswith("/api/management/enrollment/start"):
                self.assertEqual(json.loads(options["input"]), {"username": "second.operator", "grant": "--add-instance-admin-grant"})
                return subprocess.CompletedProcess(args, 0, stdout="403")
            return subprocess.CompletedProcess(args, 0, stdout='{"items":[]}')

        def setup(args, **options):
            action = args[2]
            events.append((action,))
            if action == "--status":
                record = {"founding_username": "installation.operator", "founding_admin_id": "installation.operator-id"}
                return subprocess.CompletedProcess(args, 0, stdout=json.dumps({
                    "installation": record if ("--username",) in events else None}))
            Path(args[-1]).touch(mode=0o600)
            Path(args[-1]).write_text(action + "-grant")

        def browser(project, script, data, stdout):
            self.assertIs(project, stack)
            self.assertEqual(script, "self-host-management.mjs")
            self.assertEqual(stdout, subprocess.PIPE)
            directory = ["installation.operator"]
            if data["username"] == "second.operator":
                directory.append("second.operator")
            self.assertEqual(data["directory"], directory)
            events.append(("browser", data["grant"]))
            return subprocess.CompletedProcess([], 0, stdout=json.dumps({"id": data["username"] + "-id"}))

        stack.compose.side_effect = compose
        stack.start.side_effect = lambda: events.append(("start",))
        # Resolve the same entry point and helper that ship in the release kit.
        self.assertTrue(callable(exercise.__globals__["browser_check"]))
        with patch.dict(exercise.__globals__, run=setup, browser_check=browser):
            exercise(stack)
        self.assertEqual(events, [("exec",), ("--status",), ("--username",), ("browser", "--username-grant"),
                                  ("stop",), ("--status",), ("--recover",), ("start",),
                                  ("browser", "--recover-grant"), ("--add-instance-admin",),
                                  ("--reissue",), ("exec",), ("browser", "--reissue-grant"),
                                  ("retire-instance-admin", "second.operator", "second.operator-id"), ("exec",)])

    def test_release_kit_can_inventory_a_legacy_account_listing(self):
        version = "3.0.0-rc.1"
        archive = Path(subprocess.check_output(
            [sys.executable, ROOT / "scripts/package-self-host.py", version, self.install], text=True).strip())
        with tarfile.open(archive) as kit:
            script = self.install / "inventory-agent-keys.py"
            script.write_bytes(kit.extractfile(f"mailrs-self-host-{version}/deploy/self-host/{script.name}").read())
        rows = [{"id": 1, "name": "private-name", "scopes": []},
                {"id": 2, "scopes": ["mail:read", "admin"]}, {"id": 3, "scopes": ["private-scope"]}]
        report = subprocess.run([sys.executable, script], input=json.dumps({"items": rows}),
                                capture_output=True, text=True, check=True)
        self.assertEqual(json.loads(report.stdout), {"listed_keys": 3, "empty_scopes": 1,
                         "contains_admin": 1, "other_nonempty": 1})
        self.assertEqual(report.stderr, "")
        for invalid in [dict(rows[0], id=0), dict(rows[0], id=-1), rows[0]]:
            failed = subprocess.run([sys.executable, script], input=json.dumps({"items": rows + [invalid]}),
                                    capture_output=True, text=True)
            self.assertNotEqual(failed.returncode, 0)
            self.assertEqual(failed.stdout, "")
            self.assertNotIn("private-name", failed.stderr)

    def test_kit_version_fits_both_image_tags(self):
        for length, accepted in ((125, True), (126, False)):
            with self.subTest(length=length):
                version = "1.0.0-" + "x" * (length - 6)
                result = subprocess.run([sys.executable, ROOT / "scripts/package-self-host.py",
                                         version, self.install], capture_output=True)
                self.assertEqual(result.returncode == 0, accepted)
                self.assertEqual((self.install / f"mailrs-self-host-{version}.tar.gz").exists(), accepted)

    def test_kit_readme_identifies_prereleases(self):
        for version, preview in (("3.0.0", False), ("3.0.0-rc.3", True), ("3.0.0-beta.1", True)):
            with self.subTest(version=version):
                archive = subprocess.check_output(
                    [sys.executable, ROOT / "scripts/package-self-host.py", version, self.install], text=True).strip()
                with tarfile.open(archive) as kit:
                    guide = kit.extractfile(f"mailrs-self-host-{version}/README.md").read().decode()
                self.assertEqual("pre-release installation kit for testing" in guide, preview)

    def test_packaging_retry_preserves_release_files(self):
        version = "3.0.0-rc.1"
        command = [sys.executable, ROOT / "scripts/package-self-host.py", version, self.install]
        def package():
            return subprocess.run(command, capture_output=True)
        with ThreadPoolExecutor(max_workers=2) as pool:
            results = [pool.submit(package) for _ in range(2)]
            for result in results:
                self.assertEqual(result.result().returncode, 0)
        archive = self.install / f"mailrs-self-host-{version}.tar.gz"
        checksum = archive.with_suffix(".gz.sha256")
        archived = archive.read_bytes()
        self.assertEqual(archived[8], 2, "release gzip header must indicate maximum compression")
        digest = checksum.read_bytes()
        checksum.unlink()
        self.assertEqual(package().returncode, 0)
        self.assertEqual(checksum.read_bytes(), digest)
        archive.unlink()
        checksum.write_bytes(b"other release")
        self.assertNotEqual(package().returncode, 0)
        self.assertFalse(archive.exists())
        self.assertEqual(checksum.read_bytes(), b"other release")
        archive.write_bytes(archived + b"other content")
        checksum.write_bytes(digest)
        self.assertNotEqual(package().returncode, 0)
        self.assertEqual(archive.read_bytes(), archived + b"other content")
        self.assertEqual(checksum.read_bytes(), digest)

    def test_second_instance_administrator_gets_an_independent_enrollment_grant(self):
        script = self.install / "setup-admin.py"
        shutil.copyfile(ROOT / "deploy/self-host/setup-admin.py", script)
        docker = self.install / "docker"
        docker.write_text("""#!/bin/sh
set -eu
case "$*" in
  *"core add-instance-admin second.operator") echo create >> calls ;;
  *"core enroll second.operator") cmp -s - second-grant && echo enroll >> calls ;;
  *) exit 2 ;;
esac
""")
        docker.chmod(0o700)
        env = dict(os.environ, PATH=str(self.install) + os.pathsep + os.environ["PATH"])
        grant = self.install / "second-grant"
        result = subprocess.run([sys.executable, script, "--add-instance-admin", "second.operator",
                                 "--enrollment-file", grant], env=env, capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.install / "calls").read_text().splitlines(), ["create", "enroll"])
        self.assertEqual(stat.S_IMODE(grant.stat().st_mode), 0o600)
        self.assertNotIn(grant.read_bytes().strip(), result.stdout + result.stderr)

    def test_reissue_uses_only_enrollment_for_an_existing_administrator(self):
        script = ROOT / "deploy/self-host/setup-admin.py"
        grant = self.install / "renewed-grant"
        docker = self.install / "docker"
        docker.write_text("""#!/bin/sh
set -eu
test "$*" = 'compose run --rm --no-deps -T --entrypoint mailrs-bootstrap-admin core enroll delegated.operator'
cmp - "$GRANT"
echo issued >> calls
""")
        docker.chmod(0o700)
        env = dict(os.environ, PATH=str(self.install) + os.pathsep + os.environ["PATH"], GRANT=str(grant))
        args = [sys.executable, script, "--installation", self.install, "--reissue", "delegated.operator"]
        self.assertNotEqual(subprocess.run(args, env=env, capture_output=True).returncode, 0)
        result = subprocess.run([*args, "--enrollment-file", grant], env=env, capture_output=True, check=True)
        self.assertEqual((self.install / "calls").read_text(), "issued\n")
        self.assertEqual(stat.S_IMODE(grant.stat().st_mode), 0o600)
        self.assertNotIn(grant.read_bytes().strip(), result.stdout + result.stderr)

    def test_status_reads_the_installation_without_a_grant_or_mailbox(self):
        script = self.install / "setup-admin.py"
        shutil.copyfile(ROOT / "deploy/self-host/setup-admin.py", script)
        docker = self.install / "docker"
        docker.write_text("#!/bin/sh\n" + """set -eu
test "$*" = 'compose run --rm --no-deps -T --entrypoint mailrs-bootstrap-admin core installation-status'
echo '{"installation":null}'
""")
        docker.chmod(0o755)
        env = dict(os.environ, PATH=str(self.install) + os.pathsep + os.environ["PATH"])
        args = [sys.executable, script, "--status"]
        result = subprocess.run(args, env=env, check=True, capture_output=True, text=True)
        self.assertEqual(json.loads(result.stdout), {"installation": None})
        grant = self.install / "unwanted-grant"
        result = subprocess.run([*args, "--enrollment-file", grant], env=env, capture_output=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(grant.exists())

    def test_hosted_setup_and_recovery_use_the_selected_compose_directory(self):
        project = self.install / "hosted install"
        project.mkdir()
        docker = self.install / "docker"
        docker.write_text("""#!/bin/sh
set -eu
test "$PWD" -ef "$PROJECT"
test "$MAILRS_FASTCORE_PULL_POLICY" = never
if read -r unexpected_input; then exit 3; fi
shift 7
test "$1" = fastcore
case "$2" in installation-status|kit-status) echo "$2";; *) exit 1;; esac
""")
        docker.chmod(0o755)
        env = dict(os.environ, PROJECT=str(project), PATH=str(self.install) + os.pathsep + os.environ["PATH"])
        options = ["--installation", str(project), "--core-service", "fastcore"]
        for tool, operation, expected in [("setup-admin.py", "--status", "installation-status"),
                                          ("recovery-kit.py", "status", "kit-status")]:
            script = ROOT / "deploy/self-host" / tool
            result = subprocess.run([sys.executable, script, *options, operation], env=env, input="caller input\n",
                                    check=True, capture_output=True, text=True)
            self.assertEqual(result.stdout.strip(), expected)

    def test_host_recovery_protects_the_grant_before_calling_the_core(self):
        script = self.install / "setup-admin.py"
        shutil.copyfile(ROOT / "deploy/self-host/setup-admin.py", script)
        docker = self.install / "docker"
        docker.write_text("#!/bin/sh\n" + """set -eu
test "$*" = 'compose run --rm --no-deps -T --entrypoint mailrs-bootstrap-admin core recover operator'
cmp - "$GRANT"
echo called >> calls
""")
        docker.chmod(0o755)
        grant = self.install / "recovery-grant"
        env = dict(os.environ, PATH=str(self.install) + os.pathsep + os.environ["PATH"], GRANT=str(grant))
        command = [sys.executable, script, "--recover", "operator"]
        missing = subprocess.run(command, env=env, capture_output=True)
        self.assertNotEqual(missing.returncode, 0)
        args = [*command, "--enrollment-file", str(grant)]
        done = subprocess.run(args, env=env, check=True, capture_output=True)
        secret = grant.read_bytes().strip()
        self.assertEqual(len(secret), 43)
        self.assertEqual(stat.S_IMODE(grant.stat().st_mode), 0o600)
        self.assertNotIn(secret, done.stdout + done.stderr)
        self.assertNotEqual(subprocess.run(args, env=env, capture_output=True).returncode, 0)
        self.assertEqual((self.install / "calls").read_text(), "called\n")

    def test_admin_setup_restores_service_and_preserves_failures(self):
        script = self.install / "setup-admin.py"
        shutil.copyfile(ROOT / "deploy/self-host/setup-admin.py", script)
        docker = self.install / "docker"
        docker.write_text('#!/bin/sh\n'
                          'if [ "$2 $3" = "start --help" ]; then echo "${START_FLAGS:---wait --wait-timeout}"; exit 0; fi\n'
                          'if [ "$2 $3" = "ps --status" ]; then printf "%s\\n" "${RESUMED:-core\nreceiver\nweb}"; exit 0; fi\n'
                          'case "$*" in *"{{.Health}}"*) printf "%s\\n" "${HEALTH:-core running healthy}"; exit 0;; esac\n'
                          'echo "$2" >> calls\n'
                          'if [ "$2" = "$FAIL" ]; then exit 17; fi\n'
                          'if [ "$2" = exec ]; then for arg do :; done; echo "$arg" > lookup; printf "%s" "${LOOKUP:-200}"; fi\n'
                          'if [ "$2" = ps ]; then printf "%s\\n" "${STATES:-web running\nreceiver running\ncore running}"; fi\n'
                          'if [ "$2" = stop ] || [ "$2" = start ]; then echo "$*" >> changed; fi\n'
                          'if [ "$2" = run ]; then for arg do :; done; echo "$arg" > grant-address; fi\n'
                          'if [ "$2" = run ] && [ "$FAIL" = interrupt ]; then kill -TERM "$PPID"; fi\n')
        docker.chmod(0o700)
        env = dict(os.environ, PATH=str(self.install) + os.pathsep + os.environ["PATH"])
        invalid = subprocess.run([sys.executable, script, "missing-at"], env=env, capture_output=True)
        self.assertNotEqual(invalid.returncode, 0)
        self.assertIn(b"enter a mailbox address", invalid.stderr)
        self.assertFalse((self.install / "calls").exists())
        for fail, calls, code in [
                ("exec", ["exec"], 1),
                ("ps", ["exec", "ps"], 17),
                ("stop", ["exec", "ps", "stop", "start"], 17),
                ("run", ["exec", "ps", "stop", "run", "start"], 17),
                ("interrupt", ["exec", "ps", "stop", "run", "start"], 143),
                ("start", ["exec", "ps", "stop", "run", "start"], 1),
                ("", ["exec", "ps", "stop", "run", "start"], 0)]:
            with self.subTest(fail=fail):
                env = dict(os.environ, PATH=str(self.install) + os.pathsep + os.environ["PATH"], FAIL=fail)
                result = subprocess.run([sys.executable, script, "reader@example.org"], capture_output=True, env=env)
                self.assertEqual(result.returncode, code, result.stderr)
                record = self.install / "calls"
                self.assertEqual(record.read_text().splitlines(), calls)
                record.unlink()

        for status, message in [("404", "Mailbox not found"), ("503", "HTTP 503")]:
            failed = subprocess.run([sys.executable, script, "first+ops@BÜCHER.example"],
                                    env=dict(env, LOOKUP=status), capture_output=True, text=True)
            self.assertNotEqual(failed.returncode, 0)
            self.assertIn(message, failed.stderr)
            self.assertEqual((self.install / "calls").read_text().splitlines(), ["exec"])
            self.assertEqual((self.install / "lookup").read_text().strip(),
                             "http://localhost:3301/v1/admin/accounts/first%2Bops%40xn--bcher-kva.example/credentials")
            (self.install / "calls").unlink()

        changed = self.install / "changed"
        incomplete = subprocess.run([sys.executable, script, "reader@example.org"],
                                    env=dict(env, RESUMED="receiver"), capture_output=True)
        self.assertNotEqual(incomplete.returncode, 0)
        self.assertIn(b"Services missing after restart: core, web", incomplete.stderr)
        (self.install / "calls").unlink()
        changed.unlink()
        legacy = dict(env, STATES="web exited\nreceiver exited\ncore running", START_FLAGS="--dry-run",
                      RESUMED="core")
        result = subprocess.run([sys.executable, script, "reader@example.org"], env=legacy, capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(changed.read_text().splitlines(), ["compose stop core", "compose start core"])
        changed.unlink()
        unhealthy = subprocess.run([sys.executable, script, "reader@example.org"],
                                   env=dict(legacy, HEALTH="core running unhealthy"), capture_output=True)
        self.assertNotEqual(unhealthy.returncode, 0)
        self.assertIn(b"core failed to recover", unhealthy.stderr)
        changed.unlink()
        (self.install / "calls").unlink()
        quiet = dict(env, STATES="web exited\nreceiver exited\ncore running")
        result = subprocess.run([sys.executable, script, "Reader@BÜCHER.example"], env=quiet, capture_output=True)
        self.assertEqual((self.install / "grant-address").read_text().strip(), "Reader@xn--bcher-kva.example")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(changed.read_text().splitlines(),
                         ["compose stop core", "compose start --wait --wait-timeout 180 core"])
        changed.unlink()
        (self.install / "calls").unlink()
        unstable = dict(env, STATES="core running\nreceiver restarting")
        result = subprocess.run([sys.executable, script, "reader@example.org"], env=unstable, capture_output=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"receiver is restarting", result.stderr)
        self.assertFalse(changed.exists())
        (self.install / "calls").unlink()

        directory = os.open(self.install, os.O_RDONLY)
        try:
            fcntl.flock(directory, fcntl.LOCK_EX)
            busy = subprocess.run([sys.executable, script, "reader@example.org"],
                                  env=env, capture_output=True, text=True)
            self.assertNotEqual(busy.returncode, 0)
            self.assertIn("already running", busy.stderr)
            self.assertFalse((self.install / "calls").exists())
        finally:
            os.close(directory)

    def test_mailbox_creation_checks_address_and_domain_before_posting(self):
        script = self.install / "create-mailbox.py"
        shutil.copyfile(ROOT / "deploy/self-host/create-mailbox.py", script)
        shutil.copyfile(ROOT / "deploy/self-host/common-passwords.txt", self.install / "common-passwords.txt")
        docker = self.install / "docker"
        docker.write_text('#!/bin/sh\nshift 4\nexec "$@"\n')
        curl = self.install / "curl"
        curl.write_text('#!/bin/sh\ncat > request.json\n[ "$RESPONSE" != timeout ] || exit 28\nprintf "%s" "$RESPONSE"\n')
        for tool in (docker, curl):
            tool.chmod(0o700)
        env = dict(os.environ, PATH=str(self.install) + os.pathsep + os.environ["PATH"],
                   MAILRS_LOCAL_DOMAINS="example.org, EXAMPLE.NET", RESPONSE="204")
        request = self.install / "request.json"
        confirmed = "fixture passphrase for setup\n" * 2
        for address, passwords, response, expected, posted in (
                ("reader@example.org", "short\n" * 2, "204", "12 and 1024", False),
                ("reader@example.org", ("x" * 1025 + "\n") * 2, "204", "12 and 1024", False),
                ("reader@example.org", "UnBelievable\n" * 2, "204", "commonly used", False),
                ("reader@example.org", "", "204", "cancelled before contacting", False),
                ("reader@example.org", "password entered once\n", "204", "cancelled before contacting", False),
                ("reader@example.org", confirmed, "timeout", "creation was not confirmed", True),
                ("reader@example.org", confirmed, "503", "temporarily unavailable", True),
                ("missing-at", "", "204", "enter a mailbox address", False),
                ("reader@example.org", "a\nb\n", "204", "same nonempty password", False),
                ("reader@wrongexample.org", confirmed, "204", "not served", False),
                ("reader@Example.NET", confirmed, "204", "Created mailbox reader@example.net", True),
                ("reader@example.org", confirmed, "409", "already in use", True)):
            with self.subTest(address=address, response=response):
                result = subprocess.run([sys.executable, script, address], input=passwords, capture_output=True,
                                        text=True, env=dict(env, RESPONSE=response), start_new_session=True)
                self.assertIn(expected, result.stdout + result.stderr)
                self.assertNotIn("Traceback", result.stderr)
                self.assertNotIn("fixture passphrase", result.stdout + result.stderr)
                self.assertEqual(result.returncode == 0, expected.startswith("Created"))
                self.assertEqual(request.exists(), posted)
                if posted:
                    self.assertEqual(json.loads(request.read_text())["address"], address.lower())
                    request.unlink()

    def test_running_web_build_and_selected_storage_must_match_the_kit(self):
        import io
        import runpy
        from unittest.mock import patch

        with patch.object(sys, "path", [str(ROOT / "deploy/self-host"), *sys.path]):
            verify = runpy.run_path(str(ROOT / "deploy/self-host/check-release.py"))["verify_web_build"]
        commit = "d" * 40
        for postgres in (False, True):
            healthy = dict(version="3.0.0", commit=commit, ok=True, kevy=True, pg=True if postgres else None,
                           spool={"unresolved": 0})
            for changes in ({}, {"commit": None}, {"version": "2.0.0"}, {"ok": False},
                            {"kevy": False}, {"pg": None if postgres else True}, {"spool": None},
                            {"spool": {}}, {"spool": {"unresolved": None}}, {"spool": {"unresolved": True}},
                            {"spool": {"unresolved": -1}}):
                payload = json.dumps(dict(healthy, **changes))
                with self.subTest(postgres=postgres, changes=changes), patch.dict(verify.__globals__, docker=lambda *args: payload):
                    if changes:
                        with self.assertRaises(ValueError):
                            verify("3.0.0", commit, postgres)
                    else:
                        verify("3.0.0", commit, postgres)

            # A kit without revision metadata still verifies the service and its stores.
            for changes in ({"commit": None}, {"version": "older"}, {"kevy": False}, {"spool": None}):
                with self.subTest(postgres=postgres, no_revision=changes), patch.dict(
                        verify.__globals__, docker=lambda *args: json.dumps(dict(healthy, **changes))):
                    if changes == {"commit": None}:
                        verify("3.0.0", None, postgres)
                    else:
                        with self.assertRaises(ValueError):
                            verify("3.0.0", None, postgres)

            with patch.dict(verify.__globals__, docker=lambda *args: json.dumps(dict(healthy, spool={"unresolved": 2}))):
                with patch("sys.stderr", new_callable=io.StringIO) as warning:
                    verify("3.0.0", commit, postgres)
                    self.assertIn("2 queued message", warning.getvalue())

    def test_running_release_identifies_the_service_inside_a_shared_image(self):
        import runpy
        from unittest.mock import Mock, patch

        with patch.object(sys, "path", [str(ROOT / "deploy/self-host"), *sys.path]):
            check = runpy.run_path(str(ROOT / "deploy/self-host/check-release.py"))["running_problems"]
        for command, config, problem in [("mailrs-webapi", "current", None), ("/usr/local/bin/mailrs-webapi", "current", None),
                                         ("mailrs-fastcore-sender", "current", "expected mailrs-webapi"),
                                         ("mailrs-webapi", "stale", "configuration differs"),
                                         ("mailrs-webapi", "missing", "configuration differs")]:
            with self.subTest(command=command, config=config), patch.dict(check.__globals__) as values:
                values["docker"] = Mock(side_effect=["container-id", "sha256:fixture",
                                                     f"running sha256:fixture healthy {config} {command}"])
                problems = check("web", "release-image", "current", "mailrs-webapi")
                if problem is None:
                    self.assertEqual(problems, [])
                else:
                    self.assertIn(problem, problems[0])

    def test_release_check_requires_storage_for_the_selected_core(self):
        checker = self.install / "check-release.py"
        shutil.copyfile(ROOT / "deploy/self-host/check-release.py", checker)
        shutil.copyfile(ROOT / "deploy/self-host/storage_layout.py", self.install / "storage_layout.py")
        app = "ghcr.io/goliajp/mailrs:2.264.0@sha256:" + "a" * 64
        pg = "ghcr.io/goliajp/mailrs-pg-core:2.264.0-pg@sha256:" + "b" * 64
        (self.install / "release-images.txt").write_text(f"{app}\n{pg}\n")
        docker = self.install / "docker"
        docker.write_text('#!/bin/sh\ntest "$*" = "compose config --format json" || exit 2\ncat services.json\n')
        docker.chmod(0o700)
        env = dict(os.environ, PATH=str(self.install) + os.pathsep + os.environ["PATH"])
        for core, storage, missing in (("mailrs-fastcore", {}, "kevy"),
                                       ("mailrs-fastcore", {"kevy": "shared"}, ""),
                                       ("mailrs-pg-core", {"kevy": "shared"}, "postgres"),
                                       ("mailrs-pg-core", {"postgres": "sql"}, "kevy"),
                                       ("mailrs-pg-core", {"postgres": "sql", "kevy": "shared"}, "")):
            roles = {"web": "mailrs-webapi", "fetch": "mailrs-fetch", "sender": "mailrs-fastcore-sender",
                     "receiver": "mailrs-receiver"}
            services = {name: {"image": app, "entrypoint": [exe]} for name, exe in roles.items()}
            services["core"] = {"entrypoint": [core], "image": pg if core == "mailrs-pg-core" else app}
            services.update({name: {"image": image} for name, image in storage.items()})
            (self.install / "services.json").write_text(json.dumps({"services": services}))
            modes = [[], ["--show-settings"]]
            if missing:
                modes.append(["--running"])
            for flags in modes:
                with self.subTest(core=core, storage=storage, flags=flags):
                    result = subprocess.run([sys.executable, checker, *flags], cwd=self.install, env=env,
                                            capture_output=True, text=True)
                    self.assertEqual(result.returncode, int(bool(missing)), result.stderr)
                    if missing:
                        self.assertIn(f"{missing}: missing storage service", result.stderr)
                        self.assertEqual(result.stdout, "")

        result = subprocess.run([sys.executable, checker, "--check-configured-volumes"], cwd=self.install,
                                env=env, capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("expected a named volume mounted at /data on core", result.stderr)

        services["web"]["entrypoint"] = ["mailrs-receiver"]
        (self.install / "services.json").write_text(json.dumps({"services": services}))
        result = subprocess.run([sys.executable, checker], cwd=self.install, env=env, capture_output=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"web: Compose must start mailrs-webapi", result.stderr)

    def test_two_installers_preserve_one_configuration_and_key(self):
        with ThreadPoolExecutor(max_workers=2) as workers:
            runs = list(workers.map(lambda _: self.configure(), range(2)))
        self.assertEqual(sum(run.returncode == 0 for run in runs), 1)
        loser = next(run for run in runs if run.returncode != 0)
        self.assertIn(b"Resume an interrupted setup", loser.stderr)
        settings = self.env.read_bytes()
        material = self.key.read_bytes()
        self.assertEqual(material.splitlines()[0], b"-----BEGIN PRIVATE KEY-----")  # alt:allow-secret (format label)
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

    def test_retry_after_certificate_directory_failure_reuses_generated_key(self):
        certs = self.install / "certs"
        certs.touch()
        first = self.configure("--postgres")
        self.assertNotEqual(first.returncode, 0)
        self.assertFalse(self.env.exists())
        material = self.key.read_bytes()

        certs.unlink()
        retry = self.configure("--postgres")
        self.assertEqual(retry.returncode, 0, retry.stderr)
        self.assertTrue(certs.is_dir())
        self.assertEqual(self.key.read_bytes(), material)
        self.assertIn("COMPOSE_FILE=compose.yml:compose.pg.yml", self.env.read_text())

    def test_retry_preserves_unusable_imported_key_until_repaired(self):
        self.key.parent.mkdir()
        for options in (["-outform", "DER"], ["-aes-256-cbc", "-pass", "pass:"]):
            with self.subTest(options=options):
                material = subprocess.check_output(["openssl", "genpkey", "-algorithm", "RSA",
                                                    "-pkeyopt", "rsa_keygen_bits:2048", *options],
                                                   stderr=subprocess.PIPE)
                self.key.write_bytes(material)
                result = self.configure()
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(b"unencrypted RSA private key in PEM format", result.stderr)
                self.assertFalse(self.env.exists())
                self.assertEqual(self.key.read_bytes(), material)
                self.assertNotIn(material, result.stdout + result.stderr)
        repaired = subprocess.check_output(["openssl", "pkey", "-in", self.key, "-passin", "pass:"])
        self.key.write_bytes(repaired)
        self.assertEqual(self.configure().returncode, 0)
        self.assertEqual(self.key.read_bytes(), repaired)

    def test_unsuitable_imported_keys_are_preserved_and_refused_before_setup(self):
        self.key.parent.mkdir()
        checker = self.install / "check-dkim.py"
        shutil.copyfile(ROOT / "deploy/self-host/check-dkim.py", checker)
        for algorithm, bits, expected in [("RSA", 1024, b"this key has 1024 bits"),
                                           ("RSA-PSS", 2048, b"unrestricted RSA signing key")]:
            with self.subTest(algorithm=algorithm, bits=bits):
                material = subprocess.check_output(["openssl", "genpkey", "-algorithm", algorithm,
                                                    "-pkeyopt", f"rsa_keygen_bits:{bits}"], stderr=subprocess.PIPE)
                self.key.write_bytes(material)
                for result in (self.configure(), subprocess.run(
                        [sys.executable, checker, "example.org", "--print-record"], capture_output=True)):
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn(expected, result.stderr)
                    self.assertFalse(result.stdout)
                self.assertFalse(self.env.exists())
                self.assertEqual(self.key.read_bytes(), material)

    def test_published_dkim_key_matches_the_installation(self):
        checker = self.install / "check-dkim.py"
        shutil.copyfile(ROOT / "deploy/self-host/check-dkim.py", checker)
        configured = self.configure()
        self.assertEqual(configured.returncode, 0)
        self.assertIn(b"with Kevy mailbox storage", configured.stdout)
        self.assertIn(b"python3 check-tls.py mail.example.org", configured.stdout)
        self.assertIn(b"python3 check-dkim.py example.org", configured.stdout)
        txt = configured.stdout.decode().split(" IN TXT ")[1].strip()
        private = self.key.read_bytes()
        settings = self.env.read_bytes()
        recovered = subprocess.run([sys.executable, checker, "example.org", "--print-record"],
                                   capture_output=True, check=True)
        self.assertEqual(recovered.stdout, configured.stdout.splitlines(keepends=True)[-1])
        self.assertNotIn(private, recovered.stdout + recovered.stderr)
        value = subprocess.run([sys.executable, checker, "example.org", "--print-value"],
                               capture_output=True, check=True)
        self.assertEqual(value.stdout.decode(), "".join(shlex.split(txt)) + "\n")
        self.assertIn(b"v=DKIM1; k=rsa; p=", value.stdout)
        self.assertNotIn(private, value.stdout + value.stderr)
        self.assertEqual(self.env.read_bytes(), settings)
        self.assertEqual(self.key.read_bytes(), private)
        # Exercise the shipped CLI, including reading the actual RSA key.
        dig = self.install / "dig"
        dig.write_text('#!/bin/sh\nfor arg do last=$arg; done\n'
                       'test "$last" = mail._domainkey.example.org. || exit 1\n'
                       'printf "%s\\n" "$ANSWER"\n')
        dig.chmod(0o700)
        env = dict(os.environ, PATH=str(self.install) + os.pathsep + os.environ["PATH"])
        for answer, expected in [
            (txt, "matches this installation"),
            (txt.replace("k=rsa;", "h=sha1 : sha256; s=other : email; k=rsa;"), "matches this installation"),
            (txt.replace("k=rsa;", "s=*; k=rsa;"), "matches this installation"),
            (txt.replace("k=rsa;", "h=sha1; k=rsa;"), "SHA-256"),
            (txt.replace("k=rsa;", "s=other; k=rsa;"), "email service"),
            (txt.replace("v=DKIM1; k=rsa;", "k=rsa; v=DKIM1;"), "first tag"),
            ("alias.example.org.\n" + txt, "matches this installation"),
            ("", "no TXT record"), (txt + "\n" + txt, "multiple TXT records"),
            ('"v=DKIM1; p="', "empty public key"), ('"p=YWJj"', "differs"),
            ('"p=;p=YWJj"', "invalid DKIM tag list"), ('"p=%%%"', "invalid base64"),
        ]:
            with self.subTest(expected=expected):
                header = ";; ->>HEADER<<- opcode: QUERY, status: NOERROR, id: 1\n"
                records = [("alias.example.org. 60 IN CNAME " if not line.startswith('"') else
                            "mail._domainkey.example.org. 60 IN TXT ") + line for line in answer.splitlines()]
                result = subprocess.run([sys.executable, checker, "example.org"], capture_output=True,
                                        env=dict(env, ANSWER=header + "\n".join(records)))
                self.assertEqual(result.returncode == 0, expected.startswith("matches"))
                self.assertIn(expected.encode(), result.stdout + result.stderr)
                self.assertNotIn(private, result.stdout + result.stderr)

    def test_external_dkim_answer_belongs_to_the_requested_selector(self):
        checker = self.install / "check-dkim.py"
        shutil.copyfile(ROOT / "deploy/self-host/check-dkim.py", checker)
        configured = self.configure()
        self.assertEqual(configured.returncode, 0)
        record = configured.stdout.decode().splitlines()[-1].replace(" IN TXT ", " 300 IN TXT ", 1)
        owner = "mail._domainkey.example.org."
        alias = "key.provider.example."
        foreign = record.replace(owner, alias)
        header = ";; ->>HEADER<<- opcode: QUERY, status: NOERROR, id: 1"
        for records, expected in [
            ([record], True),
            ([foreign], False),
            ([f"{owner} 60 IN CNAME {alias.upper()}", foreign], True),
            ([f"{owner} 60 IN CNAME {alias}", f"{alias} 60 IN CNAME {owner}"], False),
            ([record, record], False),
            ([], False),
        ]:
            with self.subTest(records=len(records), expected=expected):
                result = subprocess.run([sys.executable, checker, "example.org", "--stdin"],
                                        input="\n".join([header, *records]), text=True, capture_output=True)
                self.assertEqual(result.returncode == 0, expected, result.stderr)

    def test_postgres_selection_keeps_its_password_private(self):
        image = "registry.example.test/mailrs-pg-core:stable"
        result = self.configure("--pg-core-image", image)
        self.assertEqual(result.returncode, 0)
        settings = dict(line.split("=", 1) for line in self.env.read_text().splitlines())
        self.assertEqual(settings["COMPOSE_FILE"], "compose.yml:compose.pg.yml")
        self.assertEqual(settings["MAILRS_PG_CORE_IMAGE"], image)
        password = settings["MAILRS_PG_PASSWORD"]
        self.assertRegex(password, r"^[a-f0-9]{64}$")
        self.assertNotIn(password.encode(), result.stdout + result.stderr)
        self.assertNotEqual(password, settings["MAILRS_CORE_API_SECRET"])

    def test_postgres_uses_the_release_in_the_kit(self):
        (self.install / "VERSION").write_text("3.0.0-rc.1\n")
        result = self.configure("--postgres")
        self.assertEqual(result.returncode, 0)
        self.assertIn(b"with PostgreSQL 18 mailbox storage", result.stdout)
        self.assertIn("MAILRS_PG_CORE_IMAGE=ghcr.io/goliajp/mailrs-pg-core:3.0.0-rc.1-pg\n",
                      self.env.read_text())

    def test_pinned_installation_requires_an_explicit_postgres_digest(self):
        app = "3.0.0@sha256:" + "a" * 64
        self.assertNotEqual(self.configure("--version", app, "--postgres").returncode, 0)
        self.assertFalse(self.key.exists())
        pg = "ghcr.io/goliajp/mailrs-pg-core:3.0.0-pg@sha256:" + "b" * 64
        self.assertEqual(self.configure("--version", app, "--pg-core-image", pg).returncode, 0)
        self.assertIn(f"MAILRS_PG_CORE_IMAGE={pg}\n", self.env.read_text())

    def test_image_list_pins_only_the_selected_services(self):
        image_list = self.install / "release.txt"
        app = "2.264.0@sha256:" + "a" * 64
        pg = "ghcr.io/goliajp/mailrs-pg-core:2.264.0-pg@sha256:" + "b" * 64
        image_list.write_text(f"{pg}\nghcr.io/goliajp/mailrs:{app}\n")
        for options in ([], ["--postgres"]):
            with self.subTest(options=options):
                self.assertEqual(self.configure("--release-images", str(image_list), *options).returncode, 0)
                settings = dict(line.split("=", 1) for line in self.env.read_text().splitlines())
                self.assertEqual(settings["MAILRS_VERSION"], app)
                self.assertEqual(settings.get("MAILRS_PG_CORE_IMAGE"), pg if options else None)
                self.env.unlink()

    def test_bundled_images_and_explicit_overrides(self):
        image_list = self.install / "release-images.txt"
        app = "2.264.0@sha256:" + "a" * 64
        pg = "ghcr.io/goliajp/mailrs-pg-core:2.264.0-pg@sha256:" + "b" * 64
        image_list.write_text(f"ghcr.io/goliajp/mailrs:{app}\n{pg}\n")
        custom = "registry.example.org/core:custom"
        for args, expected_app, expected_core in (([], app, None), (["--postgres"], app, pg),
                 (["--pg-core-image", custom], app, custom), (["--version", "local"], "local", None)):
            with self.subTest(args=args):
                result = self.configure(*args)
                self.assertEqual(result.returncode, 0)
                if not args or args == ["--postgres"]:
                    expected = b"postgres" if args else b"kevy"
                    self.assertIn(b"check-release.py --expect-backend " + expected + b" --check-configured-volumes", result.stdout)
                    self.assertIn(b"check-release.py --running --expect-backend " + expected, result.stdout)
                else:
                    self.assertNotIn(b"check-release.py --expect-backend", result.stdout)
                config = dict(line.split("=", 1) for line in self.env.read_text().splitlines())
                self.assertEqual(config["MAILRS_VERSION"], expected_app)
                self.assertEqual(config.get("MAILRS_PG_CORE_IMAGE"), expected_core)
                self.env.unlink()

    def test_broken_bundled_list_stops_before_key_creation(self):
        (self.install / "release-images.txt").write_text("incomplete\n")
        self.assertNotEqual(self.configure().returncode, 0)
        self.assertFalse(self.env.exists())
        self.assertFalse(self.key.parent.exists())

    def test_missing_target_of_bundled_image_list_does_not_fall_back_to_tags(self):
        bundled = self.install / "release-images.txt"
        bundled.symlink_to("missing-release-manifest")
        for options in ([], ["--postgres"]):
            result = self.configure(*options)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b"release-images.txt", result.stderr)
            self.assertFalse(self.env.exists())
            self.assertFalse(self.key.parent.exists())

    def test_incomplete_or_mismatched_image_lists_make_no_changes(self):
        image_list = self.install / "release.txt"
        app = "ghcr.io/goliajp/mailrs:2.264.0@sha256:" + "a" * 64
        pg = "ghcr.io/goliajp/mailrs-pg-core:2.264.0-pg@sha256:" + "b" * 64
        for lines in ([app], [app, app], [app, pg, pg], [app, pg[:-1]], [app, pg.replace("2.264", "2.263")],
                      [app.replace("goliajp", "example"), pg]):
            with self.subTest(lines=lines):
                image_list.write_text("\n".join(lines) + "\n")
                self.assertNotEqual(self.configure("--release-images", str(image_list)).returncode, 0)
                self.assertFalse(self.env.exists())
                self.assertFalse(self.key.parent.exists())

    def test_invalid_domain_or_tag_leaves_installation_unconfigured(self):
        for args in [("--domain", "example.org\nOTHER=x"),
                     ("--hostname", "https://mail.example.org"), ("--version", "invalid tag")]:
            with self.subTest(args=args):
                self.assertNotEqual(self.configure(*args).returncode, 0)
                self.assertFalse(self.env.exists())
                self.assertFalse(self.key.parent.exists())


if __name__ == "__main__":
    unittest.main()
