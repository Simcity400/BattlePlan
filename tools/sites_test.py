import importlib.util
import io
import os
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch


SPEC = importlib.util.spec_from_file_location("sites", Path(__file__).with_name("sites.py"))
sites = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(sites)

PACKAGE = """/// A site with no other occurrence.
pub const Sites.ALONE: exe.Rva = exe.Rva { at: 0x1_0000 }
/// `exe.Rva { at: 0x7_0000 }` in a doc is none.
pub const JOIN: Entry = Entry { name: "Join", rva: exe.Rva { at: 0x20 }, callers: [caller_at(0x21, "Ally")] }
priv fn change_at(name: str, at: u64) -> Site { Site { name: name.clone(), rva: exe.Rva { at } } }
priv fn caller_at(at: u64, route: str) -> Caller { Caller { rva: exe.Rva { at: at + 5 }, route: route.clone() } }
priv fn twice(mut out: Vec<Site>, place: u64) { out.push(change_at("Twice", place)) }
pub fn changes() -> [Site; 2] { [
    change_at("Daily", 0x40)
    // change_at("Never", 0x42)
    change_at("Weekly", 0x41)
] }
pub fn all(mut out: Vec<Site>) needs { exe.sites.Sites } fails { Refused } {
    twice(mut out, 0x50)
    let text = "exe.Rva { at: 0x51 }"
    let near = [exe.Rva { at: 0x52 }, exe.Rva { at: 0x53 }]
    let table = [0x54, 0x55]
}
test "a fixture" { assert at(exe.Rva { at: 0x60 }) == .None }
"""
HOOKS = """/// The hooks of a table.
FAMILY(sites, "the sites", OPTIONAL)
HOOK(add_war, sites, NO_MARKS, WRITES, BOTH, 0x70, u64, 2, (u64, u64))
TAP(weekly_seen, sites, NO_MARKS, LOOKS, NOTICE, 0x41)
"""


def written(version, *keys):
    """The text of generated.blood with (rva, name) as its keys."""
    spec = {name: [] for name in ("functions", "vtables", "data", "checks")}
    return sites.emit(spec | {"keys": [{"rva": rva, "name": name, "kind": "code", "index": 0} for rva, name in keys]}, version)


REFERENCE = sites.BUILDS[next(iter(sites.BUILDS))]


def labels(text):
    tokens = sites.source.lex(text)
    return {rva: label for rva, label, _, _ in sites.declarations(text, tokens, sites.makers_of([tokens]))}


