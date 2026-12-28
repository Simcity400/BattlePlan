"""Tests for tools/check-patterns.py: python tools/check_patterns_test.py"""

import contextlib
import importlib.util
import io
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location("check_patterns", Path(__file__).with_name("check-patterns.py"))
cp = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(cp)


class Patterns(unittest.TestCase):
    def tokens(self, text, name="pkg/engine/a.blood"):
        return cp.matches(name, text)["fixed-token"]

    def clocks(self, text, name):
        return cp.matches(name, text).get("test-clock", [])

    def test_a_number_that_the_game_gives_a_keyword_is_found_where_code_reads_it(self):
        for text in ("if key == 0x105 { }", "if 0x105 != key { }", "match key { 0x105 => a, _ => b }", "match key {\n    1 | 0x105 => a\n}", "for key in [0x90, 0x105] { }",
                     "const NIGHT: u32 = 0x105\n", "const BOTH: [u32; 2] = [0x105, 0x90]\n", "if key == 0x1_05u32 { }"):
            with self.subTest(text=text):
                self.assertEqual(len(self.tokens(text)), 1)
        for text in ("if key == 0x90 { }", "if key == 0x8000 { }", "if bits & 0x400 != 0 { }", "let at = base + 0x340", "const STRIDE: u64 = 0x340\n", "// key == 0x105\n", 'let a = "== 0x105"',
                     'test "a" { assert key == 0x105 }', "const FLAGS: u32 = 0x1000 | flags\n"):
            with self.subTest(text=text):
                self.assertEqual(self.tokens(text), [])
        self.assertEqual(self.tokens("if key == 0x105 { }", "pkg/engine/a_tests.blood"), [])
        self.assertEqual(self.tokens("const NIGHT: u32 = 0x105\n", "pkg/game/values/modifier_keys.blood"), [], "the home of these numbers")

    def test_a_test_waits_for_no_clock(self):
        text = 'test "it comes" {\n    std.sys.Clock.sleep(5.ms())\n    let then = std.sys.Clock.now()\n}\n'
        self.assertEqual(self.clocks(text, "pkg/a/a_tests.blood"), [2, 3])
        self.assertEqual(self.clocks(text, "pkg/a/a.blood"), [2, 3])
        self.assertEqual(self.clocks(text.replace("test", "fn t()  //"), "pkg/a/a.blood"), [], "what ships may read the clock")
        self.assertEqual(self.clocks("provide { std.sys.Clock.Test } { a() }\n" + text, "pkg/a/a_tests.blood"), [])
        self.assertEqual(self.clocks("setTimeout(go, 5)\n", "tools/a.test.mjs"), [1])
        self.assertEqual(self.clocks("a\nStart-Sleep 5\n", "tools/a.tests.ps1"), [2])
        self.assertEqual(cp.matches("tools/a.ps1", "Start-Sleep 5\n"), {})

    def test_only_more_than_before_is_refused(self):
        one, two = "if a == 0x105 { }\n", "if a == 0x105 { }\nif a == 0x106 { }\n"
        texts = {"pkg/a.blood": one, "pkg/b.blood": two}
        for pairs, now, expected in (([("pkg/a.blood", "pkg/a.blood")], one, []), ([("pkg/b.blood", "pkg/a.blood")], one, []), ([("pkg/a.blood", "pkg/c.blood")], two, ["pkg/c.blood: fixed-token: 1 at the base, 2 now; new at line 2"]),
                                     ([(None, "pkg/c.blood")], one, ["pkg/c.blood: fixed-token: 0 at the base, 1 now; new at line 1"])):
            self.assertEqual(cp.grown(pairs, texts.get, lambda name: now), expected)

    def test_a_change_is_held_against_its_base(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(cp, "ROOT", Path(folder)):
            def git(*arguments):
                subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", *arguments], cwd=folder, check=True, capture_output=True)

            def said(ref="main"):
                with contextlib.redirect_stdout(io.StringIO()) as out:
                    return cp.main(["--against", ref]), out.getvalue()

            def write(name, text):
                Path(folder, name).parent.mkdir(exist_ok=True)
                Path(folder, name).write_text(text, encoding="utf-8")

            git("init", "--quiet", "--initial-branch", "main")
            write("Cargo.toml", "[workspace]\n")
            git("add", "-A")
            git("commit", "--quiet", "-m", "the Rust app")
            write("workspace.blood", "")
            write("pkg/a.blood", "if a == 0x105 { }\n" * 3)
            self.assertEqual(said()[0], 0)
            self.assertIn("no workspace.blood", said()[1])
            git("add", "-A")
            git("commit", "--quiet", "-m", "the switch")
            self.assertEqual(said()[0], 0)
            write("pkg/new.blood", "if a == 0x105 { }\n")
            self.assertEqual(said()[0], 1)
            self.assertIn("pkg/new.blood: fixed-token: 0 at the base, 1 now", said()[1])


if __name__ == "__main__":
    unittest.main()
