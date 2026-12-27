"""Checks that the browser page and Quill agree; no browser or compiler needed."""

import json
from pathlib import Path
import re
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import package

WEB = Path(__file__).resolve().parent.parent / "web"


class WebTests(unittest.TestCase):
    def test_the_page_answers_every_call(self):
        # A call the page lacks stops the whole program from starting.
        host = (WEB / "crates/host/src/lib.rs").read_text()
        calls = re.findall(r"^        pub fn (\w+)\(", host.split("extern \"C\" {", 1)[1].split("\n    }", 1)[0], re.M)
        self.assertGreater(len(calls), 20)
        page = (WEB / "shell/quill.js").read_text()
        # The calls that wait are written twice, for browsers that cannot wait.
        page = page[page.index("function imports("):page.index("function showPdf(")]
        for call in calls:
            with self.subTest(call=call):
                self.assertRegex(page, rf"(?m)^\s+{call}(\(|:)")

    def test_events_have_the_same_numbers_on_both_sides(self):
        rust = (WEB / "crates/winit/src/runner.rs").read_text()
        page = (WEB / "shell/input.js").read_text()
        page = page.split("KIND = {", 1)[1].split("}", 1)[0]
        kinds = dict(re.findall(r"pub const (\w+): u32 = (\d+);", rust))
        self.assertGreater(len(kinds), 10)
        self.assertEqual(kinds, dict(re.findall(r"(\w+): (\d+)", page)))

    def test_the_package_holds_every_file_it_names(self):
        with tempfile.TemporaryDirectory(prefix="quill web test ") as tmp, \
                patch.object(package, "web_notices", lambda path: path.write_text("notices")):
            wasm = Path(tmp) / "quill.wasm"
            wasm.write_bytes(b"program")
            site, archive = Path(tmp) / "dist/web", Path(tmp) / "dist/web.zip"
            site.mkdir(parents=True)
            (site / "left-over.txt").write_text("from the last build")
            package.web_package(wasm, site, archive)
            files = json.loads((site / "files.json").read_text())["files"]
            self.assertTrue(any(served.startswith("fonts/") for served, _ in files))
            with zipfile.ZipFile(archive) as bundle:
                packed = set(bundle.namelist())
            for name in ["index.html", "quill.js", "quill.wasm", *(served for served, _ in files)]:
                self.assertTrue((site / name).is_file(), name)
                self.assertIn(name, packed)
            self.assertFalse((site / "left-over.txt").exists())
            self.assertEqual(sorted(p.name for p in site.parent.iterdir()), ["web", "web.zip"])


if __name__ == "__main__":
    unittest.main()