class Layouts(unittest.TestCase):
    def test_layout_alternative_checks_a_leaf_constructor_through_its_caller(self):
        caller, constructor, table = 80, 120, 200
        code = bytearray(250)
        code[caller:caller + 5] = b"\xe8" + (constructor - caller - 5).to_bytes(4, "little")
        code[constructor:constructor + 8] = b"constructor"[:8]
        image = SimpleNamespace(
            img=code,
            ends={caller: caller + 10},
            by_len={10: [caller]},
            image_base=0,
            rtti=lambda: {(1, 0): [table]},
            section=lambda at: ".text" if 0 <= at < table else ".rdata",
            slot_count=lambda _: 1,
            u64=lambda _: 100,
            bounds=lambda at: (at, at + 8) if at == constructor else None,
            range_of=lambda _: None,
            analyse=lambda at, _: (
                [],
                [(1, 5, "rel", constructor)] if at == caller else [(0, 4, "rip", table)],
                [],
            ),
            i32=lambda at: int.from_bytes(code[at:at + 4], "little", signed=True),
            fingerprint_at=lambda at, length, mask: sites.fingerprint(code[at:at + length], mask),
        )
        spec = {
            "keys": [{"name": "manager", "rva": table, "kind": "vtable", "index": 0}],
            "vtables": [{"name": 1, "offset": 0, "slots": 1}],
        }
        pin = {"vtable": table, "functions": [{"caller": caller, "callee": constructor}]}
        with patch.object(sites, "site_record", return_value={"layouts": {"manager": pin}}):
            [alternative] = sites.layout_alternatives(spec, image, "new")
            witnesses = alternative["witnesses"]
            self.assertTrue(sites.layout_matches(image, table, witnesses))
            code[constructor + 7] ^= 1
            self.assertFalse(sites.layout_matches(image, table, witnesses))
            code[caller] = 0xe9
            with self.assertRaisesRegex(SystemExit, "no direct call"):
                list(sites.layout_alternatives(spec, image, "new"))

    def test_alternative_witnesses_release_only_their_own_veto(self):
        slots = {208: 100}
        image = SimpleNamespace(
            by_len={4: [80, 100]},
            image_base=0,
            rtti=lambda: {(1, 0): [200], (2, 0): [400]},
            section=lambda _: ".text",
            slot_count=lambda _: 2,
            u64=lambda address: slots.get(address, 0),
            fingerprint_at=lambda start, length, mask: start + length,
        )
        spec = {
            "functions": [{"unique": False, "from": []}],
            "vtables": [{"name": n, "offset": 0, "slots": 2, "witnesses": [0], "veto": True}
                        for n in (1, 2)],
            "data": [],
            "layout_alternatives": [{"vtable": 0, "witnesses": [
                {"len": 4, "hash": 84, "position_hash": sites.layout_position(80, 200)},
                {"len": 4, "hash": 104, "position_hash": sites.layout_position(100, 200), "slot": 1},
            ]}],
        }
        self.assertEqual(sites.locate(image, spec, False)[3], "constructor of vtable 1 changed")
        slots[208] = 80
        self.assertEqual(sites.locate(image, spec, False)[3], "constructor of vtable 0 changed")
        slots[208] = 100
        image.by_len[4] = [81, 100]
        image.fingerprint_at = lambda start, length, mask: 104 if start == 100 else 84
        self.assertEqual(sites.locate(image, spec, False)[3], "constructor of vtable 0 changed")
        image.by_len[4] = [80, 100]
        image.fingerprint_at = lambda start, length, mask: start + length + (start == 100)
        self.assertEqual(sites.locate(image, spec, False)[3], "constructor of vtable 0 changed")
        image.fingerprint_at = lambda start, length, mask: start + length
        image.slot_count = lambda _: 3
        self.assertEqual(sites.locate(image, spec, False)[3], "constructor of vtable 0 changed")

        image.slot_count = lambda _: 2
        unwitnessed = "no constructor witnesses its layout"
        for veto in (False, True):
            with self.subTest(veto=veto):
                for vtable in spec["vtables"]:
                    vtable.update(witnesses=[], veto=veto)
                slots[208] = 100
                _, tables, _, layout = sites.locate(image, spec, False)
                self.assertEqual(tables, {0: 200, 1: unwitnessed})
                self.assertIsNone(layout)
                slots[208] = 80
                _, tables, _, layout = sites.locate(image, spec, False)
                self.assertEqual(tables, dict.fromkeys((0, 1), unwitnessed))
                self.assertIsNone(layout)

    def test_layout_evidence_selects_one_of_the_keys_sharing_a_name(self):
        keys = [{"name": "effects", "rva": rva, "kind": "vtable", "index": i}
                for i, rva in enumerate((16, 32))]
        spec = {
            "keys": keys,
            "vtables": [{"name": name, "offset": 0, "slots": 1} for name in (1, 2)],
        }
        image = SimpleNamespace(
            ends={100: 104},
            image_base=0,
            rtti=lambda: {(1, 0): [200], (2, 0): [400]},
            section=lambda _: ".text",
            slot_count=lambda _: 1,
            u64=lambda _: 100,
            analyse=lambda *_: ([], [(0, 4, "rip", 200)], []),
            fingerprint_at=lambda *_: 5,
        )
        pin = {"vtable": 200, "functions": [100]}
        with patch.object(sites, "site_record", return_value={"layouts": {"0x10": pin}}):
            [alternative] = sites.layout_alternatives(spec, image, "new")
            self.assertEqual(alternative["vtable"], 0)
        with patch.object(sites, "site_record", return_value={"layouts": {"effects": pin}}):
            with self.assertRaisesRegex(SystemExit, "ambiguous layout key effects"):
                list(sites.layout_alternatives(spec, image, "new"))
        keys[0]["name"] = "selected"
        with patch.object(sites, "site_record", return_value={"layouts": {"0x10": pin, "selected": pin}}):
            with self.assertRaisesRegex(SystemExit, "duplicate layout evidence for selected"):
                list(sites.layout_alternatives(spec, image, "new"))


