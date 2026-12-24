"""What tools/blood/join.py joins and refuses, and what embed.py writes: python tools/blood/pieces_test.py"""
from pathlib import Path
import tempfile
import unittest

import embed
import join


class Joined(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.packages = Path(folder.name) / "pkg"

    def piece(self, name, *lines):
        path = self.packages / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("\n".join(lines) + "\n", encoding="utf-8")

    def joined(self, name):
        join.join(self.packages)
        return (self.packages / name).read_text(encoding="utf-8")

    def refusal(self):
        with self.assertRaises(join.Refused) as caught:
            join.join(self.packages)
        return str(caught.exception)

    def test_slots_keep_the_order_of_their_folders(self):
        self.piece("collector/workers/slots.txt", "WorkersFailed how many workers have trapped")
        self.piece("collector/core/slots.txt", "BatchesSeen how many batches have ended", "", "thread BatchDepth how deep it is")
        names = self.joined("collector/slots/names.blood")
        self.assertLess(names.index("    BatchesSeen\n"), names.index("    WorkersFailed\n"))
        self.assertLess(names.index("pub enum Local"), names.index("    /// how deep it is\n    BatchDepth\n"))

    def test_the_hooks_of_the_core_come_last_and_the_joined_file_is_no_piece(self):
        self.piece("collector/core/hooks.def", "HOOK(batch, CLOCK, (u64))", "HOOK(hourly, CLOCK, (u64))")
        self.piece("collector/observe/air/hooks.def", "TAP(air_loss, AIR, (u64))")
        for _ in range(2):
            lines = self.joined("collector/native/hooks.def").splitlines()[1:]
            self.assertEqual([line.split(",")[0] for line in lines], ["TAP(air_loss", "HOOK(batch", "HOOK(hourly"])

    def test_reach_names_every_case_and_field(self):
        self.piece("app/reach.txt", "enum draw.acts.App", "Go command app show | place", "Look in draw.acts.Look", 'Close click the "x"')
        self.piece("draw/reach.txt", "struct draw.acts.Look", "zoom setting look.zoom", "tick inside the app's own clock")
        made = self.joined("app/reach/tables.blood")
        for part in ('("Go", .Command("app show", "place"))', '("Close", .Click("the \\"x\\""))', ".Look { .. } => {}", "draw.acts.Look { zoom: move value.zoom, tick: move value.tick }"):
            self.assertIn(part, made)

    def test_nothing_is_written_twice_and_nothing_is_left_behind(self):
        self.piece("collector/core/slots.txt", "BatchesSeen how many batches have ended")
        self.joined("collector/slots/names.blood")
        out = self.packages / "collector/slots/names.blood"
        before = out.stat().st_mtime_ns
        join.join(self.packages)
        self.assertEqual(out.stat().st_mtime_ns, before)
        (self.packages / "collector/core/slots.txt").unlink()
        join.join(self.packages)
        self.assertFalse(out.exists())

    def test_a_joined_file_that_somebody_wrote_by_hand_is_kept(self):
        self.piece("collector/native/hooks.def", "HOOK(batch, CLOCK, (u64))")
        for pieces in ([], ["HOOK(hourly, CLOCK, (u64))"]):
            if pieces:
                self.piece("collector/core/hooks.def", *pieces)
            self.assertIn("collector/native/hooks.def is written by hand", self.refusal())
            self.assertEqual((self.packages / "collector/native/hooks.def").read_text(encoding="utf-8"), "HOOK(batch, CLOCK, (u64))\n")

    def test_a_comparison_prints_the_types_as_they_are_now(self):
        maker = ["class Unread(Exception): pass", "def written(package):", "    text = (package / 'types.blood').read_text(encoding='utf-8')",
                 "    if 'struct' not in text: raise Unread('no type')", "    return text"]
        self.piece("../apps/parity/C4/shows.py", *maker)
        for field in ("one", "two"):
            self.piece("content/types.blood", f"struct Shown {{ {field}: u64 }}")
            made = self.joined("../apps/parity/C4/shows.blood")
            self.assertTrue(made.startswith(f"/// {join.BY}") and made.endswith(f"struct Shown {{ {field}: u64 }}\n"))
        self.piece("content/types.blood", "nothing")
        self.assertEqual(self.refusal(), "C4/shows.py: no type")
        (self.packages / "../apps/parity/C4/shows.py").unlink()
        join.join(self.packages)
        self.assertFalse((self.packages / "../apps/parity/C4/shows.blood").exists())

    def test_the_real_types_can_be_printed(self):
        packages = join.ROOT / "blood" / "pkg"
        made = join.shows(packages, packages / "../apps/parity/C4/shows.blood")
        self.assertIn("fn save_lines(mut out: std.bytes.Bytes, save: content.save.Save) {", made)

    def test_wrong_pieces_are_refused_with_their_place(self):
        for name, lines, said in [
            ("collector/a/slots.txt", ["batchesSeen what"], "collector/a/slots.txt:1"),
            ("collector/a/slots.txt", ["BatchesSeen"], "what the slot holds"),
            ("collector/a/slots.txt", ["Same one", "Same two"], "Same stands already in collector/a/slots.txt:1"),
            ("collector/a/hooks.def", ["HOOK(batch, CLOCK,", "     (u64))"], "collector/a/hooks.def:2"),
            ("collector/a/hooks.def", ["HOOK(batch, A)", "TAP(batch, B)"], "batch stands already"),
            ("app/reach.txt", ["Go command app show"], "begin with `enum` or `struct`"),
            ("app/reach.txt", ["enum app.Act", "Go press it"], "app/reach.txt:2"),
            ("app/reach.txt", ["enum app.Act", "Go in app.Other"], "no reach.txt has the type app.Other"),
        ]:
            with self.subTest(said=said):
                self.piece(name, *lines)
                self.assertIn(said, self.refusal())
                (self.packages / name).unlink()

    def test_embedded_bytes_keep_their_values(self):
        made = embed.embedded("a.b", "ALL", "all.bin", bytes(range(256)))
        text = made.split('b"', 1)[1].rsplit('"', 1)[0]
        self.assertEqual(text.encode("ascii").decode("unicode_escape").encode("latin-1"), bytes(range(256)))
        self.assertIn("pub const ALL: [u8; 256]", made)


if __name__ == "__main__":
    unittest.main()
