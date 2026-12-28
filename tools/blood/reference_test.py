"""A program whose bytes have changed is not the reference any more (python tools/blood/reference_test.py)."""
import contextlib
import hashlib
import io
from pathlib import Path
import tempfile
import unittest
from unittest import mock

import reference
from tickets import Refused


class Reference(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.home = Path(held.name)
        self.named = {"reference": {"app": "a" * 10, "exporter": "e" * 10, "unchanged": {"answers": {"since": "b" * 10, "with": ["--hours", "--only"]}}}}
        for patch in (mock.patch.dict("os.environ", {"BATTLEPLAN_BLOOD_REFERENCE": str(self.home)}), mock.patch.object(reference, "named", lambda: self.named)):
            patch.start()
            self.addCleanup(patch.stop)

    def test_a_program_is_known_by_its_bytes_too(self):
        path = self.home / "programs" / "eeeeeeeeee" / f"reference{reference.EXE}"
        path.parent.mkdir(parents=True)
        path.write_bytes(b"one")
        with self.assertRaisesRegex(Refused, "does not name the bytes"):
            reference.program("reference")
        self.named["program"] = {"eeeeeeeeee": {path.name: hashlib.sha256(b"one").hexdigest()}}
        self.assertEqual(reference.program("reference"), path)
        path.write_bytes(b"two!")
        with self.assertRaisesRegex(Refused, "is not the program"):
            reference.program("reference")

    def test_the_simulator_is_known_by_the_bytes_of_its_program(self):
        """`navy` is laid into a commit of somebody else, so the commit stays the same when the program changes."""
        self.named["reference"]["simulator"] = "5" * 10
        path = self.home / "programs" / ("5" * 10) / f"navy{reference.EXE}"
        with self.assertRaisesRegex(Refused, "is missing: parity/NS1/run.py builds it"):
            reference.program("navy")
        path.parent.mkdir(parents=True)
        keys = set()
        for held in (b"one", b"another"):
            path.write_bytes(held)
            self.named["program"] = {"5" * 10: {path.name: hashlib.sha256(held).hexdigest()}}
            self.assertEqual(reference.program("navy"), path)
            keys.add(reference.since(["navy", "hours", "--seeds", "0..3"]))
        self.assertEqual(len(keys), 2)
        self.assertNotIn("e" * 10, keys)
        only_navy = reference.since(["navy", "hours", "--seeds", "0..3"])
        self.named["program"]["5" * 10][f"battleplan{reference.EXE}"] = "deadbeef"
        self.assertEqual(reference.since(["navy", "hours", "--seeds", "0..3"]), only_navy)
        with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
            reference.main(["build", "simulator", str(self.home)])

    def test_an_option_nobody_compared_names_the_present_exporter(self):
        self.assertEqual(reference.since(["answers", "x", "--hours", "h", "--only", "a"]), "b" * 10)
        self.assertEqual(reference.since(["answers", "x", "--hours", "h", "--every-hour", "on"]), "e" * 10)
        self.assertEqual(reference.since(["draw"]), "e" * 10)


if __name__ == "__main__":
    unittest.main()