class CodeAlternatives(unittest.TestCase):
    def test_a_relocated_caller_checks_the_new_callee_without_reusing_its_old_layout(self):
        identity = bytes(range(32))
        spec = {
            "functions": [{"start": 12, "unique": True, "len": 24, "mask": [4], "hash": 1, "from": []},
                          {"start": 80, "unique": True, "len": 16, "mask": [], "hash": 2, "from": []}],
            "vtables": [], "data": [],
            "checks": [{"function": 0, "kind": "function", "index": 1, "field": 4, "end": 8}],
            "keys": [{"rva": 12, "index": 0, "kind": "code"}, {"rva": 80, "index": 1, "kind": "code"}],
            "build_evidence": [{"identity": identity.hex(), "build": "hotfix", "slots": [],
                                "functions": [[0, 33, 34, 0]], "callees": [[1, 28, 45, 46]]}],
        }
        hits = {(24, 34): [100], (28, 46): [200]}
        image = SimpleNamespace(matches=lambda length, mask, value: hits.get((length, value), []) if not mask else [],
                                rtti=lambda: {}, i32=lambda _: 92)
        def resolve(build=identity):
            return sites.resolve_keys(image, spec, False, build)
        self.assertEqual(resolve(), {12: 100, 80: "changed"})
        self.assertEqual(resolve(bytes(32))[12], "changed")
        hits[28, 46] = [200, 240]
        self.assertNotIsInstance(resolve()[12], int)
        hits[28, 46] = [240]
        self.assertNotIsInstance(resolve()[12], int)

    def test_alternate_code_requires_its_build_and_a_unique_exact_function(self):
        identity = bytes(range(32))
        pins = {"code_alternatives": [{
            "build": identity.hex(), "len": 40, "hash": 123, "head": 456,
            "sites": [[16, 20]],
        }]}
        image = SimpleNamespace(matches=lambda *args: [100] if args == (40, (), 123) else [])
        reference = {16: "changed", 18: "changed"}
        self.assertEqual(sites.apply_code_alternatives(image, pins, reference, bytes(32)), reference)
        self.assertEqual(sites.apply_code_alternatives(image, pins, reference, identity),
                         {16: 120, 18: "changed"})
        image.matches = lambda length, mask, fingerprint: [100, 200]
        self.assertEqual(sites.apply_code_alternatives(image, pins, reference, identity),
                         {16: "ambiguous alternate code", 18: "changed"})
        image.matches = lambda length, mask, fingerprint: []
        self.assertEqual(sites.apply_code_alternatives(image, pins, reference, identity),
                         {16: "changed alternate code", 18: "changed"})

    def test_short_reference_window_is_replaced_by_the_matching_alternate(self):
        identity = bytes(range(32))
        spec = {
            "keys": [{"rva": 16, "name": "setter", "kind": "code", "index": 0}],
            "functions": [{"start": 16, "len": 7, "tail": 9, "tail_mask": [], "tail_hash": 0}],
            "code_alternatives": [{
                "build": identity.hex(), "len": 40, "hash": 123, "sites": [[16, 0]],
            }],
        }
        image = SimpleNamespace(img=bytes(200), matches=lambda *_: [120])
        with patch.object(sites, "locate", return_value=([100], [], [], None)):
            self.assertEqual(sites.report(image, spec, {16: 100}, False)[3], {16})
            self.assertEqual(sites.report(image, spec, {16: 120}, False, identity)[3], set())
            for hits in ([], [120, 140]):
                with self.subTest(hits=hits):
                    image.matches = lambda *_: hits
                    self.assertEqual(sites.report(image, spec, {16: 100}, False, identity)[3], {16})


