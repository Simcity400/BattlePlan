"""What the judge of the made recordings must not let pass (python blood/parity/T1-made/judge_test.py)."""
import contextlib
import io
import os
from pathlib import Path
import sys
import tempfile
import unittest

import judge

PROGRAM = """
import json, sys
from pathlib import Path
words = sys.argv[1:]
held = next(Path(word).read_text() for word in words if word.endswith(".battleplan"))
if "--out" in words:
    Path(words[words.index("--out") + 1]).mkdir(parents=True)
if "--data" in words and words[0] == "dev" or held.startswith("damaged"):
    print(json.dumps({"ok": False, "error": {"code": "args.unknown"}}))
    sys.exit(1)
if words[0] == "dev":
    print(f"revision={len(held)}\\nholds {held.split()[0]}")
elif words[0] == "recording":
    print(json.dumps({"ok": True, "result": {"revision": len(held)}}))
"""


class Judge(unittest.TestCase):
    def judged(self, rust, ours):
        """What the judge ends with for two files of these texts, and what it says."""
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            (folder / "program.py").write_text(PROGRAM, encoding="utf-8")
            program = folder / ("program.bat" if os.name == "nt" else "program")
            program.write_text(f'@"{sys.executable}" "{folder / "program.py"}" %*\n' if os.name == "nt" else f'#!/bin/sh\nexec "{sys.executable}" "{folder / "program.py"}" "$@"\n', encoding="utf-8")
            program.chmod(0o755)
            for side, text in (("rust", rust), ("ours", ours)):
                (folder / side).mkdir()
                (folder / side / "a.battleplan").write_text(text)
            with contextlib.redirect_stdout(io.StringIO()) as said:
                return judge.main(folder / "rust", folder / "ours", str(program), str(program), folder / "work"), said.getvalue()

    def test_the_same_recording_written_twice_passes(self):
        code, said = self.judged("one", "one more often")
        self.assertEqual(code, 0, said)

    def test_what_only_dev_inspect_tells_apart_is_found(self):
        code, said = self.judged("one", "two")
        self.assertEqual(code, 1)
        self.assertIn("APART in dev inspect", said)

    def test_two_files_that_are_refused_alike_are_no_proof(self):
        code, said = self.judged("damaged", "damaged")
        self.assertEqual(code, 1)
        self.assertIn("REFUSED digests, hours, answers, recording info, recording branches, dev inspect", said)


if __name__ == "__main__":
    unittest.main()
