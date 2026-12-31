"""What tools/blood/linux.py makes of a table and a package: python tools/blood/linux_test.py"""
from pathlib import Path
import tempfile
import unittest

import linux
import linux_probe
from tickets import Refused

SEEN = "game.rs:1"


class CollectorServices(unittest.TestCase):
    def test_both_sides_of_a_call_have_to_be_present(self):
        declarations = """
            pub shareable extern service Core {
                priv fn heap_report(mut out: HeapReport) = "core_heap_report"
                priv fn note_way(mut out: Way) = "core_note_way"
                priv fn walk(thread: u64) -> u32 = "core_walk"
            }
            pub shareable extern service NativeCore { fn lines(count: u32) -> u32 = "core_native_lines" }
        """
        calls = 'Core.heap_report(mut out)\nNativeCore.lines(1)\n// Core.gone()\n"NativeCore.text()"'
        defined = {"core_heap_report", "core_native_lines"}
        linux_probe.check_core(declarations + calls, defined)
        with self.assertRaisesRegex(Refused, "core_heap_report"):
            linux_probe.check_core(declarations + calls, {"core_native_lines"})
        with self.assertRaisesRegex(Refused, "NativeCore.lines"):
            linux_probe.check_core(declarations.replace("fn lines", "fn gone") + calls, defined)


