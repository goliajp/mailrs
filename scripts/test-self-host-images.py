"""Exercise platform selection across Docker image stores."""

from pathlib import Path
import runpy
import subprocess
import tempfile
import unittest


tool = runpy.run_path(str(Path(__file__).resolve().parents[1] / "deploy/self-host/volume-backup.py"))


class RecoveryImageTests(unittest.TestCase):
    paths = [(["index", "arm-manifest", "arm-config"], "linux/arm64"),
             (["index", "amd-manifest", "amd-config"], "linux/amd64")]

    def select(self, image, selected):
        container = {"Image": image, "ImageManifestDescriptor": {"digest": selected}}
        return tool["archived_identity"]("core", container, self.paths)

    def test_index_uses_installed_platform(self):
        self.assertEqual(self.select("index", "amd-manifest")["ids"], self.paths[1][0])

    def test_classic_store_reencodes_manifest_but_preserves_config(self):
        self.assertEqual(self.select("arm-config", "original-manifest")["platform"], "linux/arm64")

    def test_ambiguous_or_missing_platform_refused(self):
        for selected in (None, "unknown"):
            with self.subTest(selected=selected), self.assertRaisesRegex(ValueError, "one archived platform"):
                self.select("index", selected)


class RecoverySigningTests(unittest.TestCase):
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


if __name__ == "__main__":
    unittest.main()
