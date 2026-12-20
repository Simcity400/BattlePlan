"""Targeted dev-app drawing, registration and rebuild-reach checks."""

from collections import defaultdict
from pathlib import Path
import runpy
import subprocess
import tempfile
import unittest
from unittest.mock import patch


TOOLS = Path(__file__).resolve().parent
drawing = runpy.run_path(str(TOOLS / "check-visual-drawing.py"))
build = runpy.run_path(str(TOOLS / "check-build-dependencies.py"))


class DevVisual(unittest.TestCase):
    def test_scan_finds_multiline_drawing_in_a_new_untracked_file_without_ripgrep(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            subprocess.run(["git", "init", "-q", str(root)], check=True)
            path = Path("crates/runtime/src/new.rs")
            (root / path).parent.mkdir(parents=True)
            (root / path).write_text("fn draw(b: &mut\n SceneBuilder) { b.rect(key, r, style); }")
            with patch("shutil.which", return_value=None):
                candidates = drawing["candidates"](root)
            self.assertIn(path, candidates)
            self.assertIn("move the drawing", drawing["check"](root, candidates, set(), {})[0])

    def test_production_drawing_signals_survive_line_breaks_but_ignore_input_comments_strings_and_tests(self):
        source = '''
        fn draw(ui: &mut egui::Ui, b: &mut SceneBuilder) {
            let _ = r##"MenuItem::new() /* literal */"##;
            /* SceneBuilder::new() /* nested */ */
            out.b
                .rect(key, bounds, fill);
            b.gradient(key, bounds, fill);
            scene.sector(Key::of(i), center, radii, angles, gap, ink);
            tree.new_leaf(style);
            let ink = cx.styles.frame;
            MenuItem :: new(name);
            ui.button(name);
        }
        #[cfg(test)]
        mod fixtures { fn example() { let _ = "}"; egui::Button::new("a"); } }
        fn route(e: egui::Event, bounds: scene_marks::Rect) { send(e, bounds); }
        '''
        kinds = [kind for kind, _, _ in drawing["sites"](source)]
        self.assertCountEqual(kinds, ["scene", "scene", "scene", "scene", "layout", "style", "egui", "egui", "menu"])

    def test_every_drawing_site_outside_a_leaf_primitive_or_separate_binary_fails(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            path = Path("crates/runtime/src/shell.rs")
            (root / path).parent.mkdir(parents=True)
            (root / path).write_text("ui.button(label);\nui.label(name);")
            self.assertEqual(drawing["check"](root, [path], {"runtime"}), [])
            first, second = drawing["check"](root, [path], set())
            self.assertIn("shell.rs:1", first)
            self.assertIn("shell.rs:2", second)
            self.assertIn("move the drawing to a registered visual leaf", second)
            self.assertEqual(drawing["check"](root, [path], set(), {"runtime"}), [])

    def test_a_drawing_primitive_is_exempt_only_while_it_reads_no_dataset_and_names_no_screen(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            source = root / "crates/kit/src/face.rs"
            source.parent.mkdir(parents=True)
            source.write_text('fn face(b: &mut SceneBuilder) { b.rect(key, r, style); let _ = "Every Country"; }\n'
                              '#[cfg(test)]\nmod tests { const SHOWN: &str = "Library"; }\n')
            path = source.relative_to(root)
            primitives, foundations = {"kit": "faces"}, {"values": "plain values"}
            graph = {"kit": {"values"}, "values": set(), "dataset": set(), "screens": set()}
            titles = {"LIBRARY": "Library"}
            problems = drawing["primitive_problems"]
            self.assertEqual(problems(root, graph, set(), set(), titles, primitives, foundations), [])
            self.assertEqual(drawing["check"](root, [path], set(), set(), {"kit"}), [])
            self.assertTrue(drawing["check"](root, [path], set()))
            graph["values"].add("dataset")
            self.assertIn("kit -> values -> dataset: a drawing primitive depends only on primitives and foundations",
                          "\n".join(problems(root, graph, set(), set(), titles, primitives, foundations)))
            graph["values"].clear()
            source.write_text(source.read_text().replace("Every Country", "Open the Library"))
            self.assertIn("face.rs:1: names the screen 'Library'", "\n".join(problems(root, graph, set(), set(), titles, primitives, foundations)))
            self.assertIn("not also a registered visual leaf", "\n".join(problems(root, graph, {"kit"}, set(), titles, primitives, foundations)))
            self.assertIn("gone: named in", "\n".join(problems(root, graph, set(), set(), titles, {**primitives, "gone": "?"}, foundations)))

    def test_registration_optimisation_and_intervening_crates_are_checked_independently(self):
        graph = {"app-dev": {"leaf", "dev-dylib-runtime"}, "dev-dylib-runtime": {"heavy"},
                 "heavy": set(), "leaf": set(), "shipping-app": {"leaf"}}
        profile = {"leaf": {"opt-level": 0}}
        check = build["visual_boundaries"]
        self.assertEqual(check(graph, {"leaf"}, profile), [])
        self.assertEqual(check(graph, {"leaf"}, profile, {"shipping-app"}), [])
        self.assertIn("app-dev -> leaf: app-dev links leaf; remove it from workspace.metadata.dev-app.separate", check(graph, {"leaf"}, profile, {"leaf"})[0])
        self.assertIn("names no workspace crate", check(graph, {"leaf"}, profile, {"gone"})[0])
        self.assertIn("register this editable crate", check(graph, set(), profile)[0])
        for wrong in ({}, {"leaf": {"opt-level": 1}}):
            self.assertIn("[profile.dev-app.package.leaf] opt-level = 0", check(graph, {"leaf"}, wrong)[0])
        graph["heavy"].add("leaf")
        self.assertIn("dev-dylib-runtime -> heavy -> leaf", "\n".join(check(graph, {"leaf"}, profile)))
        graph["heavy"].clear()
        graph["app-dev"].add("adapter")
        graph["adapter"] = {"leaf"}
        self.assertIn("adapter -> leaf", "\n".join(check(graph, {"adapter", "leaf"}, profile)))
        graph["app-dev"].remove("leaf")
        self.assertIn("link the registered visual crate directly from app-dev",
                      "\n".join(check(graph, {"adapter", "leaf"}, profile)))
        graph["native-world"] = {"adapter"}
        self.assertIn("native-world -> adapter: keep visual leaves out of heavy crates",
                      "\n".join(check(graph, {"adapter", "leaf"}, profile)))

    def test_app_side_crates_reach_engine_crates_only_through_the_leaves(self):
        graph = defaultdict(set, {
            "viewer-app": {"viewer"}, "viewer": {"replay-derive", "engine-executable"},
            "replay-derive": {"engine-native"}, "app-shell": {"viewer"},
            "recorder": {"engine-native"}, "engine-native": set(), "engine-executable": set(),
        })
        errors = "\n".join(build["check"](graph, graph))
        self.assertIn("viewer-app -> viewer -> replay-derive -> engine-native: the app", errors)
        self.assertIn("app-shell -> viewer -> replay-derive -> engine-native", errors)
        graph["replay-derive"].clear()
        self.assertNotIn("engine crates only through", "\n".join(build["check"](graph, graph)))
        graph["app-shell"].add("recorder")
        self.assertIn("app-shell -> recorder -> engine-native", "\n".join(build["check"](graph, graph)))

    def test_manifest_graph_includes_renamed_build_and_conditional_edges_but_excludes_test_only_reach(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "Cargo.toml").write_text('[workspace]\nmembers=["crates/*"]\n'
                                             '[workspace.dependencies]\npaint={package="leaf",path="crates/leaf"}\n')
            for name, spec in {"leaf": "", "app-dev": "[dependencies]\nheavy={path='../heavy'}\n",
                               "heavy": "[target.'cfg(all())'.build-dependencies]\npaint.workspace=true\n",
                               "tests-only": "[dev-dependencies]\npaint.workspace=true\n"}.items():
                folder = root / "crates" / name
                folder.mkdir(parents=True)
                (folder / "Cargo.toml").write_text(f'[package]\nname="{name}"\n' + spec)
            normal, all_targets = build["workspace_graph"](root)
            self.assertEqual(build["affected"](normal, "leaf"), ["app-dev", "heavy", "leaf"])
            self.assertEqual(all_targets["tests-only"], {"leaf"})

    def test_rebuild_summary_counts_shared_dependents_once_and_only_inside_each_product(self):
        graph = {
            "desktop": {"map", "details"}, "map": {"rows"}, "details": {"rows"},
            "recorder": {"rows", "hooks"}, "rows": set(), "hooks": set(),
        }
        self.assertEqual(list(build["rebuild_summary"](graph, ["desktop", "recorder"])), [
            "workspace: up to 5 of 6 possible rebuilds from rows",
            "desktop: up to 4 of 4 possible rebuilds from rows",
            "recorder: up to 2 of 3 possible rebuilds from hooks, rows",
        ])

    def test_link_feature_really_enables_the_group_and_its_members(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "Cargo.toml").write_text('[workspace.dependencies]\ngroup={package="dev-dylib-runtime",path="crates/dev-dylib-runtime"}\n')
            for name in ("app-dev", "dev-dylib-runtime"):
                (root / "crates" / name).mkdir(parents=True)
            app = root / "crates/app-dev/Cargo.toml"
            group = root / "crates/dev-dylib-runtime/Cargo.toml"
            app.write_text('[features]\nlink=["dep:group"]\n[dependencies]\ngroup={workspace=true,optional=true}\n')
            group.write_text('[lib]\ncrate-type=["dylib"]\n[features]\nlink=[]\n[dependencies]\nheavy={optional=true}\n')
            check = lambda visual=(): build["dylib_links"](root, {"app-dev", "dev-dylib-runtime"}, visual)
            errors = "\n".join(check())
            self.assertIn("enable group/link", errors)
            self.assertIn("enable dep:heavy", errors)
            app.write_text(app.read_text().replace("dep:group", "group/link"))
            group.write_text(group.read_text().replace("link=[]", 'link=["members"]\nmembers=["dep:heavy"]'))
            self.assertEqual(check(), [])
            app.write_text(app.read_text() + 'painter={package="leaf", optional=true}\n')
            self.assertIn("enable dep:painter", "\n".join(check({"leaf"})))
            app.write_text(app.read_text().replace('["group/link"]', '["group/link", "dep:painter"]'))
            self.assertEqual(check({"leaf"}), [])
            app.write_text(app.read_text().replace("painter={", "[build-dependencies]\npainter={"))
            self.assertIn("declare a normal dependency", "\n".join(check({"leaf"})))


if __name__ == "__main__":
    unittest.main()
