"""Tests for the SHA-256 manifest of blood/e2e/made.json: python tools/blood/made_test.py"""
import contextlib
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))

import made
from tickets import Refused


class Manifest(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.root = Path(held.name)
        self.home = self.root / "made"
        self.manifest = self.root / "made.sha256"
        for rel, body in (("one.battleplan", b"alpha"), ("doc.json", b"{}"), ("world/map.battleplan", b"beta"), ("world/game/a.txt", b"gamma")):
            path = self.home / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(body)
        self.names = ["one", "doc", "world"]

    def run_verify(self, names=None):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = made.verify(names or self.names, self.home, self.manifest)
        return code, out.getvalue(), err.getvalue()

    def test_valid_manifest_passes_and_catches_corruption_missing_and_extra_files(self):
        count, total = made.write_hashes(self.names, self.home, self.manifest)
        self.assertEqual((count, total), (4, 16))
        code, out, err = self.run_verify()
        self.assertEqual((code, err), (0, ""))
        self.assertIn("3 names, 4 files verified (16 bytes)", out)

        # Same-length byte change fails by file name.
        (self.home / "one.battleplan").write_bytes(b"alphb")
        code, _, err = self.run_verify()
        self.assertEqual(code, 1)
        self.assertIn("one.battleplan: SHA-256", err)
        (self.home / "one.battleplan").write_bytes(b"alpha")

        # Missing file fails by file name.
        (self.home / "world" / "game" / "a.txt").unlink()
        code, _, err = self.run_verify()
        self.assertEqual(code, 1)
        self.assertIn("world/game/a.txt: missing", err)
        (self.home / "world" / "game" / "a.txt").write_bytes(b"gamma")

        # Extra file inside a named folder fails by file name.
        (self.home / "world" / "stray.txt").write_bytes(b"x")
        code, _, err = self.run_verify()
        self.assertEqual(code, 1)
        self.assertIn("world/stray.txt: unexpected file", err)
        (self.home / "world" / "stray.txt").unlink()

        # Extra sibling NAME.battleplan or NAME.json beside a folder NAME fails.
        for stray in ("world.battleplan", "world.json"):
            (self.home / stray).write_bytes(b"stray")
            code, _, err = self.run_verify()
            self.assertEqual(code, 1, f"{stray} beside world/ must fail")
            self.assertIn(f"{stray}: unexpected file", err)
            (self.home / stray).unlink()

        # Extra folder NAME/ beside a file NAME.battleplan fails.
        (self.home / "one").mkdir()
        (self.home / "one" / "stray.battleplan").write_bytes(b"stray")
        code, _, err = self.run_verify()
        self.assertEqual(code, 1)
        self.assertIn("one/stray.battleplan: unexpected file", err)
        (self.home / "one" / "stray.battleplan").unlink()
        (self.home / "one").rmdir()

        # Unlisted sibling outside the named entries is ignored.
        (self.home / "other.battleplan").write_bytes(b"outside")
        self.assertEqual(self.run_verify()[0], 0)

        # Missing name in manifest fails.
        code, _, err = self.run_verify(["one", "absent"])
        self.assertEqual(code, 1)
        self.assertIn("absent: missing from made.sha256", err)

    def test_malformed_manifest_is_refused(self):
        self.manifest.write_text("not-a-hash  one.battleplan\n", encoding="utf-8")
        with self.assertRaisesRegex(Refused, "expected '<64-hex>  <relative-path>'"):
            made.read_hashes(self.manifest)

    def test_committed_manifest_covers_every_entry_in_made_json(self):
        spec = json.loads(made.MADE.read_text(encoding="utf-8"))
        ready = set(made.ready_names(spec))
        hashes = made.read_hashes(made.HASHES)
        covered = {made.owner_of(rel) for rel in hashes}
        self.assertEqual(covered, ready)
        self.assertGreaterEqual(len(hashes), len(ready))


if __name__ == "__main__":
    unittest.main()
