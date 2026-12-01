"""Tests for tools/design.py: python tools/design_test.py"""

import contextlib
import decimal
import difflib
import importlib.util
import io
import json
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time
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


def tokens(**options):
    return json.loads((ROOT / "design" / "tokens.json").read_text(encoding="utf-8"), **options)


def first(table):
    return f"{table}.{tokens()[table][0]['role']}"


PENDING = [
    "bars.measureMark",
    "bars.needMark",
    "bars.negativeInk",
    "bars.rankInk",
    "meter.thresholdTick",
    "table.accentInk",
    "table.measureMark",
    "table.missingInk",
    "table.negativeInk",
    "table.pointedMark",
    "table.positiveInk",
    "table.rankInk",
    "table.secondaryInk",
    "table.tertiaryInk",
    "timeChart.secondaryOpacity",
    "timeChart.stackFillOpacity",
]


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
            self.assertIn(f"{first('colour')}.dark: '=nothing' names nothing", out)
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
            self.refused(root, "tokens.json", lambda t: t["type"][0].update(line=0), first("type"))
            self.refused(root, "tokens.json", lambda t: t["grid"].update(row=0), "grid.row")
            self.refused(root, "tokens.json", lambda t: t["grid"].update(gap=-1), "grid.gap")
            self.refused(root, "family-styles.json", lambda s: s["bars"].update(flagRadius=-1), "bars.flagRadius")
            self.refused(root, "tokens.json", lambda t: next(e for e in t["radius"] if e["role"] == "radius-mark").update(value=-1), "radius.radius-mark")
            self.refused(root, "tokens.json", lambda t: next(e for e in t["stroke"] if e["role"] == "stroke-axis").update(value=-1), "stroke.stroke-axis")
            self.refused(root, "tokens.json", lambda t: next(e for e in t["stroke"] if e["role"] == "stroke-hairline").update(value=-1), "stroke.stroke-hairline")
            self.edit(root, "tokens.json", lambda t: next(e for e in t["radius"] if e["role"] == "radius-mark").update(value=0))
            self.edit(root, "tokens.json", lambda t: next(e for e in t["stroke"] if e["role"] == "stroke-axis").update(value=0))
            self.edit(root, "family-styles.json", lambda s: (s["bars"].update(flagRadius=0), s["frame"].update(spinnerStroke=0)))
            self.edit(root, "tokens.json", lambda t: t["grid"].update(gap=0))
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
            generated = (root / design.OUTPUT).read_text(encoding="utf-8")
            self.assertIn('Pairing { name: "legend.ink", ink: Ink::Role(ColourRole::Unseen), text: true', generated)
            self.assertIn('Pairing { name: "meter.fill", ink: Ink::Role(ColourRole::Unseen), text: false', generated)

    def test_a_translucent_canvas_or_floor_target_is_refused_by_name(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            role = lambda t, name: next(e for e in t["colour"] if e["role"] == name)
            canvas = tokens()["glass"]["backdrop"]["canvas"]
            self.refused(root, "tokens.json", lambda t: role(t, canvas).update(dark="=canvas/0", derive=None), "glass.backdrop.canvas", canvas, "translucent in dark")

            def floored_on_a_translucent_target(t):
                role(t, "text-on-accent").update(dark="#ffffff", light="#ffffff", derive={"keep": "fixed", "floor": {"ratio": 4.5, "on": "accent"}})
                role(t, "accent").update(dark="=accent", light="=accent/0.8", derive=None)
            self.refused(root, "tokens.json", floored_on_a_translucent_target, "colour.text-on-accent.light", "accent", "translucent")

    def test_a_value_the_rust_side_cannot_hold_is_refused_by_name(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            self.refused(root, "family-styles.json", lambda s: s["legend"].update(ink="invisible-typo"), "legend.ink", "invisible-typo", "ColourRole")
            self.refused(root, "family-styles.json", lambda s: s["frame"].update(heldOpacity=1.5), "frame.heldOpacity", "0 to 1")
            self.refused(root, "tokens.json", lambda t: t["blur"][0].update(value=-1), first("blur"))
            self.refused(root, "tokens.json", lambda t: t["type"][0].update(weight=65536), first("type"), "u16")
            self.refused(root, "tokens.json", lambda t: t["diverging"].update(dark=t["diverging"]["dark"][:1], light=t["diverging"]["light"][:1]), "diverging", "two steps")
            self.refused(root, "tokens.json", lambda t: t["series"].update(dark=[], light=[]), "series", "at least one")
            self.refused(root, "tokens.json", lambda t: t["glass"]["backdrop"]["lights"].append("backdrop-glow-a"), "glass.backdrop.lights", "exactly 2")
            self.refused(root, "tokens.json", lambda t: t["sequential"].update(dark=t["sequential"]["dark"][:1] * 17, light=t["sequential"]["light"][:1] * 17), "sequential", "17 steps", "at most 16")

    def test_an_authored_decimal_is_kept_as_written(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            glow = lambda t: next(e for e in t["colour"] if e["role"] == "backdrop-glow-a")
            self.edit(root, "tokens.json", lambda t: glow(t).update(dark="=accent/0.00001"))
            path = root / "design" / "tokens.json"
            lower = str(tokens(parse_float=decimal.Decimal)["derivation"]["contrastRange"][0] + decimal.Decimal("0.00000001"))
            path.write_text(re.sub(r"\"contrastRange\": \[\s*[0-9.]+,", f"\"contrastRange\": [{lower},", path.read_text(encoding="utf-8")), encoding="utf-8")
            code, out = run(root, "generate")
            self.assertEqual(code, 0, out)
            generated = (root / design.OUTPUT).read_text(encoding="utf-8")
            self.assertIn("alpha: Some(0.00001)", generated)
            self.assertIn(f"CONTRAST_RANGE: (f64, f64) = ({lower}, ", generated)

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
                ("tokens.json", lambda t: t["stroke"][0].update(device="true"), (f"{first('stroke')}.device", "true or false")),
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
            self.edit(root, "tokens.json", lambda t: t["type"][0].update(weight=650.0))
            path = root / "design" / "tokens.json"
            path.write_text(re.sub(r'"saturation": [0-9.]+', '"saturation": 1.00000005960464477539062500001', path.read_text(encoding="utf-8")), encoding="utf-8")
            code, out = run(root, "generate")
            self.assertEqual(code, 0, out)
            generated = (root / design.OUTPUT).read_text(encoding="utf-8")
            self.assertIn("1.00000005960464477539062500001", generated)
            self.assertIn(", 650, ", generated)

    def test_the_pending_pairings_are_exactly_these(self):
        tokens = json.loads((ROOT / "design" / "tokens.json").read_text(encoding="utf-8"))
        self.assertEqual([e["pairing"] for e in tokens["gate"]["pending"]], PENDING)
        self.assertEqual(len(PENDING), 16)
        self.assertTrue(all(e["reason"].strip() for e in tokens["gate"]["pending"]))

    def test_a_pairing_names_the_surfaces_and_opacity_it_is_drawn_with(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            self.edit(root, "family-styles.json", lambda s: s["frame"].update(
                titleInk={"role": "text-primary", "on": ["panel", "chipBand+chipSelectedBand", "chrome", "chrome+chipBand", "backdrop+chipBand"], "opacity": "heldOpacity"},
                chipBand={"role": "fill-control", "opacity": "pulseLowOpacity"},
                chipSelectedBand="accent-soft",
                heldOpacity=0.37,
                pulseLowOpacity=0.25,
            ))
            self.assertEqual(run(root, "generate")[0], 0)
            line = next(l for l in (root / design.OUTPUT).read_text(encoding="utf-8").splitlines() if '"frame.titleInk"' in l)
            self.assertIn("on: &[(Ground::Glass(GlassSurface::Panel), &[]), (Ground::Glass(GlassSurface::Panel), &[(ColourRole::FillControl, 0.25), (ColourRole::AccentSoft, 1.0)]), (Ground::Glass(GlassSurface::Chrome), &[]), (Ground::Glass(GlassSurface::Chrome), &[(ColourRole::FillControl, 0.25)]), (Ground::Backdrop, &[(ColourRole::FillControl, 0.25)])], opacity: 0.37 }", line)
            shutil.copy(ROOT / "design" / "family-styles.json", root / "design" / "family-styles.json")
            cases = [
                ("family-styles.json", lambda s: s["frame"].update(titleInk={"role": "text-primary", "on": ["nowhere"]}), ("frame.titleInk.on", "nowhere", "not a surface")),
                ("family-styles.json", lambda s: s["frame"].update(titleInk={"role": "text-primary", "on": ["subtitleInk"]}), ("frame.titleInk.on", "subtitleInk")),
                ("family-styles.json", lambda s: s["frame"].update(titleInk={"role": "text-primary", "on": ["chipBand+chrome"]}), ("frame.titleInk.on", "chrome", "not a surface")),
                ("family-styles.json", lambda s: s["frame"].update(artEdge={"role": "glass-edge", "on": ["chipBand"]}), ("frame.artEdge", "decoration")),
                ("family-styles.json", lambda s: s["frame"].update(titleInk={"role": "text-primary", "opacity": "titleKeepRatio"}), ("frame.titleInk.opacity", "titleKeepRatio")),
                ("family-styles.json", lambda s: s["frame"].update(panelTint="glass-panel"), ("frame.panelTint", "glass.surfaces.panel.tint")),
                ("tokens.json", lambda t: t["gate"]["pending"].append({"pairing": "frame.nothing", "reason": "x", "at": 1}), ("frame.nothing", "not a pairing")),
            ]
            for name, change, needles in cases:
                with self.subTest(needles[0]):
                    self.refused(root, name, change, *needles)
            self.edit(root, "schema.json", lambda c: c["families"]["frame"].append("chrome"))
            self.refused(root, "family-styles.json", lambda s: s["frame"].update(titleInk={"role": "text-primary", "on": ["chrome"]}, chrome="accent-soft"), "frame.titleInk.on", "'chrome' names both a glass surface and a key of frame")

    def test_positive_rank_settling_time_survives_chart_motion_scaling(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            chart = lambda change: lambda t: t["appearance"]["chartMotion"].update(change)
            self.refused(root, "tokens.json", chart({"smoothMs": 72001}), "appearance.chartMotion.snappyMs", "to 0 ms")
            self.refused(root, "tokens.json", chart({"smoothMs": 200001, "snappyMs": 200001}), "appearance.chartMotion.cinematicMs", "to 0 ms")
            self.edit(root, "tokens.json", chart({"snappyMs": 45}))
            self.assertEqual(run(root, "generate")[0], 0)

    def test_every_schema_declared_follower_duration_follows_chart_motion(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            self.edit(root, "schema.json", lambda c: c["followers"]["rank-follower"].append("holdMs"))
            self.edit(root, "tokens.json", lambda t: next(f for f in t["followers"] if f["role"] == "rank-follower").update(holdMs=2))
            self.assertEqual(run(root, "generate")[0], 0)
            scaled = (root / design.OUTPUT).read_text(encoding="utf-8").split("fn scaled(", 1)[1].split("\n    }\n", 1)[0]
            for field in ("rank_follower.min_ms", "rank_follower.max_ms", "rank_follower.hold_ms", "axis_follower.shrink_delay_ms"):
                self.assertIn(f"ms(self.{field})", scaled)
            for field in ("rank_follower.interval_count", "axis_follower.grow_ratio", "axis_follower.shrink_ratio"):
                self.assertIn(f": self.{field}", scaled)

    def test_follower_field_named_ms_scales_at_every_chart_motion_choice(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            self.edit(root, "schema.json", lambda c: c["followers"]["rank-follower"].append("ms"))
            self.edit(root, "tokens.json", lambda t: next(f for f in t["followers"] if f["role"] == "rank-follower").update(ms=2))
            self.assertEqual(run(root, "generate")[0], 0)
            self.assertIn("ms: ms(self.rank_follower.ms)", (root / design.OUTPUT).read_text(encoding="utf-8"))
            self.refused(root, "tokens.json", lambda t: t["appearance"]["chartMotion"].update(smoothMs=1000), "appearance.chartMotion.snappyMs", "followers.rank-follower.ms from 2 ms to 0 ms")

    def test_accepted_radius_ranges_produce_finite_radii_at_scale_one(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            radius = lambda change: lambda t: t["appearance"]["radius"].update(change)
            self.refused(root, "tokens.json", radius({"reference": 1e-45, "min": 0}), "appearance.radius", "finite")
            self.refused(root, "tokens.json", radius({"max": 3e38}), "appearance.radius", "finite")
            between = lambda t: (t["appearance"]["radius"].update(reference=1, min=0, max=11), next(r for r in t["radius"] if r["role"] == "radius-overlay").update(value=30934759015802732751651180588902121472))
            self.refused(root, "tokens.json", between, "appearance.radius", "finite")
            self.edit(root, "tokens.json", radius({"reference": 0.5, "min": 0}))
            self.assertEqual(run(root, "generate")[0], 0)

    def test_the_decimal_immediately_below_the_f32_overflow_midpoint_is_accepted(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            below = 2**128 - 2**103 - 1
            self.edit(root, "tokens.json", lambda t: t["appearance"]["chromeGlass"].update(max=below))
            code, out = run(root, "generate")
            self.assertEqual(code, 0, out)
            self.assertIn(f"max: {below}.0", (root / design.OUTPUT).read_text(encoding="utf-8"))
            self.refused(root, "tokens.json", lambda t: t["appearance"]["chromeGlass"].update(max=below + 1), "appearance.chromeGlass", "too large")

    def test_glass_reference_and_max_must_be_distinct_as_f32(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            setting = lambda key, change: lambda t: t["appearance"][key].update(change)
            self.refused(root, "tokens.json", setting("glass", {"max": 78.000001}), "appearance.glass", "f32")
            self.refused(root, "tokens.json", setting("radius", {"reference": 1e-46, "min": 0}), "appearance.radius", "f32")
            self.edit(root, "tokens.json", setting("glass", {"max": 78.00001}))
            self.assertEqual(run(root, "generate")[0], 0)

    def test_glazing_preserves_a_colour_alias_without_an_alpha_override(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            def alias(value):
                def change(t):
                    entry = next(e for e in t["colour"] if e["role"] == "fill-control")
                    entry.update(dark=value, light=value)
                    entry.pop("derive", None)
                return change
            self.refused(root, "tokens.json", alias("=glass-chrome-flat"), "colour.fill-control.dark", "glass-chrome-flat", "may not alias a glass tint")
            self.edit(root, "tokens.json", alias("=glass-chrome-flat/0.5"))
            self.assertEqual(run(root, "generate")[0], 0)

    def test_glass_at_max_keeps_its_opaque_tint_when_chrome_names_the_same_role(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            surface = lambda name, change: lambda t: t["glass"]["surfaces"][name].update(change)
            self.refused(root, "tokens.json", surface("chrome", {"tint": "glass-panel"}), "glass.surfaces.chrome.tint", "glass-panel", "appearance.glass", "appearance.chromeGlass")
            self.refused(root, "tokens.json", surface("chrome", {"flatTint": "glass-overlay"}), "glass.surfaces.chrome.flatTint", "glass-overlay")
            self.edit(root, "tokens.json", surface("overlay", {"flatTint": "glass-panel-flat"}))
            self.assertEqual(run(root, "generate")[0], 0)

    def test_chrome_at_max_has_zero_blur_when_panel_and_chrome_share_a_role(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            surfaces = lambda change: lambda t: change(t["glass"]["surfaces"], t["glass"]["backdrop"])
            self.refused(root, "tokens.json", surfaces(lambda g, b: g["chrome"].update(blur="blur-panel")), "glass.surfaces.chrome.blur", "blur-panel", "appearance.glass", "appearance.chromeGlass")
            self.refused(root, "tokens.json", surfaces(lambda g, b: b.update(bakeBlur="blur-panel")), "glass.backdrop.bakeBlur", "blur-panel", "appearance.glass")
            self.edit(root, "tokens.json", surfaces(lambda g, b: g["overlay"].update(blur="blur-panel")))
            self.assertEqual(run(root, "generate")[0], 0)

    def test_rebuilt_checker_measures_its_own_two_word_surface_name(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            def change(t):
                t["glass"]["surfaces"]["card body"] = dict(t["glass"]["surfaces"]["panel"])
                t["appearance"]["glass"]["surfaces"].append("card body")
            self.edit(root, "tokens.json", change)
            self.edit(root, "family-styles.json", lambda s: s["frame"].update(titleInk={"role": "text-primary", "on": ["card body"]}))
            self.assertEqual(run(root, "generate")[0], 0)
            records = [line.split(" ") for line in design.render_data(root).splitlines()]
            self.assertIn(["surfaces", "panel", "chrome", "overlay", "card%20body"], records)
            self.assertIn(["glass", "card%20body", "glass-panel", "glass-panel-flat"], records)
            title = next(r for r in records if r[:2] == ["pairing", "frame.titleInk"])
            self.assertEqual(title[5:], ["card%20body"])

    def test_every_size_scales_with_the_interface_and_nothing_else_does(self):
        tokens, styles = (json.loads((ROOT / "design" / n).read_text(encoding="utf-8"), parse_float=design.Decimal) for n in ("tokens.json", "family-styles.json"))
        schema = json.loads((ROOT / "design" / "schema.json").read_text(encoding="utf-8"))
        gen = design.Gen(tokens, styles, schema)
        text = design.render(ROOT)
        for family in styles:
            body = text.split(f"impl {design.pascal(family)}Style {{", 1)[1].split(chr(10) + "}" + chr(10), 1)[0]
            exprs = dict(re.findall(r"^\s+([a-z0-9_]+): (.*),$", body, re.M))
            for key in styles[family]:
                kind = gen.kind_of(family, key)
                expr = exprs[design.snake(key)]
                with self.subTest(f"{family}.{key}"):
                    if kind in ("size", "size0"):
                        self.assertTrue(expr.startswith("scale.px("), expr)
                    elif kind == "density":
                        self.assertTrue(expr.endswith(".at(scale)"), expr)
                    else:
                        self.assertNotIn("scale", expr)

    def test_the_gate_the_derivation_and_their_tests_name_no_family_key(self):
        schema = json.loads((ROOT / "design" / "schema.json").read_text(encoding="utf-8"))
        names = [f"{family}.{key}" for family, keys in schema["families"].items() for key in keys]
        fields = [f".{design.snake(family)}." for family in schema["families"]]
        for source in ("gate.rs", "theme.rs", "tests.rs", "handed.rs", "palette.rs", "colour.rs"):
            text = (ROOT / "crates" / "scene-style" / "src" / source).read_text(encoding="utf-8")
            with self.subTest(source):
                self.assertNotIn("FamilyStyles", text)
                self.assertEqual([n for n in names if f'"{n}"' in text], [])
                self.assertEqual([f for f in fields if f in text], [])


SEED = int(os.environ.get("DESIGN_PROPERTY_SEED", "20261130"))
HANDED = "handed::every_design_handed_as_data_derives_themes_that_draw_what_the_gate_passes"
DRAWS = 8
SCALAR_KINDS = ("size", "size0", "ms", "count", "opacity", "opacity:series", "ratio")


def real(value):
    return design.real(design.Decimal(str(value)), "edit")


def resolved(text):
    blocks = {}
    for head in [h for h in re.findall(r"^impl (\w+) \{$", text, re.M) if h != "ColourRoles"]:
        body = text.split(f"impl {head} {{", 1)[1].split(chr(10) + "}" + chr(10), 1)[0]
        blocks |= {(head, k): v for k, v in re.findall(r"^\s+([a-z0-9_]+): (.*),$", body, re.M)}
    body = text.split("pub(crate) const MOTIONS: Motions = Motions {", 1)[1].split(chr(10) + "};", 1)[0]
    return blocks | {("MOTIONS", k): v for k, v in re.findall(r"^\s+([a-z0-9_]+): (.*),$", body, re.M)}


def records(text, kind):
    return [line.split(" ")[1:] for line in text.splitlines() if line.startswith(kind + " ")]


class Property(unittest.TestCase):
    """Seeded valid edits, one at a time; each edited design is handed to scene-style as data."""

    def setUp(self):
        self.rng = random.Random(SEED)
        self.tokens = json.loads((ROOT / "design" / "tokens.json").read_text(encoding="utf-8"))
        self.styles = json.loads((ROOT / "design" / "family-styles.json").read_text(encoding="utf-8"))
        self.schema = json.loads((ROOT / "design" / "schema.json").read_text(encoding="utf-8"))
        self.gen = design.Gen(json.loads((ROOT / "design" / "tokens.json").read_text(encoding="utf-8"), parse_float=design.Decimal), self.styles, self.schema)
        self.base = design.render(ROOT)
        self.data = design.render_data(ROOT)

    def permutations(self):
        for n, table in enumerate(("colour", "colour", "colour", "type", "space", "radius", "stroke", "blur", "motion")):
            order = list(range(len(self.tokens[table])))
            while order == sorted(order):
                self.rng.shuffle(order)
            yield f"permute-{table}-{n}", "equal", None, lambda t, s, table=table, order=order: t.update({table: [t[table][i] for i in order]})

    def aliases(self):
        pure = {e["role"]: e["dark"][1:] for e in self.tokens["colour"] if e["dark"] == e["light"] and re.fullmatch(r"=[a-z][a-z0-9-]*", e["dark"]) and e["dark"][1:] in {r["role"] for r in self.tokens["colour"]}}
        pairs = [(a, b) for a, b in pure.items()] + [(b, a) for a, b in pure.items()]
        sites = []
        for family, table in self.styles.items():
            for key, value in table.items():
                if self.gen.colour_class(family, key) is None:
                    continue
                bound = value if isinstance(value, str) else value["role"]
                sites += [(family, key, to) for frm, to in pairs if bound == frm]
        for family, key, to in self.rng.sample(sites, min(4, len(sites))):
            def change(t, s, family=family, key=key, to=to):
                value = s[family][key]
                s[family][key] = to if isinstance(value, str) else value | {"role": to}
            yield f"alias-{family}.{key}", "equal", None, change

    def scalar_keys(self, kind):
        return [(f, k) for f, table in self.styles.items() for k, v in table.items() if self.gen.kind_of(f, k) == kind and not isinstance(v, (list, dict)) and "Min" not in k and "Max" not in k]

    def drawn_opacities(self):
        keys = set()
        for family, table in self.styles.items():
            for key, value in table.items():
                if self.gen.colour_class(family, key) and isinstance(value, dict) and value.get("opacity"):
                    owner, _, name = value["opacity"].rpartition(".")
                    keys.add((owner or family, name))
        return sorted(k for k in keys if self.gen.kind_of(*k) == "opacity")

    def fresh(self, fields, now, draw):
        start = self.rng.randrange(len(fields))
        for field in fields[start:] + fields[:start]:
            for _ in range(DRAWS):
                value = draw()
                if decimal.Decimal(str(value)) != decimal.Decimal(str(now(field))):
                    return field, value
        self.fail(f"no field among {fields} takes a drawn value other than its own")

    def ranges(self):
        for kind in SCALAR_KINDS:
            draw = {
                "size": lambda: round(self.rng.uniform(0.25, 64), 2),
                "size0": lambda: self.rng.choice([0, round(self.rng.uniform(0, 64), 2)]),
                "ms": lambda: self.rng.randrange(0, 2001),
                "count": lambda: self.rng.randrange(0, 65),
                "opacity": lambda: self.rng.choice([0, 1, round(self.rng.uniform(0, 1), 3)]),
                "opacity:series": lambda: self.rng.choice([0, 1, round(self.rng.uniform(0, 1), 3)]),
                "ratio": lambda: round(self.rng.uniform(0, 4), 3),
            }[kind]
            fields = self.drawn_opacities() if kind == "opacity" else self.scalar_keys(kind)
            (family, key), value = self.fresh(fields, lambda f: self.styles[f[0]][f[1]], draw)
            written = str(value) if kind in ("ms", "count") else real(value)
            expect = f"scale.px({written})" if kind in ("size", "size0") else written
            yield f"range-{kind.replace(':', '-')}-{family}.{key}", "named" if kind.startswith("opacity") else "equal", (f"{design.pascal(family)}Style", expect), lambda t, s, family=family, key=key, value=value: s[family].update({key: value})
        space, value = self.fresh(list(range(len(self.tokens["space"]))), lambda i: self.tokens["space"][i]["value"], lambda: round(self.rng.uniform(0.5, 48), 2))
        yield f"size-{self.tokens['space'][space]['role']}", "equal", ("Space", f"scale.px({real(value)})"), lambda t, s: t["space"][space].update(value=value)
        stroke = self.rng.randrange(len(self.tokens["stroke"]))
        entry = self.tokens["stroke"][stroke]
        device, width = not entry["device"], round(self.rng.uniform(0.5, 4), 2)
        rule = "scale.device" if device else "scale.px"
        yield f"stroke-{entry['role']}", "equal", ("Strokes", f"{rule}({real(width)})"), lambda t, s: t["stroke"][stroke].update(device=device, value=width)
        motion, ms = self.fresh(list(range(len(self.tokens["motion"]))), lambda i: self.tokens["motion"][i]["ms"], lambda: self.rng.randrange(1, 2001))
        yield f"motion-{self.tokens['motion'][motion]['role']}", "equal", ("MOTIONS", f"Motion {{ duration_ms: {ms}, "), lambda t, s: t["motion"][motion].update(ms=ms)
        yield "series-tail", "hold", None, lambda t, s: t["series"].update(dark=t["series"]["dark"][:-1], light=t["series"]["light"][:-1])

    def unseen(self, text_class):
        sources = {(m, r[0]): r[1:] for m, *r in records(self.data, "source")}
        gate = records(self.data, "gate")[0]
        panel = {gate[0], gate[1], gate[2], *records(self.data, "lights")[0]}
        pending = {name for name, _ in records(self.data, "pending")}
        held = {tok.split(":", 1)[1] for src in sources.values() for tok in src if tok.startswith("role:")}
        held |= {src[1] for src in sources.values() if src[0] == "role" and src[2] != "-"}

        def follows(role):
            out, grow = {role}, True
            while grow:
                grow = False
                for (_, r), src in sources.items():
                    if src[0] == "role" and src[1] in out and src[2] == "-" and r not in out:
                        out.add(r)
                        grow = True
            return out

        pairings = records(self.data, "pairing")
        choices = []
        for role in sorted({ink for _, ink, *_ in pairings if ink != "series"}):
            group = follows(role)
            inks = [(name, cls) for name, ink, cls, *_ in pairings if ink in group]
            if group & (panel | held) or any(n in pending for n, _ in inks):
                continue
            classes = {cls for _, cls in inks}
            if ("text" in classes) if text_class else (classes == {"mark"}):
                choices.append(role)
        role = self.rng.choice(choices)
        cls = "text" if text_class else "mark"

        def change(t, s):
            entry = next(e for e in t["colour"] if e["role"] == role)
            entry.update(dark="rgba(0,0,0,0)", light="rgba(0,0,0,0)", derive={"keep": "fixed"})
        return f"unseen-{cls}-{role}", f"refuse {cls}", None, change

    def test_handed_surface_the_build_lacks_is_refused_by_name_before_the_reference_appearance_is_measured(self):
        def change(t, s):
            t["glass"]["surfaces"]["card"] = dict(t["glass"]["surfaces"]["panel"])
            t["appearance"]["glass"]["surfaces"].append("card")
            ink = s["frame"]["titleInk"]
            s["frame"]["titleInk"] = {"role": ink if isinstance(ink, str) else ink["role"], "on": ["card"]}
        self.handed([("base", "hold", lambda t, s: None), ("card-surface", "restructured", change)])

    def test_handed_glass_reference_edit_measures_as_the_unchanged_design_at_the_reference_appearance(self):
        self.handed([("base", "hold", lambda t, s: None), ("glass-reference-40", "equal", lambda t, s: t["appearance"]["glass"].update(reference=40, min=0))])

    def test_handed_chrome_tint_edit_refuses_secondary_ink_on_itself_at_the_reference_appearance(self):
        self.handed([("base", "hold", lambda t, s: None), ("chrome-tint-is-secondary-ink", "refused", lambda t, s: t["glass"]["surfaces"]["chrome"].update(tint="text-secondary"))])

    def handed(self, cases):
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            out = temp / "designs"
            out.mkdir()
            for i, (label, expect, change) in enumerate(cases):
                root = temp / f"{i:03}"
                shutil.copytree(ROOT / "design", root / "design")
                (root / design.OUTPUT).parent.mkdir(parents=True)
                self.edit_design(root, change)
                self.assertEqual(run(root, "generate")[0], 0, label)
                (out / f"{i:03}-{label}.design").write_text(f"case {label}\nexpect {expect}\n{design.render_data(root)}", encoding="utf-8", newline="\n")
            env = os.environ | {"SCENE_STYLE_DESIGNS": str(out), "SCENE_STYLE_DESIGN_COUNT": str(len(cases))}
            cargo = subprocess.run(["cargo", "test", "-p", "scene-style", "--lib", "--", HANDED, "--exact"], cwd=ROOT, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
            self.assertEqual(cargo.returncode, 0, cargo.stdout[-6000:] + cargo.stderr[-3000:])
            self.assertIn("1 passed", cargo.stdout)

    def edit_design(self, root, change):
        tokens = json.loads((root / "design" / "tokens.json").read_text(encoding="utf-8"))
        styles = json.loads((root / "design" / "family-styles.json").read_text(encoding="utf-8"))
        change(tokens, styles)
        (root / "design" / "tokens.json").write_text(json.dumps(tokens, indent=1), encoding="utf-8")
        (root / "design" / "family-styles.json").write_text(json.dumps(styles, indent=1), encoding="utf-8")

    def test_seeded_valid_edits_keep_what_the_design_resolves_to_and_what_the_gate_passes(self):
        started = time.perf_counter()
        cases = [("base", "hold", None, lambda t, s: None), *self.permutations(), *self.aliases(), *self.ranges(), self.unseen(True), self.unseen(False)]
        before = resolved(self.base)
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            out = temp / "designs"
            out.mkdir()
            for i, (label, expect, follows, change) in enumerate(cases):
                with self.subTest(label):
                    root = temp / f"{i:03}"
                    shutil.copytree(ROOT / "design", root / "design")
                    (root / design.OUTPUT).parent.mkdir(parents=True)
                    tokens = json.loads((root / "design" / "tokens.json").read_text(encoding="utf-8"))
                    styles = json.loads((root / "design" / "family-styles.json").read_text(encoding="utf-8"))
                    change(tokens, styles)
                    (root / "design" / "tokens.json").write_text(json.dumps(tokens, indent=1), encoding="utf-8")
                    (root / "design" / "family-styles.json").write_text(json.dumps(styles, indent=1), encoding="utf-8")
                    code, text = run(root, "generate")
                    self.assertEqual(code, 0, f"{label}: {text}")
                    self.assertEqual(run(root, "check")[0], 0, label)
                    after = resolved((root / design.OUTPUT).read_text(encoding="utf-8"))
                    moved = {k for k in before.keys() | after.keys() if before.get(k) != after.get(k)}
                    if follows is None:
                        if not label.startswith(("alias-", "unseen-", "series-")):
                            self.assertEqual(moved, set(), label)
                    else:
                        struct, expected = follows
                        self.assertEqual(len(moved), 1, f"{label}: {moved}")
                        field = moved.pop()
                        self.assertEqual(field[0], struct, label)
                        self.assertTrue(after[field].startswith(expected), f"{label}: {after[field]} is not {expected}")
                    data = design.render_data(root)
                    (out / f"{i:03}-{label}.design").write_text(f"case {label}\nexpect {expect}\n{data}", encoding="utf-8", newline="\n")
            made = time.perf_counter()
            env = os.environ | {"SCENE_STYLE_DESIGNS": str(out), "SCENE_STYLE_DESIGN_COUNT": str(len(cases))}
            cargo = subprocess.run(["cargo", "test", "-p", "scene-style", "--lib", "--", HANDED, "--exact"], cwd=ROOT, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
            self.assertEqual(cargo.returncode, 0, cargo.stdout[-6000:] + cargo.stderr[-3000:])
            self.assertIn("1 passed", cargo.stdout)
        done = time.perf_counter()
        print(f"design property: seed {SEED}, {len(cases)} designs, {made - started:.1f}s to edit and emit, {done - made:.1f}s in scene-style", file=sys.stderr)


if __name__ == "__main__":
    unittest.main()
