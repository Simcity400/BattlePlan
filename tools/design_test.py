"""Tests for tools/design.py: python tools/design_test.py"""

import contextlib
import difflib
import importlib.util
import io
import json
import os
import re
import shutil
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("design", os.path.join(ROOT, "tools", "design.py"))
design = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(design)


def run(root, command):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        code = design.main([command, "--root", str(root)])
    return code, out.getvalue()


class Design(unittest.TestCase):
    def copy(self, temp):
        root = Path(temp)
        shutil.copytree(ROOT / "design", root / "design")
        (root / design.OUTPUT).parent.mkdir(parents=True)
        shutil.copy(ROOT / design.OUTPUT, root / design.OUTPUT)
        return root

    def edit(self, root, name, change):
        path = root / "design" / name
        data = json.loads(path.read_text(encoding="utf-8"))
        change(data)
        path.write_text(json.dumps(data, indent=1), encoding="utf-8")

    def test_the_committed_module_matches_the_design_source(self):
        self.assertEqual(run(ROOT, "check")[0], 0)

    def test_one_edited_value_changes_one_generated_line_and_check_fails_until_generated(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            before = (root / design.OUTPUT).read_text(encoding="utf-8").splitlines()
            tokens = json.loads((root / "design" / "tokens.json").read_text(encoding="utf-8"))
            old = next(s for s in tokens["space"] if s["role"] == "space-md")["value"]
            new = old + 1
            self.edit(root, "tokens.json", lambda t: next(s for s in t["space"] if s["role"] == "space-md").update(value=new))
            code, out = run(root, "check")
            self.assertEqual(code, 1)
            self.assertIn("run python tools/design.py generate", out)
            self.assertEqual(run(root, "generate")[0], 0)
            after = (root / design.OUTPUT).read_text(encoding="utf-8").splitlines()
            changed = [l for l in difflib.unified_diff(before, after, lineterm="", n=0) if l[:1] in "+-" and l[:3] not in ("+++", "---")]
            self.assertEqual(changed, [f"-            md: scale.px({float(old)!r}),", f"+            md: scale.px({float(new)!r}),"])
            self.assertEqual(run(root, "check")[0], 0)

    def test_a_reference_to_a_missing_role_is_refused_by_name(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            self.edit(root, "tokens.json", lambda t: t["colour"][0].update(dark="=nothing"))
            code, out = run(root, "check")
            self.assertEqual(code, 1)
            self.assertIn("names nothing", out)
            shutil.copy(ROOT / "design" / "tokens.json", root / "design" / "tokens.json")
            self.edit(root, "family-styles.json", lambda s: s["table"].update(nameFont="type-bodyy"))
            code, out = run(root, "check")
            self.assertEqual(code, 1)
            self.assertIn("type-bodyy", out)

    def test_a_cycle_between_roles_is_refused(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)

            def cycle(t):
                roles = {c["role"]: c for c in t["colour"]}
                for role, other in (("hairline", "grid"), ("grid", "hairline")):
                    roles[role].update(dark=f"={other}", light=f"={other}")
                    roles[role].pop("derive", None)

            self.edit(root, "tokens.json", cycle)
            code, out = run(root, "check")
            self.assertEqual(code, 1)
            self.assertIn("cycle", out)

    def refused(self, root, name, change, *needles):
        self.edit(root, name, change)
        code, out = run(root, "check")
        self.assertEqual(code, 1, out)
        for needle in needles:
            self.assertIn(needle, out)
        shutil.copy(ROOT / "design" / name, root / "design" / name)

    def test_no_opacity_changes_with_scale_and_a_unit_word_ends_its_key(self):
        scaled = [l.strip() for l in design.render(ROOT).splitlines() if re.search(r"opacity\w*: .*scale", l)]
        self.assertEqual(scaled, [])
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            self.refused(root, "family-styles.json", lambda s: s["flow"].update(edgeOpacityHover=0.5), "flow.edgeOpacityHover", "Opacity")
            self.refused(root, "family-styles.json", lambda s: s["flow"].update(opacityHover=0.5), "flow.opacityHover", "Opacity")

    def test_a_size_that_must_take_up_space_is_refused_at_zero_or_below(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            self.refused(root, "family-styles.json", lambda s: s["bars"]["rowHeight"].update(normal=0), "bars.rowHeight")
            self.refused(root, "family-styles.json", lambda s: s["frame"].update(headerHeight=-36), "frame.headerHeight")
            self.refused(root, "family-styles.json", lambda s: s["frame"].update(chevronSize=[4, 0]), "frame.chevronSize")
            self.refused(root, "tokens.json", lambda t: next(e for e in t["space"] if e["role"] == "space-md").update(value=0), "space.space-md")
            self.refused(root, "tokens.json", lambda t: t["type"][0].update(line=0), "type.type-figure-hero")
            self.refused(root, "family-styles.json", lambda s: s["bars"].update(flagRadius=-1), "bars.flagRadius")
            self.refused(root, "tokens.json", lambda t: next(e for e in t["radius"] if e["role"] == "radius-mark").update(value=-1), "radius.radius-mark")
            self.refused(root, "tokens.json", lambda t: next(e for e in t["stroke"] if e["role"] == "stroke-axis").update(value=-1), "stroke.stroke-axis")
            self.refused(root, "tokens.json", lambda t: next(e for e in t["stroke"] if e["role"] == "stroke-hairline").update(value=-1), "stroke.stroke-hairline")
            self.edit(root, "tokens.json", lambda t: next(e for e in t["radius"] if e["role"] == "radius-mark").update(value=0))
            self.edit(root, "tokens.json", lambda t: next(e for e in t["stroke"] if e["role"] == "stroke-axis").update(value=0))
            self.edit(root, "family-styles.json", lambda s: (s["bars"].update(flagRadius=0), s["frame"].update(spinnerStroke=0)))
            code, out = run(root, "generate")
            self.assertEqual(code, 0, out)

    def test_an_alpha_outside_zero_to_one_and_a_translucent_theme_input_are_refused(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            glow = lambda t: next(e for e in t["colour"] if e["role"] == "backdrop-glow-a")
            self.refused(root, "tokens.json", lambda t: glow(t).update(dark="=accent/1.6"), "colour.backdrop-glow-a.dark", "1.6")
            self.refused(root, "tokens.json", lambda t: glow(t).update(dark="=accent/1..6"), "colour.backdrop-glow-a.dark", "1..6")
            hatch = lambda t: next(e for e in t["colour"] if e["role"] == "missing-hatch")
            self.refused(root, "tokens.json", lambda t: hatch(t).update(dark="rgba(10,20,30,0..5)"), "colour.missing-hatch.dark", "0..5")
            self.refused(root, "tokens.json", lambda t: t["themeInputs"]["dark"].update(accent="rgba(10,20,30,0.5)"), "themeInputs.dark.accent", "opaque")


    def test_a_role_a_family_binds_as_text_or_a_fill_is_gated_as_one(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            unseen = {"group": "Text", "role": "unseen", "use": "test", "dark": "rgba(0,0,0,0)", "light": "rgba(0,0,0,0)", "derive": {"keep": "fixed"}}
            self.edit(root, "tokens.json", lambda t: t["colour"].append(unseen))
            self.edit(root, "family-styles.json", lambda s: (s["legend"].update(ink="unseen"), s["meter"].update(fill="unseen")))
            self.assertEqual(run(root, "generate")[0], 0)
            lines = (root / design.OUTPUT).read_text(encoding="utf-8").splitlines()
            gated = {l.split(":")[0].strip(): l for l in lines if l.strip().startswith(("text_roles:", "mark_roles:"))}
            self.assertIn("ColourRole::Unseen", gated["text_roles"])
            self.assertIn("ColourRole::Unseen", gated["mark_roles"])

    def test_a_translucent_canvas_or_floor_target_is_refused_by_name(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            role = lambda t, name: next(e for e in t["colour"] if e["role"] == name)
            self.refused(root, "tokens.json", lambda t: role(t, "surface-canvas").update(dark="=canvas/0"), "glass.backdrop.canvas", "surface-canvas", "translucent in dark")
            self.refused(root, "tokens.json", lambda t: role(t, "accent").update(light="=accent/0.8"), "colour.text-on-accent.light", "accent", "translucent")

    def test_a_value_the_rust_side_cannot_hold_is_refused_by_name(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            self.refused(root, "family-styles.json", lambda s: s["legend"].update(ink="invisible-typo"), "legend.ink", "invisible-typo", "ColourRole")
            self.refused(root, "family-styles.json", lambda s: s["frame"].update(heldOpacity=1.5), "frame.heldOpacity", "0 to 1")
            self.refused(root, "tokens.json", lambda t: t["blur"][0].update(value=-1), "blur.blur-panel")
            self.refused(root, "tokens.json", lambda t: t["type"][0].update(weight=65536), "type.type-figure-hero", "u16")
            self.refused(root, "tokens.json", lambda t: t["diverging"].update(dark=t["diverging"]["dark"][:1], light=t["diverging"]["light"][:1]), "diverging", "two steps")
            self.refused(root, "tokens.json", lambda t: t["series"].update(dark=[], light=[]), "series", "at least one")

    def test_an_authored_decimal_is_kept_as_written(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            glow = lambda t: next(e for e in t["colour"] if e["role"] == "backdrop-glow-a")
            self.edit(root, "tokens.json", lambda t: glow(t).update(dark="=accent/0.00001"))
            path = root / "design" / "tokens.json"
            path.write_text(re.sub(r"\"contrastRange\": \[\s*50,", "\"contrastRange\": [50.00000001,", path.read_text(encoding="utf-8")), encoding="utf-8")
            code, out = run(root, "generate")
            self.assertEqual(code, 0, out)
            generated = (root / design.OUTPUT).read_text(encoding="utf-8")
            self.assertIn("alpha: Some(0.00001)", generated)
            self.assertIn("CONTRAST_RANGE: (f64, f64) = (50.00000001, 100.0)", generated)

    def test_references_that_cross_between_modes_resolve_in_each_mode_s_own_order(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)

            fixed = {"keep": "fixed"}
            first = {"group": "Test", "role": "cross-a", "use": "test", "dark": "=cross-b", "light": "#808080", "derive": {"light": fixed}}
            second = {"group": "Test", "role": "cross-b", "use": "test", "dark": "#808080", "light": "=cross-a", "derive": {"dark": fixed}}
            self.edit(root, "tokens.json", lambda t: t["colour"].extend([first, second]))
            code, out = run(root, "generate")
            self.assertEqual(code, 0, out)
            dark, light = [l for l in (root / design.OUTPUT).read_text(encoding="utf-8").split("pub(crate) const RESOLVE_ORDER:")[1].splitlines()[1:3]]
            self.assertLess(dark.index("CrossB"), dark.index("CrossA"))
            self.assertLess(light.index("CrossA"), light.index("CrossB"))
            self.refused(root, "tokens.json", lambda t: next(e for e in t["colour"] if e["role"] == "cross-a").update(light="=cross-b", derive=None), "cycle in light", "cross-a", "cross-b")

    def test_a_value_of_the_wrong_shape_is_refused_by_the_schema_by_name(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            follower = lambda t, name: next(e for e in t["followers"] if e["role"] == name)
            motion = lambda t, name: next(e for e in t["motion"] if e["role"] == name)
            cases = [
                ("family-styles.json", lambda s: s["legend"].update(ink=12), ("legend.ink", "ColourRole")),
                ("family-styles.json", lambda s: s["frame"].update(heldOpacity=[0.5]), ("frame.heldOpacity",)),
                ("family-styles.json", lambda s: s["bars"].update(colour="self"), ("bars.colour", "self")),
                ("family-styles.json", lambda s: s["frame"].update(headerHieght=36), ("frame.headerHieght", "not a key")),
                ("family-styles.json", lambda s: s["table"].update(textMinWidth=s["table"]["textMaxWidth"] + 1), ("table.textMinWidth", "table.textMaxWidth")),
                ("family-styles.json", lambda s: s["timeChart"].update(yearStepRatios=[0.1, 2, 5, 10, 20, 50]), ("timeChart.yearStepRatios",)),
                ("family-styles.json", lambda s: s["timeChart"].update(dayStepRatios=[1, 2, 3, 5, 7]), ("timeChart.dayStepRatios", "6")),
                ("family-styles.json", lambda s: s["frame"].update(headerHeight=1e-46), ("frame.headerHeight",)),
                ("tokens.json", lambda t: t["stroke"][0].update(device="true"), ("stroke.stroke-hairline.device", "true or false")),
                ("tokens.json", lambda t: follower(t, "rank-follower").update(bogus=1), ("followers.rank-follower.bogus", "not a key")),
                ("tokens.json", lambda t: t["spring"].update(omegaSettle=-1), ("spring.omegaSettle",)),
                ("tokens.json", lambda t: follower(t, "rank-follower").update(minMs=500, maxMs=400), ("followers.rank-follower.minMs", "maxMs")),
                ("tokens.json", lambda t: motion(t, "motion-hover").update(easing="cubic-bezier(1.5, 0, 0, 1)"), ("motion.motion-hover", "0 to 1")),
                ("tokens.json", lambda t: t["colour"][0].update(role="self"), ("self", "reserved")),
            ]
            for name, change, needles in cases:
                with self.subTest(needles[0]):
                    self.refused(root, name, change, *needles)

    def test_a_valid_value_is_accepted_and_written_as_authored(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            self.edit(root, "tokens.json", lambda t: t["type"][0].update(weight=600.0))
            path = root / "design" / "tokens.json"
            path.write_text(re.sub(r'"saturation": [0-9.]+', '"saturation": 1.00000005960464477539062500001', path.read_text(encoding="utf-8")), encoding="utf-8")
            code, out = run(root, "generate")
            self.assertEqual(code, 0, out)
            generated = (root / design.OUTPUT).read_text(encoding="utf-8")
            self.assertIn("1.00000005960464477539062500001", generated)
            self.assertIn(", 600, ", generated)

if __name__ == "__main__":
    unittest.main()
