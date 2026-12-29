"""公開する版の選択、署名、展開前の入力検査を確認する。"""

import io
import json
import re
from pathlib import Path
import sys
import tarfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mirror


class MirrorTests(unittest.TestCase):
    def test_localized_readmes(self):
        current = json.loads(Path("cli/package.json").read_bytes())["version"]
        pages = mirror.readme_updates(current, "99.98.97")
        self.assertGreater(len(pages), 1)
        for path, updated in pages.items():
            with self.subTest(path=path):
                self.assertEqual(updated.count("99.98.97"), 4)
                self.assertEqual(updated.replace("99.98.97", current), path.read_text())
                nav = re.findall(r"\]\(([^)]+)\)", updated.splitlines()[2])
                targets = {(path.parent / link).resolve() for link in nav}
                self.assertEqual(targets, {p.resolve() for p in pages if p != path})

    def test_release_order(self):
        metadata = {"dist-tags": {"latest": "1.1.10"}, "versions": {
            "1.1.10": {}, "1.1.9": {}, "1.1.8": {"deprecated": "withdrawn"},
            "1.1.7": {}, "1.1.10-beta.1": {}, "2.0.0": {},
        }}
        self.assertEqual(mirror.pending("1.1.7", metadata), ["1.1.9", "1.1.10"])
        self.assertEqual(mirror.pending("1.1.10", metadata), [])
        with self.assertRaises(ValueError):
            mirror.pending("2.0.0", metadata)

    def test_requires_stable_latest(self):
        for candidate in ["1.2.3-beta.1", "01.2.3", "1.2.3\n", "1.2", "1.2.3+abc"]:
            with self.assertRaises(ValueError):
                mirror.version(candidate)

    def test_untrusted_key(self):
        with self.assertRaisesRegex(ValueError, "signature"):
            mirror.verify_signature("cli", "1.2.3", {"integrity": "sha512-test",
                                    "signatures": [{"keyid": "unknown"}]})

    def test_wrong_digest(self):
        meta = {"versions": {"1.2.3": {"dist": {
            "tarball": mirror.REGISTRY + "cli/-/cli-1.2.3.tgz", "integrity": "sha512-other"}}}}
        with patch.object(mirror, "verify_signature"), patch.object(mirror, "fetch", return_value=b"x"):
            with self.assertRaisesRegex(ValueError, "SHA-512"):
                mirror.package("cli", "1.2.3", meta)

    def test_file_policy(self):
        def archive(paths, kind=tarfile.REGTYPE, body=b"text"):
            data = io.BytesIO()
            with tarfile.open(fileobj=data, mode="w:gz") as tar:
                for path in paths:
                    entry = tarfile.TarInfo("package/" + path)
                    entry.type = kind
                    entry.size = len(body)
                    tar.addfile(entry, io.BytesIO(body))
            return data.getvalue()

        path = "crates/ruvo-cli/src/main.rs"
        self.assertEqual(mirror.read_files("source", archive([path])), {path: b"text"})
        for args in [([".env"],), (["../README.md"],), ([".github/workflows/test.yml"],),
                     (["crates/ruvo-cli/.git/config.rs"],), ([path, path],),
                     ([path], tarfile.SYMTYPE), ([path], tarfile.LNKTYPE),
                     ([path], tarfile.REGTYPE, b"text\x00")]:
            with self.assertRaises(ValueError):
                mirror.read_files("source", archive(*args))


if __name__ == "__main__":
    unittest.main()
