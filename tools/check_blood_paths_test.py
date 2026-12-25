"""Tests for tools/check-blood-paths.py: python tools/check_blood_paths_test.py"""
import importlib.util
from pathlib import Path
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("check_blood_paths", ROOT / "tools" / "check-blood-paths.py")
checker = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(checker)


class CheckBloodPathsTests(unittest.TestCase):
    def test_finds_direct_and_interpolated_calls(self):
        code = (
            "namespace demo\n"
            "fn a(d: str) -> str { std.path.join(d, \"x\") }\n"
            "fn b(d: str) -> str { \"at ${std.path.join(d, \"y\")}\" }\n"
            "fn c(d: str) -> str { std.path.join_in(.Posix, d, \"z\") }\n"
            "fn d(d: str) -> str { sys.files.join(d, \"w\") }\n"
            "fn proc_ok(process: str) -> str { \"$process/auxv\" }\n"
        )
        self.assertEqual(checker.scan_text(code), [2, 3])

    def test_finds_comment_split_indirect_and_imported_references(self):
        code = (
            "namespace demo\n"
            "use std.path.join as j\n"
            "use std.path.{parent_in, join}\n"
            "fn split_c(d: str) -> str { std /* a */ . path // b\n"
            "    . /* c */ join /* d */ (d, \"x\") }\n"
            "fn indirect(d: str) -> str {\n"
            "    let f = std.path.join\n"
            "    let g = (std.path.join)(d, \"y\")\n"
            "    f(d, g)\n"
            "}\n"
            "use std.path.{join_in as join}\n"
        )
        self.assertEqual(checker.scan_text(code), [2, 3, 4, 7, 8])

    def test_ignores_comments_and_plain_strings(self):
        code = (
            "// std.path.join(a, b)\n"
            "/* outer /* std.path.join(a, b) */ still comment std.path.join(a, b) */\n"
            "const NOTE: str = \"never call std.path.join(a, b) here\"\n"
            "const BYTES: [u8; 20] = b\"std.path.join(a, b)!\"\n"
            "const ESC: str = \"$$std.path.join(a, b)\"\n"
            "fn ok(d: str) -> str { sys.files.join(d, \"x\") }\n"
        )
        self.assertEqual(checker.scan_text(code), [])

    def test_planted_call_fails_and_skips_parity_and_tests(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for rel, body in (
                ("blood/pkg/demo/clean.blood", "fn ok(d: str) -> str { sys.files.join(d, \"a\") }\n"),
                ("blood/pkg/demo/clean_tests.blood", "fn t(d: str) -> str { std.path.join(d, \"a\") }\n"),
                ("blood/apps/parity/p/main.blood", "fn p(d: str) -> str { std.path.join(d, \"a\") }\n"),
                ("blood/apps/cli/main.blood", "fn bad(d: str) -> str {\n    std.path.join(d, \"a\")\n}\n"),
            ):
                path = root / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(body, encoding="utf-8")
            failures = checker.check_tree(root)
            self.assertEqual(len(failures), 1)
            self.assertIn("blood/apps/cli/main.blood:2:", failures[0])
            self.assertIn("error 123", failures[0])
            self.assertIn("sys.files.join", failures[0])
            self.assertEqual(checker.main([str(root)]), 1)


if __name__ == "__main__":
    unittest.main()
