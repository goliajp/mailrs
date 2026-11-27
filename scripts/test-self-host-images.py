"""Exercise platform selection across Docker image stores."""

from pathlib import Path
import runpy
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


if __name__ == "__main__":
    unittest.main()
