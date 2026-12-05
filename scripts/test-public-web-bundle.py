import contextlib
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading
import unittest


CHECK = Path(__file__).with_name("check-web-bundle.sh").resolve()


class QuietHandler(SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


class PublishedBundle(unittest.TestCase):
    def test_install_preserves_open_tabs_and_rejects_an_incomplete_build(self):
        with tempfile.TemporaryDirectory() as temporary:
            dist, public = (Path(temporary) / name for name in ("dist", "public"))
            for directory in (dist, public):
                (directory / "assets").mkdir(parents=True)
            (public / "index.html").write_text("old entry")
            (public / "assets/old.js").write_text("open tab")
            (dist / "index.html").write_text('<script type="module" src="/assets/app.js"></script>')
            (dist / "assets/app.js").write_text("new entry module")
            (dist / "sw.js").write_text("self.skipWaiting()")
            command = ["bash", str(CHECK.with_name("install-web-bundle.sh")), str(dist), str(public)]
            missing = subprocess.run(command, capture_output=True, text=True)
            self.assertNotEqual(missing.returncode, 0)
            self.assertIn("push-sw.js", missing.stderr)
            self.assertEqual((public / "index.html").read_text(), "old entry")
            self.assertFalse((public / "assets/app.js").exists())
            (dist / "push-sw.js").write_text("self.skipWaiting()")
            subprocess.run(command, check=True)
            for file in dist.rglob("*"):
                if file.is_file():
                    self.assertEqual(file.read_bytes(), (public / file.relative_to(dist)).read_bytes())
            self.assertEqual((public / "assets/old.js").read_text(), "open tab")

    def test_every_published_file_must_match_the_build(self):
        with tempfile.TemporaryDirectory() as temporary:
            dist = Path(temporary) / "dist"
            assets = dist / "assets"
            assets.mkdir(parents=True)
            (dist / "index.html").write_text('<script type="module" src="/assets/app.js"></script>')
            (assets / "app.js").write_text("import('./settings.js')")
            (assets / "settings.js").write_text("export default 1")
            (assets / "app.css").write_text("body { color: black }")
            for worker in ("sw.js", "push-sw.js"):
                (dist / worker).write_text("self.skipWaiting()")
            (dist / "docs.html").write_text("<title>API Reference</title>")
            (dist / "openapi.json").write_text('{"openapi":"3.1.0"}')
            (dist / "manifest.json").write_text('{"name":"Mailrs"}')
            public = Path(temporary) / "public"
            shutil.copytree(dist, public)
            handler = partial(QuietHandler, directory=str(public))
            with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
                thread = threading.Thread(target=server.serve_forever)
                thread.start()
                with contextlib.ExitStack() as cleanup:
                    cleanup.callback(thread.join)
                    cleanup.callback(server.shutdown)
                    for filename, replacement in [(None, None), ("assets/settings.js", "old"),
                                                  ("assets/settings.js", None), ("assets/app.css", "old"),
                                                  ("sw.js", "stale worker"), ("push-sw.js", None),
                                                  ("docs.html", "old docs"), ("openapi.json", "old schema"),
                                                  ("manifest.json", None)]:
                        with self.subTest(filename=filename, replacement=replacement):
                            if filename:
                                served = public / filename
                                if replacement is None:
                                    served.unlink()
                                else:
                                    served.write_text(replacement)
                            result = subprocess.run(
                                ["bash", str(CHECK), str(dist), "--public-url",
                                 f"http://127.0.0.1:{server.server_port}"],
                                capture_output=True, text=True)
                            if filename:
                                self.assertNotEqual(result.returncode, 0)
                                self.assertIn("/" + filename, result.stderr)
                                shutil.copyfile(dist / filename, served)
                            else:
                                self.assertEqual(result.returncode, 0, result.stderr)


if __name__ == "__main__":
    unittest.main()