class Engine(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.engine = Path(folder.name) / "engine"

    def source(self, name, *lines):
        path = self.engine / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(("\n".join(lines) + "\n").encode())

    def table(self, *lines):
        (self.engine / "linux.tsv").write_bytes(("\n".join([linux.HEAD, *("\t".join(line) for line in lines)]) + "\n").encode())

    def natives(self):
        _, _, known = linux.numbers(self.engine)
        return {(name.partition(".")[2], number): (row.native, row.evidence) for (_, name, number), row in known.items()}

    def left(self):
        found, rows, known = linux.numbers(self.engine)
        return [*linux.left(self.engine, found, rows, known)]

    def refusal(self):
        with self.assertRaises(linux.Refused) as caught:
            linux.numbers(self.engine)
        return str(caught.exception)

    def state(self, *more):
        numbers = {"TABLE": 0, "PROVINCES": 0x18, "TEMPLATE": 0x30, "NAME": 0x38, "OWNER": 0xc8, "FLAGS": 0x540, "LAST": 0x600}
        self.source("world/state.blood", "namespace engine.world", *(f"pub const State.{name}: engine.memory.Field<State, u64> = engine.memory.Field {{ offset: {number:#x} }}" for name, number in numbers.items()), *more)

    def test_only_an_ordered_object_gets_the_step_of_its_neighbours(self):
        self.state()
        lines = [("world.State", "0x18", "0x8", SEEN), ("world.State", "0x38", "0x28", SEEN), ("world.State", "0xc8", "0xc8", SEEN)]
        self.table(*lines)
        self.assertEqual(self.natives()["State", 0x30], (None, "unknown"))
        self.table(*lines, ("ordered", "world.State"))
        known = self.natives()
        self.assertEqual([known["State", number] for number in (0, 0x18, 0x30, 0x540)], [(0, "first"), (8, SEEN), (0x20, "between"), (None, "unknown")])

    def test_a_moved_field_has_the_eight_bytes_in_the_table_and_not_in_the_source(self):
        self.source("parts/wing.blood", "pub const Wing.POOL: Field<Wing, u64> = Field { offset: 0x30 }", "pub const Wing.SPEED: Moved<Wing, i64> = Moved { original: 0x5a8 }",
                    "pub const Wing.FUEL: Moved<Wing, i64> = Moved { original: 0x5b8 }", "pub const Wing.RANGE: Moved<Wing, i64> = Moved { original: 0x5c0 }")
        self.table(("parts.Wing", "0x5a8", "0x590", SEEN), ("parts.Wing", "0x5c0", "0x5a8", SEEN), ("ordered", "parts.Wing"))
        found, _, known = linux.numbers(self.engine)
        self.assertEqual(self.natives()["Wing", 0x5b8], (0x5a0, "between"))
        path = self.engine / "parts/wing.blood"
        made = linux.exchanged(path.read_text(encoding="utf-8"), found, known)
        self.assertIn("Wing.FUEL: Moved<Wing, i64> = Moved { original: 0x598 }", made)
        self.assertIn(f"Wing.POOL: Field<Wing, u64> = Field {{ offset: {linux.OUT_OF_REACH + 0x30:#x} }}", made)

    def test_two_classes_of_one_object_and_constants_of_another(self):
        self.source("country/country.blood", "pub const Country.ID: Field<Country, u32> = Field { offset: 0x8 }", "pub const Country.CAPITAL: Field<Country, u32> = Field { offset: 0x1018 }",
                    "pub const Country.TEMPLATE_ID: Field<Country, u32> = Field { offset: 0x8 }")
        self.source("parts/country.blood", "pub const Country.MANPOWER: Field<Country, u32> = Field { offset: 0x328 }")
        self.table(("country.Country", "0x8", "0x8", SEEN), ("country.Country", "0x1018", "0x8", SEEN), ("country.CountryTemplate", "0x8", "0x4", SEEN),
                   ("object", "parts.Country", "country.Country"), ("object", "country.Country.TEMPLATE_", "country.CountryTemplate"))
        known = self.natives()
        self.assertEqual((known["Country", 0x8], known["CountryTemplate", 0x8], known["Country", 0x328]), ((8, SEEN), (4, SEEN), (None, "unknown")))

    def test_plain_constants_and_lists_have_lines_of_their_own_names(self):
        self.source("air/owners.blood", "priv const COMBAT_SIDES: [u64; 2] = [0x98, 0xa0]", "pub const Wing.STRIDE: u64 = 0x18", "priv const PAGE: u64 = 64")
        self.table(("air.COMBAT_SIDES", "0x98", "0x78", SEEN))
        found, _, known = linux.numbers(self.engine)
        made = linux.exchanged((self.engine / "air/owners.blood").read_text(encoding="utf-8"), found, known)
        self.assertEqual(made.splitlines(), ["priv const COMBAT_SIDES: [u64; 2] = [0x78, 0xa0]", "pub const Wing.STRIDE: u64 = 0x18", "priv const PAGE: u64 = 64"])
        self.assertTrue(linux.counted(known).endswith("2 u64 constants in hex without a line"))

    def test_a_constant_without_a_line_is_told_where_somebody_uses_it(self):
        self.source("air/owners.blood", "priv const COMBAT_SIDES: [u64; 2] = [0x98, 0xa0]", "pub const Wing.STRIDE: u64 = 0x18", "pub const Wing.SIZE: u64 = 0x40", "priv const MASK: u64 = 0x100_0000",
                    "fn side(wing: u64, bytes: [u8]) -> u64 { wing + COMBAT_SIDES[1] + bytes[MASK].to_u64() }")
        side = ("air.COMBAT_SIDES", "0x98", "0x78", SEEN)
        self.table(side)

        def stays():
            return [line.split("\t")[1:] for line in self.left() if line.startswith("stays")]
        self.assertEqual(stays(), [["air/owners.blood:1", "air.COMBAT_SIDES", "0xa0"]])
        self.source("land/routes.blood", "fn behind(wing: u64, bytes: [u8]) -> u64 { wing + bytes[engine.air.Wing.STRIDE].to_u64() }")
        self.assertEqual(stays(), [["air/owners.blood:2", "air.Wing.STRIDE", "0x18"], ["air/owners.blood:1", "air.COMBAT_SIDES", "0xa0"]])
        (self.engine.parent / "collector/raw").mkdir(parents=True)
        (self.engine.parent / "collector/raw/wings.blood").write_text("fn all(wing: u64) -> u64 { wing + engine.air.Wing.SIZE }", encoding="utf-8")
        self.assertEqual(len(stays()), 3)
        self.table(side, ("air.COMBAT_SIDES", "0xa0", "0x80", SEEN), ("air.Wing.SIZE", "0x40", "0x40", SEEN), ("air.Wing.STRIDE", "0x18", "-", SEEN))
        self.assertEqual((stays(), [line for line in self.left() if line.startswith("ends")]), ([], ["ends\tland/routes.blood:1\tair.Wing.STRIDE"]))

    def test_what_is_left_is_named_with_its_place(self):
        self.state("priv const FLAGS_END: u64 = State.FLAGS.offset + 8", "priv const ROW: engine.memory.Shape<State> = engine.memory.Shape.new([engine.memory.Part { from: 0x70, length: 8 }])",
                   "priv const KEY: u32 = 0x105", "priv fn word(bytes: [u8], at: u64) -> u64 { std.bytes.load_u64_le(bytes, at) }",
                   "fn read(bytes: [u8], state: u64) {", "    let a = bytes[State.FLAGS.offset]", "    let b = word(bytes, State.OWNER.offset)", "    let c = std.bytes.load_u64_le(bytes, State.FLAGS.offset)",
                   "    let d = Vec.zeroed_u8(FLAGS_END)", "    let e = word(bytes, State.FLAGS.offset)", "    let f = engine.memory.read<u64>(state + State.FLAGS.offset)",
                   "    let g = engine.memory.read<u64>(state + 0x18) // 0x19", "}", "priv const GROUP: Group = Group { offset: 0x10, kind: exe.Rva { at: 0x20 } }",
                   "priv const ENDS: [u64; 2] = [State.FLAGS.offset, 8]", "fn other(bytes: [u8]) {", "    let at = State.FLAGS.offset", "    let h = bytes[at..ENDS[0]]", "}", "fn third(bytes: [u8], at: u64) { bytes[at] }",
                   *(f"priv const HEAD_{length}: engine.memory.Part = engine.memory.Part {{ from: 0, length: {length} }}" for length in (16, 32)))
        self.table(("world.State", "0xc8", "0xc8", SEEN))
        lines = self.left()
        self.assertEqual([line.split("\t")[1:] for line in lines if line.startswith("ends")],
                         [[f"world/state.blood:{at}", name] for at, name in [(14, "world.State.FLAGS"), (16, "world.State.FLAGS"), (17, "world.FLAGS_END"), (18, "world.State.FLAGS"), (26, "world.ENDS"), (26, "world.State.FLAGS")]])
        self.assertEqual([line.split("\t")[1:3] for line in lines if line.startswith("bare")], [["world/state.blood:10", "0x70"], ["world/state.blood:20", "0x18"], ["world/state.blood:22", "0x10"], ["world/state.blood:30", "32"]])

    def test_a_file_that_the_native_game_has_another_for_has_no_numbers(self):
        self.state()
        self.source("world/ring.blood", "priv const Node.NEXT: Field<Node, u64> = Field { offset: 0x8 }", "fn next(node: u64) -> u64 { node + 0x18 }")
        self.table()
        self.assertEqual((self.natives()["Node", 0x8], len([line for line in self.left() if line.startswith("bare")])), ((None, "unknown"), 1))
        self.source("world/ring.linux", "fn next(node: u64) -> u64 { node }")
        self.assertNotIn(("Node", 0x8), self.natives())
        self.assertEqual([line for line in self.left() if line.startswith("bare")], [])

    def test_numbers_that_fall_are_told_and_refuse_an_ordered_object(self):
        self.state()
        lines = [("world.State", "0x30", "0x20", SEEN), ("world.State", "0x38", "0x8", SEEN)]
        self.table(*lines)
        self.assertEqual([line for line in self.left() if line.startswith("falls")], ["falls\tworld.State: 0x30 is 0x20 in the native game, and 0x38 behind it is 0x8"])
        self.table(*lines, ("ordered", "world.State"))
        self.assertIn("whose numbers fall", self.refusal())

    def test_a_wrong_table_is_refused_with_its_line(self):
        self.state()
        good = ("world.State", "0x30", "0x20", SEEN)
        for lines, said in [
            ([good, good], "linux.tsv:3: world.State 0x30 stands twice"),
            ([good, ("world.State", "0x18", "0x8", SEEN)], "linux.tsv:3: world.State 0x18 stands twice or not in its sorted place"),
            ([("world.State", "0x30", "0x20", "between")], "linux.tsv:2: between is no place"),
            ([("world.State", "48", "0x20", SEEN)], "linux.tsv:2: this is no line of the table"),
            ([("world.State", "0x31", "0x20", SEEN)], "numbers that pkg/engine does not have: world.State 0x31"),
            ([("object", "world.Stat", "world.State")], "no such class or constant"),
            ([("ordered", "world.Stat")], "objects `ordered` that pkg/engine does not have: world.Stat"),
        ]:
            with self.subTest(said=said):
                self.table(*lines)
                self.assertIn(said, self.refusal())

    def test_the_real_table_fits_the_real_package(self):
        _, rows, known = linux.numbers(linux.blood.TREE / "pkg" / "engine")
        self.assertTrue(rows)
        self.assertEqual(known["Field", "world.Province", 0xc8], linux.Known(0xe8, "between"))

    def test_linux_native_ci_inputs_cover_all_local_imports(self):
        import ast, fnmatch, tomllib
        root = Path(__file__).resolve().parents[2]
        pipeline = tomllib.loads((root / "tools/ci.toml").read_text(encoding="utf-8"))
        job = next(j for j in pipeline["job"] if j["name"] == "linux-native")
        inputs = job["inputs"]
        search_dirs = [root / "tools/blood", root / "tools", root / "tools/local"]
        seen, todo = set(), [root / "tools/blood/linux_probe.py"]
        while todo:
            path = todo.pop()
            rel = path.relative_to(root).as_posix()
            if rel in seen:
                continue
            seen.add(rel)
            tree = ast.parse(path.read_text(encoding="utf-8"))
            names = []
            for node in ast.walk(tree):
                if isinstance(node, ast.Import):
                    names.extend(a.name.split(".")[0] for a in node.names)
                elif isinstance(node, ast.ImportFrom) and node.module:
                    names.append(node.module.split(".")[0])
            for name in names:
                for base in search_dirs:
                    cand = base / f"{name}.py"
                    if cand.is_file():
                        todo.append(cand)
                        break
        missing = [rel for rel in sorted(seen) if not any(fnmatch.fnmatch(rel, pat) for pat in inputs)]
        self.assertEqual(missing, [], f"linux-native CI inputs missing transitive imports: {missing}")


if __name__ == "__main__":
    unittest.main()
