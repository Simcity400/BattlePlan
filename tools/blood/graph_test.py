"""Packages and who stands on whom, without the compiler: python tools/blood/graph_test.py"""
from pathlib import Path
import sys
import tempfile
import unittest

sys.path[:0] = [str(Path(__file__).resolve().parent)]

import graph
from tickets import Refused

ROOT = Path(__file__).resolve().parents[2]


def dep(name, more=""):
    return f'Dep {{ name: "{name}"{more} }}'


class Graph(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.write("workspace.blood", '/// Ours.\nWorkspace { members: ["pkg/*", "apps/*", "apps/parity/*"] }\n')
        self.package("pkg/sys", "sys")
        self.package("pkg/record", "record", deps=[dep("uint", ", source: .Blood"), dep("sys", ", caps: [.Fs, .Net], allow_ffi: true")], tests=True)
        self.package("pkg/map", "map", deps=[dep("record")])
        self.package("pkg/signer", "signer", test_deps=[dep("record")])
        self.package("apps/battleplan", "battleplan", deps=[dep("map"), dep("wide", ', source: .Path { path: "../../pkg/wide" }')])
        self.package("pkg/wide", "wide")
        self.package("apps/parity/K7", "parity_k7", deps=[dep("signer")])

    def write(self, path, text):
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_text(text, encoding="utf-8")

    def package(self, folder, name, deps=(), test_deps=(), tests=False):
        lists = "".join(f"    {kind}: [{', '.join(listed)}]\n" for kind, listed in (("deps", deps), ("test_deps", test_deps)) if listed)
        self.write(f"{folder}/package.blood", f'/// What it is: Dep {{ name: "nobody" }}.\nPackage {{\n    name: "{name}"\n    // Dep {{ name: "gone" }}\n    caps: [.Fs]\n{lists}}}\n')
        if tests:
            self.write(f"{folder}/rows/rows_tests.blood", 'test "x" {}\n')

    def test_who_stands_on_whom(self):
        found = graph.packages(self.root)
        self.assertEqual(sorted(found), ["battleplan", "map", "parity_k7", "record", "signer", "sys", "wide"])
        self.assertEqual((found["record"].folder, found["record"].deps, found["record"].has_tests), ("pkg/record", {"sys"}, True))
        self.assertEqual((found["signer"].deps, found["signer"].test_deps, found["map"].has_tests), (frozenset(), {"record"}, False))
        self.assertEqual(graph.below(found, {"battleplan"}), {"battleplan", "map", "record", "sys", "wide"})
        self.assertEqual(graph.below(found, {"signer"}), {"signer"}, "what only tests need is not built into a program")
        self.assertEqual(graph.above(found, {"record"}), {"record", "map", "battleplan", "signer"}, "a package whose tests stand on it, and no further")
        self.assertEqual(graph.above(found, {"wide"}), {"wide", "battleplan"})
        with self.assertRaisesRegex(Refused, "nobody"):
            graph.below(found, {"nobody"})

    def test_a_package_with_only_inline_tests_is_still_scheduled(self):
        self.write("pkg/map/layers.blood", 'namespace map\ntest "empty" {}\n')
        self.assertTrue(graph.packages(self.root)["map"].has_tests)

    def test_an_inline_target_attribute_does_not_hide_the_only_test(self):
        self.write("pkg/map/layers.blood", 'namespace map\n@target(os: "windows") test "empty" {}\n')
        self.assertTrue(graph.packages(self.root)["map"].has_tests)

    def test_a_folder_of_ours_may_be_called_build_and_what_builds_leave_is_passed_over(self):
        for path, generated in (("pkg/exe/build/build.blood", False), ("pkg/build/package.blood", False), ("build/release/a.blood", True), ("pkg/a/.blood-fresh/b.blood", True), ("apps/a/node_modules/c.blood", True)):
            self.assertEqual(graph.is_generated(Path(path)), generated, path)

    def test_a_path_belongs_to_the_deepest_package(self):
        self.package("pkg/record/inner", "never a member")
        found = graph.packages(self.root)
        self.assertNotIn("never a member", found)
        self.assertEqual(graph.owner(found, "pkg/record/rows/rows.blood"), "record")
        self.assertEqual(graph.owner(found, "apps/parity/K7/main.blood"), "parity_k7")
        self.assertIsNone(graph.owner(found, "pkg/readme"))
        self.assertIsNone(graph.owner(found, "docs/x.md"))

    def test_a_manifest_that_cannot_be_read_is_refused_by_its_path(self):
        for text, why in (("Package { caps: [] }", "no `Package"), ('Package { name: "bad", deps: [Dep { source: .Blood }] }', "without a name"),
                          ('Package { name: "bad", deps: [Dep { name: "sys" }', "not closed"), ('Package { name: "bad", deps: [Dep { name: "gone" }] }', "stands on gone"),
                          ('Package { name: "sys" }', "one name, sys")):
            with self.subTest(text=text), self.assertRaisesRegex(Refused, f"pkg/zbad/package.blood.*{why}"):
                self.write("pkg/zbad/package.blood", text)
                graph.packages(self.root)

    def test_the_repository_itself_is_read(self):
        found = graph.packages(ROOT)
        self.assertIn("sys", graph.below(found, {"record"}))
        self.assertIn("battleplan_cli", graph.above(found, {"sys"}))
        self.assertEqual(graph.owner(found, f"{found['record'].folder}/rows/rows.blood"), "record")
        self.assertTrue(found["record"].has_tests)


if __name__ == "__main__":
    unittest.main()
