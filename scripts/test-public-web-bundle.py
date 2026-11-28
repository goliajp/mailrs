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
    def test_lazy_chunk_and_stylesheet_must_match_the_build(self):
        with tempfile.TemporaryDirectory() as temporary:
            dist = Path(temporary) / "dist"
            assets = dist / "assets"
            assets.mkdir(parents=True)
            (dist / "index.html").write_text('<script type="module" src="/assets/app.js"></script>')
            (assets / "app.js").write_text("import('./settings.js')")
            (assets / "settings.js").write_text("export default 1")
            (assets / "app.css").write_text("body { color: black }")
            public = Path(temporary) / "public"
            shutil.copytree(dist, public)
            handler = partial(QuietHandler, directory=str(public))
            with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
                thread = threading.Thread(target=server.serve_forever)
                thread.start()
                with contextlib.ExitStack() as cleanup:
                    cleanup.callback(thread.join)
                    cleanup.callback(server.shutdown)
                    for filename, replacement in [(None, None), ("settings.js", "old"),
                                                  ("settings.js", None), ("app.css", "old")]:
                        with self.subTest(filename=filename, replacement=replacement):
                            if filename:
                                served = public / "assets" / filename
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
                                self.assertIn("/assets/" + filename, result.stderr)
                                shutil.copyfile(assets / filename, served)
                            else:
                                self.assertEqual(result.returncode, 0, result.stderr)


if __name__ == "__main__":
    unittest.main()
