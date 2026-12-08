"""Tests for tools/check_support.py: python tools/check_support_test.py"""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

TOOLS = Path(__file__).resolve().parent
if str(TOOLS) not in sys.path:
    sys.path.insert(0, str(TOOLS))
import check_support


class MaskRust(unittest.TestCase):
    def test_comments_strings_raw_strings_and_chars_preserve_length_and_newlines(self):
        cases = [
            'let a = "Box::leak(x)"; // Box::leak\n/* outer /* inner */ Box::leak */ let b = r#"q\nline"#; let c = \'"\';\n',
            'const Q: &CStr = cr#"""#;\nconst B: &[u8] = br"#[allow(x)]";\n',
            "fn f<'a>(x: &'a str) -> char { '\\'' }\n",
            'let s = b"escaped \\" quote"; let t = c"nul";\n',
            'let cont = "line1 \\\n    line2";\n#[allow(dead_code)]\nfn f() {}\n',
            'let weird = 0r"not raw"; let id = foo_r"also not raw";\n',
        ]
        for text in cases:
            with self.subTest(text=text):
                code = check_support.mask_rust(text)
                self.assertEqual(len(code), len(text))
                self.assertEqual(code.count("\n"), text.count("\n"))
        self.assertEqual(check_support.mask_rust("fn f<'a>(x: &'a str) {}"), "fn f<'a>(x: &'a str) {}")
        self.assertNotIn("leak", check_support.mask_rust(cases[0]))
        self.assertNotIn("allow", check_support.mask_rust(cases[1]))
        self.assertIn("#[allow(dead_code)]", check_support.mask_rust(cases[4]))
        self.assertIn("let weird = 0r\"", check_support.mask_rust(cases[5]))


class BatchAndSnapshot(unittest.TestCase):
    def test_parse_name_status_entries_handles_renames_copies_and_modifications(self):
        raw = "M\0a.rs\0A\0b.rs\0R095\0old.rs\0new.rs\0C100\0src.rs\0dst.rs\0D\0gone.rs\0"
        self.assertEqual(
            check_support.parse_name_status_entries(raw),
            [
                ("M", "a.rs", "a.rs"),
                ("A", "b.rs", "b.rs"),
                ("R095", "old.rs", "new.rs"),
                ("C100", "src.rs", "dst.rs"),
                ("D", "gone.rs", "gone.rs"),
            ],
        )

    def test_git_cat_batch_reads_existing_and_missing_blobs(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            git = lambda *a: subprocess.run(["git", *a], cwd=root, check=True, capture_output=True)
            git("init", "-q", "-b", "main")
            (root / "a.txt").write_bytes(b"alpha\n")
            (root / "b.txt").write_bytes(b"beta\nline2")
            git("add", "-A")
            git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init")
            blobs = check_support.git_cat_batch(root, ["HEAD:a.txt", "HEAD:missing.txt", "HEAD:b.txt"])
            self.assertEqual(blobs, {"HEAD:a.txt": b"alpha\n", "HEAD:missing.txt": None, "HEAD:b.txt": b"beta\nline2"})

    def test_check_cache_roundtrips_and_respects_disable_env(self):
        with tempfile.TemporaryDirectory() as folder:
            cache_file = Path(folder) / "cache.sqlite3"
            d1 = check_support.content_digest(b"first")
            d2 = check_support.content_digest(b"second")
            with patch.dict(os.environ, {check_support.CACHE_ENV: str(cache_file)}):
                with check_support.CheckCache(Path(folder)) as store:
                    store.put_many("ns1", {d1: [1, 2], d2: {"k": "v"}})
                with check_support.CheckCache(Path(folder)) as store:
                    self.assertEqual(store.get_many("ns1", [d1, d2]), {d1: [1, 2], d2: {"k": "v"}})
                    self.assertEqual(store.get_many("ns2", [d1]), {})
            with patch.dict(os.environ, {check_support.CACHE_ENV: "off"}):
                with check_support.CheckCache(Path(folder)) as store:
                    self.assertIsNone(store.db)
                    self.assertEqual(store.get_many("ns1", [d1]), {})

    def test_load_ci_snapshot_matches_only_its_own_root(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / "repo"
            other = Path(folder) / "other"
            root.mkdir()
            other.mkdir()
            snap = Path(folder) / "snap.json"
            snap.write_text(json.dumps({"root": str(root), "tree": ["a.rs"]}), encoding="utf-8")
            check_support._SNAPSHOT_CACHE.clear()
            with patch.dict(os.environ, {check_support.SNAPSHOT_ENV: str(snap)}):
                self.assertEqual(check_support.load_ci_snapshot(root)["tree"], ["a.rs"])
                self.assertIsNone(check_support.load_ci_snapshot(other))


if __name__ == "__main__":
    unittest.main()
