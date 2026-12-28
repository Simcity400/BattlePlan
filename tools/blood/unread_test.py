"""The check of what reads a recording and can't say that it couldn't (python tools/blood/unread_test.py)."""
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import unread

SOURCE = """namespace made.up

pub fn hands_on(on: record.file.Recording) -> u32 needs { record.file.Reading, std.tasks.Tasks } fails { record.file.Refused } { 1 }
priv fn Kept.swallows<T: Row>(on: record.file.Recording) -> Vec<T> needs { record.file.Reading } { [] }
fn words_alone(on: record.file.Recording) -> u32 needs { record.file.Reading } fails { content.Refused } { 1 }
fn reads_nothing(on: record.file.Recording) -> u32 { 1 }
"""


class Unread(unittest.TestCase):
    def found(self, name="pkg/made/up.blood", source=SOURCE):
        with tempfile.TemporaryDirectory() as room:
            path = Path(room) / name
            path.parent.mkdir(parents=True)
            path.write_text(source, encoding="utf-8")
            (path.parent / "up_tests.blood").write_text(source, encoding="utf-8")
            return unread.readers(Path(room))

    def test_finds_who_can_not_hand_a_refusal_on(self):
        self.assertEqual(self.found(), {"pkg/made/up.blood": {"Kept.swallows", "words_alone"}})

    def test_bundled_and_direct(self):
        with tempfile.TemporaryDirectory() as folder:
            tree = Path(folder)
            (tree / "pkg").mkdir()
            (tree / "pkg/reading.blood").write_text(
                "namespace source\npub bundle Work = {\n    record.file.Reading,\n}\n")
            (tree / "pkg/view.blood").write_text("""
namespace view
bundle Turning = { source.Work }
fn direct() needs { record.file.Fs } {}
fn bundled() needs { Turning } {}
fn carried() needs { Turning } fails { record.file.Refused } {}
""")
            (tree / "pkg/unrelated.blood").write_text(
                "namespace unrelated\nbundle Turning = { std.sys.Fs }\nfn other() needs { Turning } {}")
            self.assertEqual(unread.readers(tree), {"pkg/view.blood": {"direct", "bundled"}})

    def test_a_new_one_and_a_stale_line_are_refused(self):
        told, faults = unread.listed("# why\npkg/made/up.blood Kept.swallows gone: it says so in its rows\n")
        self.assertEqual(faults, [])
        said = unread.compared(self.found(), told)
        self.assertEqual(len(said), 2)
        self.assertIn("words_alone reads a recording", said[0] + said[1])
        self.assertIn("gone is listed", said[0] + said[1])

    def test_a_line_needs_a_reason_and_a_folder_needs_its_star(self):
        self.assertEqual(len(unread.listed("pkg/made/up.blood Kept.swallows: ok\n")[1]), 1)
        self.assertEqual(unread.compared(self.found(), unread.listed("pkg/made/ *: each answer says it itself\n")[0]), [])
        self.assertEqual(len(unread.compared(self.found(), unread.listed("pkg/other/ *: each answer says it itself\n")[0])), 3)

    def test_the_tree_is_as_it_is_listed(self):
        self.assertEqual(unread.main(), 0)


if __name__ == "__main__":
    unittest.main()
