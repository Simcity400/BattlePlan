"""The end-to-end tests run without the comparison with the Rust app, whose files are deleted once the new app is accepted
(python tools/blood/without_rust_test.py)."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
GONE = ("agree.py", "compare.py", "parity_judges_test.py", "reference.py")
PROGRAM = '''
import json, sys
schema = {"schemaVersion": 3, "exitCodes": {"0": "done", "2": "usage: x"}, "$defs": {"Envelope": {"type": "object"}}, "commands": [{"name": "settings get", "errors": [], "result": {}, "unstable": False}]}
print(json.dumps({"ok": True, "command": " ".join(sys.argv[1:3]), "result": schema if sys.argv[1] == "schema" else {"said": "A fort, Level 5"}}))
'''
PICTURES = '''
import argparse, json, sys
from pathlib import Path
from unittest import mock
sys.path[:0] = ["tools", "tools/blood"]
import numpy
import alike, e2e, inputs, shown

inputs.named = lambda: {"stack": {"one": {"bytes": {}}}, "recording": {}, "pictures": {"kept": "k"}}
held, target, script = Path("held"), Path("kept") / "dark@1", {"stack": "one", "steps": []}
grey = numpy.full((40, 30, 3), 100, numpy.uint8)
grey[10:30, 10:20] = 200

def play(script, program, look, out, marks=False, alone=None, *, progress=None, seconds=0, **_):
    out.mkdir(parents=True)
    (out / "01-a.png").write_bytes(alike.png_of(grey))
    return "card", [{"picture": "01-a.png", "map": False, "clock": 1, "camera": None, "steps": [], "pointer": None, "said": None, "same": False, "against": None}]

asked = argparse.Namespace(confirm=False, program="blood", marks=False)
with mock.patch.object(e2e, "play", play):
    was = e2e.freeze(script, Path("ours"), "0123456789", "dark@1", target, held, False)
    assert was["program"] == "0123456789" and shown.Picture(target / "01-a.png").size == [30, 40]
    e2e.against(script, Path("ours"), "abcdef", "dark@1", target, held, asked, was)
    grey[3, 4] = 0
    try:
        e2e.against(script, Path("ours"), "abcdef", "dark@1", target, held, asked, was)
    except e2e.Refused as refusal:
        assert "1 differ" in str(refusal) and refusal.wrong == {"01-a.png": 1}, refusal
    else:
        raise AssertionError("a wrong texel was not found")
'''


class WithoutRust(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        held = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        cls.addClassCleanup(held.cleanup)
        cls.tree = Path(held.name) / "tree"
        shutil.copytree(ROOT / "tools", cls.tree / "tools", ignore=lambda folder, names: {"__pycache__", *(GONE if Path(folder).name == "blood" else ())} & set(names))
        shutil.copytree(ROOT / "e2e", cls.tree / "e2e")
        subprocess.run(["git", "init", "-q"], cwd=cls.tree, check=True)
        (cls.tree / "program.py").write_text(PROGRAM, encoding="utf-8")
        cls.program = cls.tree / ("battleplan.bat" if os.name == "nt" else "battleplan")
        cls.program.write_text(f'@"{sys.executable}" "{cls.tree / "program.py"}" %*\n' if os.name == "nt" else f'#!/bin/sh\nexec "{sys.executable}" "{cls.tree / "program.py"}" "$@"\n', encoding="utf-8")
        cls.program.chmod(0o755)

    def python(self, *words):
        done = subprocess.run([sys.executable, *map(str, words)], cwd=self.tree, env={**os.environ, "BATTLEPLAN_BLOOD_REFERENCE": str(self.tree / "inputs")}, stdin=subprocess.DEVNULL, capture_output=True, encoding="utf-8", errors="replace")
        return done.returncode, done.stdout + done.stderr

    def test_a_table_is_asked_and_a_wrong_answer_is_found(self):
        table = self.tree / "e2e" / "settings" / "asks" / "without-rust.json"
        ask = lambda level: table.write_text(json.dumps({"about": "x", "from": [], "steps": [[["settings", "get"], f"found('Level {level}', it.said)"]]}), encoding="utf-8")
        for level, code, how in ((5, 0, "pass settings/without-rust"), (6, 1, "FAIL settings/without-rust")):
            ask(level)
            found = self.python("tools/blood/asks.py", "settings/without-rust", "--program", self.program)
            self.assertEqual(found[0], code, found[1])
            self.assertIn(how, found[1])

    def test_our_own_program_is_the_one_that_answers_and_pictures_are_kept_from(self):
        for words, why in ((("asks.py", "--freeze", "--program", "rust"), "comes from --program blood"), (("asks.py", "--program", "rust"), "the Rust programs are gone"),
                           (("e2e.py", "event-popups", "--program", "rust", "--freeze"), "only the pictures of --program blood"), (("e2e.py", "event-popups", "--program", "rust"), "the Rust programs are gone")):
            code, said = self.python(f"tools/blood/{words[0]}", *words[1:])
            self.assertTrue(code)
            self.assertIn(why, said)

    def test_pictures_are_kept_from_our_program_and_a_wrong_texel_is_found(self):
        code, said = self.python("-c", PICTURES)
        self.assertEqual(code, 0, said)

    def test_the_made_recordings_can_still_be_checked(self):
        code, said = self.python("tools/blood/made.py", "--verify", "--dir", self.tree, "reload-once")
        self.assertEqual(code, 1, said)
        self.assertIn("reload-once: missing", said)
        self.assertNotIn("Traceback", said)

    def test_the_recordings_are_looked_for_and_named(self):
        code, said = self.python("tools/blood/inputs.py", "check")
        self.assertEqual((code, "recording long8: " in said, "Traceback" in said), (1, True, False), said)


if __name__ == "__main__":
    unittest.main()