class Declarations(unittest.TestCase):
    def test_each_site_takes_its_own_declaration_label(self):
        self.assertEqual(labels(PACKAGE), {0x10000: "ALONE", 0x20: "Join", 0x21: "Join", 0x40: "Daily", 0x41: "Weekly",
                                           0x50: "all", 0x52: "all", 0x53: "all"})

    def test_the_tables_hold_every_field_in_its_place(self):
        edge = {"via": "field", "from": 3, "field": 4, "end": 5}
        spec = {
            "functions": [{"start": 1, "len": 2, "head": 3, "hash": 4, "mask": [5], "tail": 6, "tail_hash": 7, "tail_mask": [8, 9],
                           "pdata": True, "unique": True, "from": [edge]}],
            "vtables": [{"name": 1, "offset": 2, "slots": 3, "witnesses": [0], "veto": True}],
            "data": [{"section": ".data", "from": [{"via": "slot", "from": 1, "slot": 2}, {"via": "after", "from": 6, "delta": 7}]}],
            "checks": [{"function": 0, "kind": "inside", "field": 1, "end": 2, "index": 3, "offset": 4}],
            "keys": [{"rva": 16, "name": "a::B", "kind": "vtable", "index": 9}],
        }
        rows, names = sites.tables(spec)
        self.assertEqual(sites.struct.unpack("<3Q5I5H2x", rows["FUNCTIONS"]), (3, 4, 7, 1, 2, 0, 1, 0, 1, 2, 1, 6, 3))
        self.assertEqual(sites.struct.unpack("<2H2I2H2I2H2I", rows["EDGES"]), (0, 3, 4, 5, 1, 1, 2, 0, 2, 6, 7, 0))
        self.assertEqual(sites.struct.unpack("<I2H", rows["GLOBALS"]), (1, 2, 2))
        self.assertEqual(sites.struct.unpack("<2H4I", rows["CHECKS"]), (0, 4, 1, 2, 3, 4))
        self.assertEqual((sites.KEY_ROW.unpack(rows["KEYS"]), names), ((16, 0, 4, 1, 9), "a::B"))
        spec["checks"][0]["function"] = 70000
        with self.assertRaises(sites.struct.error):
            sites.tables(spec)

    def test_the_builds_with_checked_layouts_are_read_from_blood(self):
        with tempfile.TemporaryDirectory() as root:
            locate, build = Path(root, "locate.blood"), Path(root, "build.blood")
            locate.write_text("\npub fn is_layout_checked(sha256: [u8; 32]) -> bool {\n    sha256 == exe.build.ONE.exe_sha256\n}\n", encoding="utf-8")
            build.write_text('\npub const ONE: Build = Build {\n    version: "1"\n    exe_sha256: b"\\x01a"\n}\n'
                             'pub const TWO: Build = Build {\n    exe_sha256: b"\\x02b"\n}\n', encoding="utf-8")
            with patch.object(sites, "LOCATE", str(locate)), patch.object(sites, "BUILD", str(build)):
                self.assertEqual(sites.layout_checked(), {b"\x01a"})
                build.write_text("", encoding="utf-8")
                with self.assertRaises(SystemExit):
                    sites.layout_checked()

    def test_published_names_are_read_from_the_generated_locator(self):
        with tempfile.TemporaryDirectory() as root:
            output = Path(root, "generated.blood")
            output.write_text(written(REFERENCE, (0x20, "sites::JoinWar"), (0x21, "sites::Caller")), encoding="utf-8")
            with patch.object(sites, "OUTPUT", str(output)):
                self.assertEqual(sites.published_names(), {0x20: "sites::JoinWar", 0x21: "sites::Caller"})

    def test_names_published_for_an_earlier_reference_move_with_their_sites(self):
        with tempfile.TemporaryDirectory() as root:
            output = Path(root, "generated.blood")
            output.write_text(written("1.0", (0x10, "sites::Append"), (0x20, "sites::Destroy"), (0x30, "sites::Lost")), encoding="utf-8")
            with patch.object(sites, "OUTPUT", str(output)), patch.object(sites, "BUILDS", {"new": "2.0", "old": "1.0"}):
                with patch.object(sites, "addresses", return_value={0x10: 0x20, 0x20: 0x28}), self.assertRaises(SystemExit):
                    sites.published_names()
                with patch.object(sites, "addresses", return_value={0x10: 0x20, 0x20: 0x20, 0x30: 0x38}), self.assertRaises(SystemExit):
                    sites.published_names()
                with patch.object(sites, "addresses", return_value={0x10: 0x20, 0x20: 0x28, 0x30: 0x38}):
                    self.assertEqual(sites.published_names(),
                                     {0x20: "sites::Append", 0x28: "sites::Destroy", 0x38: "sites::Lost"})

    def test_a_promotion_names_every_published_site_left_without_a_key(self):
        with patch.object(sites, "published_names", return_value={0x20: "sites::Append", 0x28: "sites::Destroy"}):
            self.assertEqual(sites.unplaced({0x20: "sites::Append"}), ["sites::Destroy"])
            self.assertEqual(sites.unplaced({0x20: "sites::Append", 0x28: "sites::Destroy"}), [])

    def test_a_failed_publication_restores_the_outputs_already_replaced(self):
        with tempfile.TemporaryDirectory() as root:
            first, second = Path(root, "generated.blood"), Path(root, "spec.json")
            first.write_text("old locator", encoding="utf-8")
            second.write_text("old spec", encoding="utf-8")
            replace = os.replace

            def refuse_the_spec(source, destination):
                if Path(destination) == second:
                    raise PermissionError("spec.json is in use")
                replace(source, destination)

            with patch.object(sites.os, "replace", side_effect=refuse_the_spec), self.assertRaises(PermissionError):
                sites.replace_files([(str(first), "new locator"), (str(second), "new spec")])
            self.assertEqual((first.read_text(encoding="utf-8"), second.read_text(encoding="utf-8")),
                             ("old locator", "old spec"))
            self.assertEqual(sorted(p.name for p in Path(root).iterdir()), ["generated.blood", "spec.json"])

    def test_a_promoted_reference_compares_other_builds_through_its_relocation(self):
        with tempfile.TemporaryDirectory() as root:
            executable = Path(root, "game.exe")
            executable.write_bytes(b"build")
            spec = {"keys": [], "vtables": []}
            seen = {}
            recorded = {"new": {0x10: 0x20, 0x11: 0x21}, "other": {0x10: 0x30, 0x99: 0x40}}

            def report(image, spec, expected, checked, identity=None):
                seen[image] = expected
                return {}, [], set(), set()

            builds = {"new": "3.0", "old": "2.0", "other": "1.0"}
            images = {build: build + " image" for build in builds}
            with (patch.object(sites, "BUILDS", builds), patch.object(sites, "report", side_effect=report),
                  patch.object(sites, "addresses", side_effect=lambda build: recorded.get(build, {})),
                  patch.object(sites, "source_keys", return_value={}), patch.object(sites, "exe", return_value=str(executable)),
                  patch.object(sites, "layout_checked", return_value=set()), patch.object(sites, "EXPECTED_WITHHELD", {}),
                  patch("sys.stdout", io.StringIO())):
                sites.verify(spec, images, "new", written=False, promoted_from="old")
                self.assertEqual(seen, {"new image": None, "old image": {0x20: 0x10, 0x21: 0x11}, "other image": {0x20: 0x30}})
                sites.verify(spec, images, "new", written=False)
                self.assertEqual(seen, {"new image": None, "old image": {}, "other image": recorded["other"]})

    def test_expected_refusals_name_one_key_in_the_new_reference_through_a_promotion(self):
        with tempfile.TemporaryDirectory() as root:
            executables = {}
            for build in ("new", "old"):
                executables[build] = Path(root, build + ".exe")
                executables[build].write_bytes(build.encode())
            spec = {"keys": [{"rva": 0x28, "name": "sites::Shared", "kind": "code"},
                             {"rva": 0x30, "name": "sites::Shared", "kind": "code"}], "vtables": []}
            withheld = {"new image": set(), "old image": {0x28}}
            builds = {"new": "2.0", "old": "1.0"}
            moved = {}
            with (patch.object(sites, "BUILDS", builds), patch.object(sites, "addresses", side_effect=lambda build: moved),
                  patch.object(sites, "report", side_effect=lambda image, *_: ({}, [], withheld[image], set())),
                  patch.object(sites, "source_keys",
                               return_value={0x28: ("sites::Shared", "", 1), 0x30: ("sites::Shared", "", 2)}),
                  patch.object(sites, "exe", side_effect=lambda build: str(executables[build])),
                  patch.object(sites, "layout_checked", return_value={sites.digest(str(executables["new"]))}),
                  patch("sys.stdout", io.StringIO())):
                images = {"new": "new image", "old": "old image"}
                with patch.object(sites, "EXPECTED_WITHHELD", {"old": {0x28: ("sites::Shared", "its code changed")}}):
                    self.assertFalse(sites.verify(spec, images, "new", written=False))
                with patch.object(sites, "EXPECTED_WITHHELD", {"old": {0x30: ("sites::Shared", "its code changed")}}):
                    self.assertTrue(sites.verify(spec, images, "new", written=False))
                with patch.object(sites, "EXPECTED_WITHHELD", {"old": {0x28: ("sites::Gone", "renamed away")}}):
                    self.assertTrue(sites.verify(spec, images, "new", written=False))
                moved.update({0x10: 0x28, 0x18: 0x30})
                with patch.object(sites, "EXPECTED_WITHHELD", {"old": {0x28: ("sites::Shared", "its code changed")}}):
                    self.assertFalse(sites.verify(spec, images, "new", written=False, promoted_from="old"))
                    self.assertFalse(sites.verify(spec, images, "new", written=False))
                with patch.object(sites, "EXPECTED_WITHHELD", {"old": {0x10: ("sites::Shared", "its code changed")}}):
                    self.assertTrue(sites.verify(spec, images, "new", written=False, promoted_from="old"))

    def test_an_alternate_layout_build_checks_named_refusals_and_short_windows(self):
        keys = [{"rva": rva, "name": name, "kind": "code"} for rva, name in
                [(1, "changed"), (2, "changed"), (3, "shared"), (4, "shared")]]
        spec = {"keys": keys, "vtables": []}
        results = ({}, [], {1, 2}, {3})
        with (patch.object(sites, "BUILDS", {"old": "1.0"}),
              patch.object(sites, "LAYOUT_BUILDS", {"new": "2.0"}),
              patch.object(sites, "EXPECTED_WITHHELD", {}),
              patch.object(sites, "EXPECTED_RELOCATION_GAPS", {"new": ["changed", "changed"]}),
              patch.object(sites, "EXPECTED_SHORT_WINDOWS", {"new": {3: "shared"}}),
              patch.object(sites, "addresses", return_value={}),
              patch.object(sites, "source_keys", return_value={}),
              patch.object(sites, "exe", side_effect=lambda build: build),
              patch.object(sites, "digest", side_effect=lambda build: build),
              patch.object(sites, "layout_checked", return_value={"old"}),
              patch.object(sites, "report", side_effect=lambda image, *_:
                           results if image == "new" else ({}, [], set(), set())),
              patch("sys.stdout", io.StringIO()) as output):
            images = {"old": "old", "new": "new"}
            self.assertFalse(sites.verify(spec, images, "old", written=False))
            self.assertIn("2.0 (new), layouts by witnesses", output.getvalue())
            self.assertEqual(output.getvalue().count("withholds changed"), 2)
            self.assertIn("shared (0x3) has fewer than 16", output.getvalue())
            results = ({}, [], {1, 4}, {3})
            self.assertTrue(sites.verify(spec, images, "old", written=False))
            results = ({}, [], {1, 2}, {4})
            self.assertTrue(sites.verify(spec, images, "old", written=False))

    def test_a_missing_or_truncated_generated_locator_is_refused_rather_than_renaming_sites(self):
        with tempfile.TemporaryDirectory() as root:
            whole = written(REFERENCE, (0x20, "sites::JoinWar"), (0x21, "sites::Caller"))
            for name, text in (("missing", None), ("empty", ""), ("cut", whole[:whole.index("const NAMES")]), ("shorter", whole.replace("[u8; 32]", "[u8; 48]"))):
                output = Path(root, name + ".blood")
                if text is not None:
                    output.write_text(text, encoding="utf-8")
                with patch.object(sites, "OUTPUT", str(output)), self.assertRaises(SystemExit):
                    sites.published_names()

    def test_published_names_win_and_new_keys_take_their_labels(self):
        with tempfile.TemporaryDirectory() as root:
            package = Path(root, "pkg", "engine", "x")
            package.mkdir(parents=True)
            (package / "sites.blood").write_text(PACKAGE, encoding="utf-8")
            (package / "sites_tests.blood").write_text("fn fixture() -> exe.Rva { exe.Rva { at: 0x61 } }\n", encoding="utf-8")
            (package / "hooks.def").write_text(HOOKS, encoding="utf-8")
            output = Path(root, "generated.blood")
            output.write_text(written(REFERENCE, (0x20, "sites::JoinWar")), encoding="utf-8")
            with patch.object(sites, "ROOT", root), patch.object(sites, "OUTPUT", str(output)):
                keys = sites.source_keys()
        self.assertEqual({rva: name for rva, (name, _, _) in keys.items()}, {
            0x10000: "sites::ALONE", 0x20: "sites::JoinWar", 0x21: "sites::Join", 0x40: "sites::Daily", 0x41: "sites::Weekly",
            0x50: "sites::all", 0x52: "sites::all", 0x53: "sites::all", 0x70: "x::add_war",
        })
        self.assertEqual(keys[0x21][1:], ("pkg/engine/x/sites.blood", 4))


if __name__ == "__main__":
    unittest.main()
