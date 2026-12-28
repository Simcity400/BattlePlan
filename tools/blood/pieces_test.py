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
        self.packages.mkdir()
        self.piece("../apps/collector/package.blood", "Package {}")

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
        self.piece("collector/core/hooks.def", 'FAMILY(hours, "hourly", "every hour")', "HOOK(batch, hours, NO_MARKS, BATCH, NEITHER, 0x10, u64, 1, (u64))",
                   "HOOK(hourly, hours, NO_MARKS, HOUR, AFTER, 0x20, NONE, 1, (u64))")
        self.piece("collector/observe/air/hooks.def", 'FAMILY(air, "air", OPTIONAL)', "MARKS(wings, air)", "TAP(air_loss, air, wings, INSIDE, NOTICE, 0x30)")
        for _ in range(2):
            lines = self.joined("collector/native/hooks.def").splitlines()[1:]
            self.assertEqual([line.split(",")[0] for line in lines], ["FAMILY(air", "MARKS(wings", "TAP(air_loss", "FAMILY(hours", "HOOK(batch", "HOOK(hourly"])

    def test_each_callback_a_hook_asks_for_has_a_door_into_the_dll(self):
        self.piece("collector/air/hooks.def", 'FAMILY(air, "air", OPTIONAL)', "HOOK(sortie, air, NO_MARKS, LOOKS, BOTH, 0x10, u64, 1, (u64))",
                   "TAP(air_loss, air, NO_MARKS, INSIDE, NOTICE, 0x20)", "COUNTED(landing, air, NO_MARKS, VOIDS, NEITHER, 0x30)")
        self.piece("../apps/collector/package.blood", "Package {}")
        made = self.joined("../apps/collector/callbacks.blood")
        self.assertEqual([line.split("(")[0] for line in made.splitlines() if line.startswith("pub fn")], ["pub fn sortie_before", "pub fn sortie_after", "pub fn air_loss_notice", "pub fn play_notes"])
        for part in ('@export("core_sortie_before")', "yes(collector.air.sortie_after(mut call))", "mut notice: collector.core.Notice"):
            self.assertIn(part, made)
        self.assertFalse((self.packages / "../apps/collector_linux").exists())
        self.piece("../apps/collector_linux/package.blood", "Package {}")
        self.assertEqual(self.joined("../apps/collector_linux/callbacks.blood"), made.replace("namespace collector_dll\n", "namespace collector_linux\n"))
        (self.packages / "collector/air/hooks.def").unlink()
        join.join(self.packages)
        self.assertFalse(any((self.packages / f"../apps/{name}/callbacks.blood").exists() for name in ("collector", "collector_linux")))

    def test_a_tree_without_the_native_library_has_no_places_for_its_hooks(self):
        self.piece("exe/linux/sites.tsv", join.SITE_HEAD)
        self.piece("collector/air/hooks.def", 'FAMILY(air, "air", OPTIONAL)', "HOOK(sortie, air, NO_MARKS, LOOKS, BEFORE, BY_NAME, u64, 1, (u64))")
        self.piece("collector/air/linux.def", "AT(sortie, 0x10, SAME)")
        self.assertIn("LINES: [Line; 0] = []", self.joined("exe/linux/places.blood"))
        self.piece("../apps/collector_linux/package.blood", "Package {}")
        self.assertIn("collector/air/linux.def:1: hooks.def beside it has no hook sortie with a site", self.refusal())

    def test_a_noted_callback_has_no_door_and_a_pass_has_a_number(self):
        self.piece("collector/air/hooks.def", 'FAMILY(air, "air", OPTIONAL)', "MARKS(wings, air)", "HOOK(sortie, air, NO_MARKS, WRITES, BEFORE, 0x10, u64, 2, (u64, i32))", "NOTE(sortie, TELLS, TAKES(0, -0x8, 8), TAKES(WORD(0), 0x10, 4))",
                   "PASS(sorties_each_day, air, NO_MARKS, LOOKS, NEITHER, 0x20, sortie, TABLE(wings))", "HOOK(landing, air, NO_MARKS, WRITES, BEFORE, 0x30, u64, 1, (u64))", "NOTE(landing)")
        joined = self.joined("collector/native/hooks.def")
        self.assertIn("HOOK(sortie, air, NO_MARKS, WRITES, NOTED, 0x10, u64, 2, (u64, i32))", joined)
        self.assertNotIn("sortie_before", self.joined("../apps/collector/callbacks.blood"))
        made = self.joined("collector/core/notes_made.blood")
        for part in ("0 => .Some([(0, -0x8, 8), (WORD + 0, 0x10, 4)])", "2 => .Some([])", "0 => collector.air.sortie_before(mut call)", "2 => collector.air.landing_before(mut call)"):
            self.assertIn(part, made)
        self.assertLess(made.index("landing_before"), made.index("play_telling"))
        self.assertLess(made.index("play_telling"), made.index("sortie_before"))
        self.assertIn("SortiesEachDay", self.joined("collector/timing/names.blood"))

    def test_a_note_that_no_hook_can_write_is_refused(self):
        for line, words in (("HOOK(sortie, air, NO_MARKS, WRITES, BOTH, 0x10, u64, 1, (u64))", "asks BEFORE"), ("HOOK(sortie, air, NO_MARKS, WRITES, BEFORE, 0x10, u64, 1, (f64))", "whole numbers"),
                            ("HOOK(other, air, NO_MARKS, WRITES, BEFORE, 0x10, u64, 1, (u64))", "there is no hook sortie")):
            self.piece("collector/air/hooks.def", 'FAMILY(air, "air", OPTIONAL)', line, "NOTE(sortie)")
            self.assertIn(words, self.refusal())

    def test_a_tap_leaves_a_note_of_the_registers_that_it_names(self):
        tap = "TAP(look, air, NO_MARKS, LOOKS, NOTICE, 0x10)"
        self.piece("collector/air/hooks.def", 'FAMILY(air, "air", OPTIONAL)', tap, "NOTE(look, TELLS, FROM(Rbx), FROM(Rax), TAKES(0, 0x8, 8))")
        self.assertIn("TAP(look, air, NO_MARKS, LOOKS, NOTED, 0x10)", self.joined("collector/native/hooks.def"))
        made = self.joined("collector/core/notes_made.blood")
        for part in ("0 => .Some([Register.Rbx, Register.Rax])", "0 => .Some([(0, 0x8, 8)])", "0 => collector.air.look_before(mut call)"):
            self.assertIn(part, made)
        for lines, words in (((tap, "NOTE(look, TELLS)"), "one to four registers"), (("TAP(look, air, NO_MARKS, INSIDE, NOTICE, 0x10)", "NOTE(look, FROM(Rbx))"), "one to four registers"),
                             (("HOOK(look, air, NO_MARKS, WRITES, BEFORE, 0x10, u64, 1, (u64))", "NOTE(look, FROM(Rbx))"), "names no register")):
            self.piece("collector/air/hooks.def", 'FAMILY(air, "air", OPTIONAL)', *lines)
            self.assertIn(words, self.refusal())

    def test_an_own_line_stands_behind_its_hook_and_names_an_address(self):
        hook = "HOOK(store, air, NO_MARKS, WRITES, BEFORE, 0x10, u64, 2, (u32, u64))"
        self.piece("collector/air/hooks.def", 'FAMILY(air, "air", OPTIONAL)', hook, "OWN(store, 1, 0x30, 0x90)", "HOOK(landing, air, NO_MARKS, WRITES, BEFORE, 0x30, u64, 1, (u64))")
        self.assertIn(hook + "\nOWN(store, 1, 0x30, 0x90)\n", self.joined("collector/native/hooks.def"))
        self.assertIn("COUNT: u32 = 2", self.joined("collector/timing/names.blood"))
        for lines in ((hook, "OWN(store, 0, 0x30, 0x90)"), (hook, "OWN(store, 2, 0x30, 0x90)"), (hook, "OWN(store, 1, 0x30)"), (hook, "OWN(other, 1, 0x30, 0x90)"), ("TAP(store, air, NO_MARKS, LOOKS, NOTICE, 0x10)", "OWN(store, 1, 0x30, 0x90)")):
            self.piece("collector/air/hooks.def", 'FAMILY(air, "air", OPTIONAL)', *lines)
            self.assertIn("an OWN line is", self.refusal())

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
        packages = join.ROOT / "pkg"
        made = join.shows(packages, packages / "../apps/parity/C4/shows.blood")
        self.assertIn("fn save_lines(mut out: std.bytes.Bytes, save: content.save.Save) {", made)

    def test_wrong_pieces_are_refused_with_their_place(self):
        for name, lines, said in [
            ("collector/a/slots.txt", ["batchesSeen what"], "collector/a/slots.txt:1"),
            ("collector/a/slots.txt", ["BatchesSeen"], "what the slot holds"),
            ("collector/a/slots.txt", ["Same one", "Same two"], "Same stands already in collector/a/slots.txt:1"),
            ("collector/a/hooks.def", ["HOOK(batch, CLOCK,", "     (u64))"], "collector/a/hooks.def:2"),
            ("collector/a/hooks.def", ["HOOK(batch, A)", "TAP(batch, B)"], "batch stands already"),
            ("collector/a/hooks.def", ["HOOK(one, A, 1)", "HOOK(two, B, 2)", "HOOK(three, A, 3)"], "the lines of the family A stand together"),
            ("collector/a/hooks.def", ["HOOK(one, A, NO_MARKS, LOOKS, SOMETIMES, 0x10, u64, 1, (u64))"], "says which callbacks it has"),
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
