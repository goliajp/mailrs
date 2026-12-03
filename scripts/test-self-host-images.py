"""Exercise platform selection across Docker image stores."""

import hashlib
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import Mock, patch


install = Path(__file__).resolve().parents[1] / "deploy/self-host"
with patch.object(sys, "path", [str(install), *sys.path]):
    tool = runpy.run_path(str(install / "volume-backup.py"))


class RecoveryImageTests(unittest.TestCase):
    def test_restored_management_uses_the_verified_core_and_always_stops_storage(self):
        invalidate = tool["invalidate_restored_management"]
        label = "io.mailrs.management.after-restore"
        state = {"Id": "restored-kevy", "State": {"Status": "running", "Health": {"Status": "healthy"}}}
        for labels, failure in [({}, None), ({label: "2"}, ValueError), ({label: "1"}, None),
                                ({label: "1"}, subprocess.CalledProcessError)]:
            with self.subTest(labels=labels, failure=failure):
                run = Mock()
                if failure is subprocess.CalledProcessError:
                    run.side_effect = [None, subprocess.CalledProcessError(1, "after-restore"), None]
                with patch.dict(invalidate.__globals__, output=Mock(return_value=json.dumps(labels)),
                                service_container=Mock(return_value=state)), patch.object(subprocess, "run", run):
                    if failure:
                        with self.assertRaises(failure):
                            invalidate("sha256:verified")
                    else:
                        invalidate("sha256:verified")
                if labels.get(label) != "1":
                    run.assert_not_called()
                    continue
                start, hook, stop = [call.args[0] for call in run.call_args_list]
                self.assertEqual(start, ["docker", "compose", "start", "kevy"])
                self.assertEqual(hook[-2:], ["sha256:verified", "after-restore"])
                self.assertIn("container:restored-kevy", hook)
                self.assertEqual(stop, ["docker", "compose", "stop", "kevy"])

    def test_recovery_accepts_the_installed_spelling_of_international_domains(self):
        from tarfile import open as open_tar

        unicode_name = "bücher.example"
        ascii_name = "xn--bcher-kva.example"
        images = dict.fromkeys(("core", "kevy"), "sha256:" + "1" * 64)
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            checksums = {}
            for store in ("mailbox", "shared"):
                archive = directory / f"{store}.tar"
                with open_tar(archive, "w"):
                    pass
                checksums[store] = hashlib.sha256(archive.read_bytes()).hexdigest()
            for recorded, requested in [(ascii_name, unicode_name), (unicode_name, ascii_name.upper() + ".")]:
                manifest = {"format": 1, "images": images, "sha256": checksums,
                            "source": {"project": "mailrs", "domains": [recorded]}}
                (directory / "manifest.json").write_text(json.dumps(manifest))
                with self.subTest(recorded=recorded):
                    tool["verify"](directory, requested)
                    tool["check_target"](manifest, images, [requested])
                    with self.assertRaisesRegex(ValueError, "expected domain"):
                        with patch.dict(tool["verify"].__globals__, digest=Mock(side_effect=AssertionError("read archive"))):
                            tool["verify"](directory, "another.example")
                    with self.assertRaisesRegex(ValueError, "differ from the backup"):
                        tool["check_target"](manifest, images, ["another.example"])

    def test_expected_project_distinguishes_backups_of_the_same_domain(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            images = dict.fromkeys(("core", "kevy"), "sha256:" + "1" * 64)
            sums = {}
            for name in ("mailbox", "shared"):
                (directory / f"{name}.tar").write_bytes(name.encode())
                sums[name] = hashlib.sha256(name.encode()).hexdigest()
            manifest = {"format": 1, "images": images, "sha256": sums,
                        "source": {"project": "mail-production", "domains": ["example.org"]}}
            path = directory / "manifest.json"
            path.write_text(json.dumps(manifest))
            tool["verify"](directory, "example.org", expected_project="mail-production")
            with self.assertRaisesRegex(ValueError, "differs from expected project"):
                tool["verify"](directory, "example.org", expected_project="mail-rehearsal")
            del manifest["source"]
            path.write_text(json.dumps(manifest))
            tool["verify"](directory)
            with self.assertRaisesRegex(ValueError, "does not record the source Compose project"):
                tool["verify"](directory, expected_project="mail-production")

    def test_directory_bind_links_resolve_in_the_container(self):
        with tempfile.TemporaryDirectory() as directory:
            host = Path(directory)
            certs = host / "certs"
            archive = host / "archive"
            certs.mkdir()
            archive.mkdir()
            actual = archive / "chain.pem"
            actual.write_text("test certificate")
            (certs / "current").symlink_to("../archive")
            (certs / "absolute.pem").symlink_to("/archive/chain.pem")
            mounts = [{"type": "bind", "source": str(certs), "target": "/certs"}]
            def resolve(path):
                return tool["bound_file"]({"volumes": mounts}, path)
            with self.assertRaisesRegex(ValueError, "missing installation file"):
                resolve("/certs/current/chain.pem")
            mounts.append({"type": "bind", "source": str(archive), "target": "/archive"})
            self.assertEqual(resolve("/certs/current/chain.pem"), actual)
            self.assertEqual(resolve("/certs/absolute.pem"), actual)
            (certs / "loop").symlink_to("loop")
            with self.assertRaisesRegex(ValueError, "symbolic links"):
                resolve("/certs/loop")
            mounts.append({"type": "volume", "target": "/archive/chain.pem"})
            with self.assertRaisesRegex(ValueError, "missing installation file"):
                resolve("/certs/absolute.pem")

    paths = [(["index", "arm-manifest", "arm-config"], "linux/arm64"),
             (["index", "amd-manifest", "amd-config"], "linux/amd64")]

    def select(self, image, selected):
        container = {"Image": image, "ImageManifestDescriptor": {"digest": selected}}
        return tool["archived_identity"]("core", container, self.paths)

    def test_only_archive_extraction_attaches_input_to_docker(self):
        with patch("subprocess.run") as run, tempfile.TemporaryFile() as archive:
            for command, streams, expected in [
                ("find", {"stdout": subprocess.PIPE}, subprocess.DEVNULL),
                ("tar", {"stdout": archive}, subprocess.DEVNULL),
                ("tar", {"stdin": archive}, archive),
            ]:
                with self.subTest(command=command, streams=list(streams)):
                    tool["run_in_volume"]("image", "volume", "stdin" in streams, command, **streams)
                    self.assertEqual("-i" in run.call_args.args[0], "stdin" in streams)
                    self.assertEqual(run.call_args.kwargs["stdin"], expected)

    def test_volume_helper_uses_archived_core_platform_when_available(self):
        for platform in (None, "linux/arm64"):
            with self.subTest(platform=platform), patch("subprocess.run") as run:
                tool["run_in_volume"]("core-image", "mailbox", False, "find", "/volume", platform=platform)
                argv = run.call_args.args[0]
                if platform:
                    self.assertEqual(argv[argv.index("--platform") + 1], platform)
                else:
                    self.assertNotIn("--platform", argv)

    def test_preflight_detects_a_platform_override_on_any_service(self):
        manifest = {"offline_images": {"core": {"platform": "linux/amd64"}, "web": {"platform": "linux/arm64"}}}
        services = {"core": {"platform": "linux/amd64"}, "web": {"platform": "linux/arm64/v8"}}
        check = tool["check_recovery_platforms"]
        check(services, manifest)
        services["web"]["platform"] = "linux/amd64"
        with self.assertRaisesRegex(ValueError, "web selects linux/amd64 but the backup contains linux/arm64"):
            check(services, manifest)
        check(services, {})
        del services["web"]["platform"]
        with patch.dict("os.environ", {"DOCKER_DEFAULT_PLATFORM": "linux/amd64"}):
            with self.assertRaisesRegex(ValueError, "web selects linux/amd64"):
                check(services, manifest)

    def test_preflight_reports_when_docker_cannot_execute_the_core(self):
        failed = subprocess.CompletedProcess([], 126, stderr="exec format error")
        with patch("subprocess.run", return_value=failed) as run:
            with self.assertRaisesRegex(ValueError, "linux/amd64.*exec format error"):
                tool["check_core_runtime"]("saved-image", "linux/amd64")
            self.assertIn("--network=none", run.call_args.args[0])
            self.assertNotIn("--mount", run.call_args.args[0])

    def test_index_uses_installed_platform(self):
        self.assertEqual(self.select("index", "amd-manifest")["ids"], self.paths[1][0])

    def test_classic_store_reencodes_manifest_but_preserves_config(self):
        self.assertEqual(self.select("arm-config", "original-manifest")["platform"], "linux/arm64")

    def test_ambiguous_or_missing_platform_refused(self):
        for selected in (None, "unknown"):
            with self.subTest(selected=selected), self.assertRaisesRegex(ValueError, "one archived platform"):
                self.select("index", selected)

    def test_backup_refuses_damaged_offline_images_before_copying_volumes(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            archive = root / "images"
            archive.mkdir()
            source = "sha256:" + "a" * 64
            image = archive / tool["image_filename"](source)
            image.write_bytes(b"original image")
            identity = {"source": source, "ids": [source], "platform": "linux/amd64"}
            mapping = archive / "image-identities.json"
            mapping.write_text(json.dumps({"core": identity, "web": identity}))
            (archive / "SHA256SUMS").write_text("".join(f"{tool['digest'](p)}  {p.name}\n" for p in (image, mapping)))
            self.assertEqual(tool["verify_image_archive"](archive)[1], [image])
            destination = root / "data-backup"
            backup = tool["backup"]
            args = (destination, {}, {"core": source, "web": source}, {}, {}, archive)
            image.write_bytes(b"damaged image")
            with self.assertRaisesRegex(ValueError, "checksum mismatch for " + image.name):
                backup(*args, subpaths={})
            self.assertFalse(destination.exists())
            image.unlink()
            with self.assertRaises(FileNotFoundError) as missing:
                backup(*args, subpaths={})
            self.assertEqual(Path(missing.exception.filename), image)
            self.assertFalse(destination.exists())

    def test_off_host_verify_pairs_the_data_with_the_transferred_platform_images(self):
        with tempfile.TemporaryDirectory() as name:
            data = Path(name)
            images = data / "images"
            images.mkdir()
            source = "sha256:" + "a" * 64
            identity = {"source": source, "ids": [source, "sha256:" + "b" * 64], "platform": "linux/amd64"}
            roles = ("core", "kevy", *tool["APPLICATION_SERVICES"])
            identities = {role: identity.copy() for role in roles}
            source_archive = images / tool["image_filename"](source)
            source_archive.write_bytes(b"fixture image")
            for volume in ("mailbox", "shared"):
                (data / f"{volume}.tar").write_bytes(b"fixture volume")
            manifest = {"format": 3, "backend": "kevy", "images": dict.fromkeys(roles, source),
                        "offline_images": identities,
                        "sha256": {n: tool["digest"](data / f"{n}.tar") for n in ("mailbox", "shared")}}
            (data / "manifest.json").write_text(json.dumps(manifest))

            def save_mapping():
                mapping = images / "image-identities.json"
                mapping.write_text(json.dumps(identities))
                (images / "SHA256SUMS").write_text("".join(
                    f"{tool['digest'](p)}  {p.name}\n" for p in (source_archive, mapping)))

            command = [sys.executable, tool["__file__"], "verify", str(data), "--images", str(images)]
            save_mapping()
            result = subprocess.run(command, text=True, capture_output=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("service identities verified", result.stdout)
            for change in ({"platform": "linux/arm64"}, {"ids": [source, "sha256:" + "c" * 64]}):
                identities["web"] = {**identity, **change}
                save_mapping()
                result = subprocess.run(command, text=True, capture_output=True)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("web archived platform image differs", result.stderr)
            identities["web"] = identity
            save_mapping()
            source_archive.write_bytes(b"incomplete transfer")
            result = subprocess.run(command, text=True, capture_output=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("checksum mismatch", result.stderr)

    def test_load_from_read_only_archive_and_keep_default_location(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            archive = root / "archive"
            archive.mkdir()
            source = "sha256:" + "a" * 64
            platform = "linux/amd64"
            image = archive / tool["image_filename"](source)
            image.write_bytes(b"saved image")
            mapping = archive / "image-identities.json"
            mapping.write_text(json.dumps({"core": {"source": source, "ids": [source], "platform": platform}}))
            checksums = archive / "SHA256SUMS"
            checksums.write_text("".join(f"{tool['digest'](p)}  {p.name}\n" for p in [image, mapping]))
            original = {p.name: p.read_bytes() for p in archive.iterdir()}
            expected = {"services": {"core": {"image": source, "platform": platform}}}
            inspected = subprocess.CompletedProcess([], 0, stdout=f"{source} {platform}\n")
            with patch.object(subprocess, "run", return_value=inspected):
                archive.chmod(0o555)
                try:
                    tool["load_images"](archive, root)
                    self.assertEqual(json.loads((root / "compose.images.json").read_text()), expected)
                    self.assertEqual({p.name: p.read_bytes() for p in archive.iterdir()}, original)
                finally:
                    archive.chmod(0o755)
                tool["load_images"](archive)
                self.assertEqual(json.loads((archive / "compose.images.json").read_text()), expected)


class RecoveryVolumeTests(unittest.TestCase):
    def test_unresponsive_container_state_stops_backup_before_copying_data(self):
        for responses in ([subprocess.TimeoutExpired("docker compose ps", 30)],
                          ["container-id", subprocess.TimeoutExpired("docker inspect", 30)]):
            with self.subTest(calls=len(responses)), tempfile.TemporaryDirectory() as name:
                destination = Path(name) / "backup"
                with patch("sys.argv", ["volume-backup.py", "backup", str(destination)]), \
                     patch("os.umask"), patch("subprocess.check_output", side_effect=responses) as query:
                    with self.assertRaisesRegex(ValueError, "core container state within 30 seconds"):
                        tool["main"]()
                self.assertFalse(destination.exists())
                self.assertTrue(all(call.kwargs["timeout"] == 30 for call in query.call_args_list))

    def test_backup_and_restore_inspect_actual_container_mounts(self):
        stores = tool["stores"]
        def container(volume):
            return {"Config": {"Env": [], "Labels": {"com.docker.compose.project": "demo"}},
                    "Image": "test", "State": {"Status": "created"},
                    "Mounts": [{"Type": "volume", "Destination": "/data", "Name": volume, "RW": True}]}

        containers = {role: container("mailbox") for role in ("core", "receiver", "sender", "web")}
        containers.update(kevy=container("shared"), fetch=container("unused"))
        with patch.dict(stores.__globals__, service_container=containers.__getitem__, output=lambda *args: ""):
            for restoring in (False, True):
                self.assertEqual(stores(restoring)[0]["mailbox"], "mailbox")
                for role in ("core", "receiver", "sender", "web", "kevy"):
                    nested = {"Type": "bind", "Destination": "/data/mail"}
                    with patch.dict(containers[role], Mounts=[*containers[role]["Mounts"], nested]):
                        with self.assertRaisesRegex(ValueError, f"{role}: mount at /data/mail"):
                            stores(restoring)
                with patch.dict(containers["web"], HostConfig={"Tmpfs": {"/data/uploads": "rw"}}):
                    with self.assertRaisesRegex(ValueError, "web: mount at /data/uploads"):
                        stores(restoring)

                with patch.dict(containers, web=container("other")), self.assertRaisesRegex(ValueError, "web must mount"):
                    stores(restoring)

            options = {"Mounts": [{"Target": "/data", "VolumeOptions": {"Subpath": "mail/current"}}]}
            with patch.dict(containers["web"], HostConfig=options):
                for restoring in (False, True):
                    with self.assertRaisesRegex(ValueError, "web must mount the same mailbox subpath"):
                        stores(restoring)

            for role in ("core", "kevy", "receiver", "web", "sender"):
                with self.subTest(role=role), patch.dict(containers[role]["Mounts"][0], RW=False):
                    stores(False)
                    with self.assertRaisesRegex(ValueError, f"{role} needs a writable volume"):
                        stores(True)

    def test_recovery_matches_each_recorded_store_subpath(self):
        check = tool["check_restore_subpaths"]
        paths = {"mailbox": "mailboxes", "shared": ".", "postgres": "db/pg"}
        manifest = {"format": 5, "volume_subpaths": paths}
        check(manifest, paths)
        for store in paths:
            with self.subTest(store=store), self.assertRaisesRegex(ValueError, store + " backup uses volume subpath"):
                check(manifest, {**paths, store: "changed"})
        check({"format": 4}, paths)

    def test_preflight_uses_the_resolved_volume_names(self):
        volumes = {key: {"name": key} for key in ("mailbox", "shared", "pg")}
        volumes["alias"] = {"name": "mailbox"}

        def mount(source, target="/data"):
            return {"type": "volume", "source": source, "target": target}

        services = {role: {"volumes": [mount("mailbox")]} for role in ("core", "receiver", "sender", "web")}
        services["sender"]["volumes"] = [mount("alias")]
        services["kevy"] = {"volumes": [mount("shared")]}
        services["postgres"] = {"volumes": [mount("pg", "/var/lib/postgresql")]}
        config = {"volumes": volumes, "services": services}
        check = tool["data_volumes"]
        check(config, False)
        check(config, True)
        for override in [
            {"volumes": [*services["postgres"]["volumes"], mount("nested", "/var/lib/postgresql/18")]},
            {"tmpfs": ["/var/lib/postgresql/18:rw"]},
            {"configs": [{"source": "config", "target": "/var/lib/postgresql/custom.conf"}]},
        ]:
            with patch.dict(services["postgres"], override), self.assertRaisesRegex(ValueError, "hides part"):
                check(config, True)
        with patch.dict(services["postgres"], tmpfs=["/var/lib/postgresql-temp"]):
            check(config, True)
        for role, replacement, error in (
            ("postgres", mount("alias", "/var/lib/postgresql"), "separate volume"),
            ("kevy", mount("alias"), "separate volume"),
            ("web", mount("shared"), "web must mount"),
            ("web", dict(mount("mailbox"), volume={"subpath": "different"}), "web must mount"),
            ("postgres", dict(mount("pg", "/var/lib/postgresql"), read_only=True), "writable volume"),
            ("receiver", {"type": "bind", "target": "/data", "source": "/srv/mail"}, "named volume"),
            ("core", {"type": "volume", "target": "/data"}, "named volume"),
        ):
            with self.subTest(service=role), patch.dict(services, {role: {"volumes": [replacement]}}):
                with self.assertRaisesRegex(ValueError, error):
                    check(config, True)


class RecoveryCertificateTests(unittest.TestCase):
    def test_preflight_checks_certificate_dates_and_public_hostname(self):
        with tempfile.TemporaryDirectory() as name:
            cert = Path(name) / "cert.pem"
            key = Path(name) / "key.pem"
            subprocess.run(["openssl", "req", "-new", "-x509", "-newkey", "rsa:2048",
                            "-nodes", "-subj", "/CN=other.invalid", "-days", "2",
                            "-addext", "subjectAltName=DNS:*.example.org",
                            "-keyout", key, "-out", cert], check=True, capture_output=True)
            check = tool["check_mail_certificate"]
            check("core", cert, "mail.example.org", key)
            for hostname in ("other.invalid", "example.org", "deep.mail.example.org"):
                with self.subTest(hostname=hostname), self.assertRaisesRegex(ValueError, "cannot be verified"):
                    check("core", cert, hostname, key)
            encrypted = Path(name) / "encrypted.pem"
            subprocess.run(["openssl", "pkey", "-in", key, "-aes-256-cbc",
                            "-passout", "pass:", "-out", encrypted], check=True, capture_output=True)
            with self.assertRaisesRegex(ValueError, "unencrypted TLS private key"):
                check("core", cert, "mail.example.org", encrypted)
            cn_only = Path(name) / "cn.pem"
            subprocess.run(["openssl", "req", "-x509", "-new", "-key", key,
                            "-subj", "/CN=mail.example.org", "-days", "2", "-out", cn_only],
                           check=True, capture_output=True)
            with self.assertRaisesRegex(ValueError, "missing DNS subjectAltName"):
                check("core", cn_only, "mail.example.org", key)
            now = time.time()
            for days, error in ((-1, "not yet valid"), (3, "expired")):
                with self.subTest(days=days), patch.object(time, "time", return_value=now + days * 86400):
                    with self.assertRaisesRegex(ValueError, f"receiver TLS certificate .*{error}"):
                        check("receiver", cert, "mail.example.org", key)


class RecoverySigningTests(unittest.TestCase):
    def test_a_legacy_key_can_be_fingerprinted_but_cannot_be_selected_for_rotation(self):
        pem = subprocess.check_output(["openssl", "genpkey", "-algorithm", "RSA",
                                       "-pkeyopt", "rsa_keygen_bits:1024"], stderr=subprocess.PIPE)
        env = {"MAILRS_DKIM_PRIVATE_KEY_PEM": pem.decode("ascii")}
        digest = tool["signing_key_digest"]
        self.assertRegex(digest({}, env), r"^[0-9a-f]{64}$")
        with self.assertRaisesRegex(ValueError, "this key has 1024 bits"):
            digest({}, env, for_rotation=True)

    def test_backup_uses_the_same_key_source_as_the_sender(self):
        with tempfile.TemporaryDirectory() as name:
            directory = Path(name)
            key = directory / "mail.key"
            subprocess.run(["openssl", "genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048",
                            "-out", key], check=True, capture_output=True)
            service = {"volumes": [{"source": name, "target": "/dkim", "type": "bind"}]}
            digest = tool["signing_key_digest"]
            inline = "MAILRS_DKIM_PRIVATE_KEY_PEM"
            alternate = "MAILRS_DKIM_PRIVATE_KEY_PEM_FILE"
            primary = "MAILRS_DKIM_PRIVATE_KEY"
            expected = digest(service, {inline: key.read_text()})
            self.assertEqual(digest(service, {alternate: "/dkim/mail.key", inline: "invalid"}), expected)
            self.assertEqual(digest(service, {primary: "/dkim/mail.key", alternate: "/missing"}), expected)
            with self.assertRaisesRegex(ValueError, "missing installation file"):
                digest(service, {primary: "/missing", inline: key.read_text()})
            der = subprocess.check_output(["openssl", "pkey", "-in", key, "-outform", "DER"])
            key.write_bytes(der)
            with self.assertRaisesRegex(ValueError, "unencrypted RSA private key in PEM format"):
                digest(service, {primary: "/dkim/mail.key"})


if __name__ == "__main__":
    unittest.main()
