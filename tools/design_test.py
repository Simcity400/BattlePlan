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


def tokens(**options):
    return json.loads((ROOT / "design" / "tokens.json").read_text(encoding="utf-8"), **options)


def first(table):
    return f"{table}.{tokens()[table][0]['role']}"


PENDING: list[str] = []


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
            copy = [l for l in changed if l[1:].startswith("pub(crate) const COMPILED_TOKENS: ")]
            self.assertEqual(len(copy), 2, "the compiled copy of tokens.json follows the edit")
            self.assertEqual(json.loads(copy[1].split('r##"', 1)[1].rsplit('"##', 1)[0]), json.loads((root / "design" / "tokens.json").read_text(encoding="utf-8")))
            line = next(l for l in before if l.startswith("pub(crate) const SPACE: Space = "))
            self.assertEqual([l for l in changed if l not in copy], [f"-{line}", "+" + line.replace(f"md: {float(old)!r},", f"md: {float(new)!r},")])
            self.assertEqual(run(root, "check")[0], 0)
            output = root / design.OUTPUT
            os.utime(output, (100, 100))
            stamp = output.stat().st_mtime_ns
            self.assertEqual(run(root, "generate")[0], 0)
            self.assertEqual(output.stat().st_mtime_ns, stamp)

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
                    roles[role].pop("contrast", None)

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
            self.refused(root, "family-styles.json", lambda s: s["table"]["rowHeight"].update(normal=0), "table.rowHeight")
            self.refused(root, "family-styles.json", lambda s: s["frame"].update(headerHeight=-36), "frame.headerHeight")
            self.refused(root, "family-styles.json", lambda s: s["frame"].update(chevronSize=[4, 0]), "frame.chevronSize")
            self.refused(root, "tokens.json", lambda t: next(e for e in t["space"] if e["role"] == "space-md").update(value=0), "space.space-md")
            self.refused(root, "tokens.json", lambda t: t["type"][0].update(line=0), first("type"))
            self.refused(root, "tokens.json", lambda t: t["grid"].update(row=0), "grid.row")
            self.refused(root, "tokens.json", lambda t: t["grid"].update(gap=-1), "grid.gap")
            self.refused(root, "family-styles.json", lambda s: s["chrome"].update(flagRadius=-1), "chrome.flagRadius")
            self.refused(root, "tokens.json", lambda t: next(e for e in t["radius"] if e["role"] == "radius-mark").update(value=-1), "radius.radius-mark")
            self.refused(root, "tokens.json", lambda t: next(e for e in t["stroke"] if e["role"] == "stroke-axis").update(value=-1), "stroke.stroke-axis")
            self.refused(root, "tokens.json", lambda t: next(e for e in t["stroke"] if e["role"] == "stroke-hairline").update(value=-1), "stroke.stroke-hairline")
            self.edit(root, "tokens.json", lambda t: next(e for e in t["radius"] if e["role"] == "radius-mark").update(value=0))
            self.edit(root, "tokens.json", lambda t: next(e for e in t["stroke"] if e["role"] == "stroke-axis").update(value=0))
            self.edit(root, "family-styles.json", lambda s: (s["chrome"].update(flagRadius=0), s["frame"].update(spinnerStroke=0)))
            self.edit(root, "tokens.json", lambda t: t["grid"].update(gap=0))
            code, out = run(root, "generate")
            self.assertEqual(code, 0, out)

    def test_an_alpha_outside_zero_to_one_and_a_translucent_theme_input_are_refused(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            glow = lambda t: next(e for e in t["colour"] if e["role"] == "backdrop-glow-a")
            self.refused(root, "tokens.json", lambda t: glow(t).update(light="=accent/1.6"), "colour.backdrop-glow-a.light", "1.6")
            self.refused(root, "tokens.json", lambda t: glow(t).update(light="=accent/1..6"), "colour.backdrop-glow-a.light", "1..6")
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
            self.edit(root, "tokens.json", lambda t: glow(t).update(light="=accent/0.00001"))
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
                ("family-styles.json", lambda s: s["dateAxis"].update(yearStepRatios=[0.1, 2, 5, 10, 20, 50]), ("dateAxis.yearStepRatios",)),
                ("family-styles.json", lambda s: s["dateAxis"].update(dayStepRatios=[1, 2, 3, 5, 7]), ("dateAxis.dayStepRatios", "6")),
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
            self.assertIn("weight: 650,", generated)

    def test_the_pending_pairings_are_exactly_these(self):
        tokens = json.loads((ROOT / "design" / "tokens.json").read_text(encoding="utf-8"))
        self.assertEqual([e["pairing"] for e in tokens["gate"]["pending"]], PENDING)
        self.assertTrue(all(e["reason"].strip() for e in tokens["gate"]["pending"]))

    def test_a_pairing_names_the_surfaces_and_opacity_it_is_drawn_with(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            self.edit(root, "family-styles.json", lambda s: s["frame"].update(
                titleInk={"role": "text-primary", "on": ["panel", "chipBand+chipHoverBand", "chrome", "chrome+chipBand", "backdrop+chipBand"], "opacity": "heldOpacity"},
                chipBand={"role": "fill-control", "opacity": "busyLowOpacity"},
                chipHoverBand="accent-soft",
                heldOpacity=0.37,
                busyLowOpacity=0.25,
            ))
            self.assertEqual(run(root, "generate")[0], 0)
            line = next(l for l in (root / design.OUTPUT).read_text(encoding="utf-8").splitlines() if '"frame.titleInk"' in l)
            self.assertIn("on: &[(Ground::Glass(GlassSurface::Panel), &[]), (Ground::Glass(GlassSurface::Panel), &[(ColourRole::FillControl, 0.25), (ColourRole::AccentSoft, 1.0)]), (Ground::Glass(GlassSurface::Chrome), &[]), (Ground::Glass(GlassSurface::Chrome), &[(ColourRole::FillControl, 0.25)]), (Ground::Backdrop, &[(ColourRole::FillControl, 0.25)])], opacity: 0.37 }", line)
            shutil.copy(ROOT / "design" / "family-styles.json", root / "design" / "family-styles.json")
            cases = [
                ("family-styles.json", lambda s: s["frame"].update(titleInk={"role": "text-primary", "on": ["nowhere"]}), ("frame.titleInk.on", "nowhere", "not a surface")),
                ("family-styles.json", lambda s: s["frame"].update(titleInk={"role": "text-primary", "on": ["summaryInk"]}), ("frame.titleInk.on", "summaryInk")),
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

    def test_a_built_in_theme_is_refused_by_name_unless_every_part_is_one_the_app_draws(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            theme = lambda name, change: lambda t: change(next(e for e in t["themes"] if e["id"] == name))
            self.refused(root, "tokens.json", theme("poppy", lambda e: e["dark"]["colours"].update({"not-a-role": "#ffffff"})), "themes.poppy.dark.colours", "not-a-role")
            self.refused(root, "tokens.json", theme("poppy", lambda e: e["light"]["series"].append("rgba(1,2,3,0.5)")), "themes.poppy.light.series", "opaque")
            self.refused(root, "tokens.json", theme("poppy", lambda e: e["style"]["corners"].update(panel=29)), "themes.poppy.style.corners.panel", "roleMax")
            self.refused(root, "tokens.json", theme("poppy", lambda e: e["style"].update(glass=101)), "themes.poppy.style.glass")
            self.refused(root, "tokens.json", theme("poppy", lambda e: e["style"].update(pattern="stripes")), "themes.poppy.style.pattern")
            self.refused(root, "tokens.json", theme("battleplan", lambda e: e["style"].update(corners={"mark": 1, "chip": 1, "control": 1, "panel": 1, "overlay": 1, "round": "round"})), "themes.battleplan.style.corners", "radius roles")
            self.refused(root, "tokens.json", theme("poppy", lambda e: e.update(kind="built-in")), "themes", "built-in")
            self.refused(root, "tokens.json", theme("ember", lambda e: e.update(id="poppy")), "themes", "twice")
            self.edit(root, "tokens.json", theme("poppy", lambda e: e["style"]["corners"].update(panel=28, chip="round")))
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
            self.refused(root, "tokens.json", setting("corners", {"reference": 1e-46, "min": 0}), "appearance.corners", "f32")
            self.edit(root, "tokens.json", lambda t: (setting("glass", {"max": 78.00001})(t), [theme["style"].update(glass=78) for theme in t["themes"]]))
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
            twice = lambda t: t["appearance"]["chromeGlass"]["surfaces"].append(t["appearance"]["glass"]["surfaces"][0])
            self.refused(root, "tokens.json", twice, "appearance.chromeGlass.surfaces", repr(tokens()["appearance"]["glass"]["surfaces"][0]), "follows one setting only")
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

    def test_every_size_scales_with_the_interface_and_nothing_else_does(self):
        tokens, styles = (json.loads((ROOT / "design" / n).read_text(encoding="utf-8"), parse_float=design.Decimal) for n in ("tokens.json", "family-styles.json"))
        schema = json.loads((ROOT / "design" / "schema.json").read_text(encoding="utf-8"))
        gen = design.Gen(tokens, styles, schema)
        text = design.render(ROOT)
        for family in styles:
            body = text.split(f"impl {design.pascal(family)}Style {{", 1)[1].split(chr(10) + "}" + chr(10), 1)[0]
            exprs = dict(re.findall(r"^\s+([a-z0-9_]+): (.*),$", body.split("fn at(", 1)[1].split("fn read(", 1)[0], re.M))
            for key in styles[family]:
                kind = gen.kind_of(family, key)
                expr = exprs.get(design.snake(key), f"d.{design.snake(key)}")
                with self.subTest(f"{family}.{key}"):
                    if kind in ("size", "size0", "size:control"):
                        self.assertTrue(expr.startswith("scale.px("), expr)
                    elif kind == "density":
                        self.assertTrue(expr.endswith(".at(scale)"), expr)
                    else:
                        self.assertNotIn("scale", expr.replace(f"d.{design.snake(key)}", "d.value"))

    def test_control_density_changes_its_constants_and_refuses_invalid_choices(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            self.refused(root, "tokens.json", lambda t: t["controlDensity"].update(choice="huge"), "controlDensity.choice")
            self.refused(root, "tokens.json", lambda t: t["controlDensity"]["scale"].update(compact=1.2), "controlDensity.scale")
            self.edit(root, "tokens.json", lambda t: t["controlDensity"].update(choice="comfortable"))
            self.assertEqual(run(root, "generate")[0], 0)
            generated = (root / design.OUTPUT).read_text(encoding="utf-8")
            self.assertIn("pub const CONTROL_DENSITY: Density = Density::Comfortable;", generated)
            self.assertIn("pub const CONTROL_DENSITY_SCALE: f32 = 1.15;", generated)

    def test_a_floored_colour_reference_follows_its_referent_and_keeps_its_floor(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            self.assertEqual(run(root, "generate")[0], 0)
            generated = (root / design.OUTPUT).read_text(encoding="utf-8")
            self.assertIn("Source::Floored { role: ColourRole::Warning, alpha: None, floor: Floor { ratio: 4.5, on: FloorOn::Panels } }", generated)
            self.refused(
                root,
                "tokens.json",
                lambda t: next(e for e in t["colour"] if e["role"] == "text-warning")["derive"].update(keep="offset", **{"from": "warning"}),
                "colour.text-warning.dark",
                "a reference follows its referent",
            )

    def test_the_gate_the_derivation_and_their_tests_name_no_family_key(self):
        schema = json.loads((ROOT / "design" / "schema.json").read_text(encoding="utf-8"))
        names = [f"{family}.{key}" for family, keys in schema["families"].items() for key in keys]
        fields = [f".{design.snake(family)}." for family in schema["families"]]
        for source in ("gate.rs", "theme.rs", "palette.rs", "colour.rs"):
            text = (ROOT / "crates" / "scene-style" / "src" / source).read_text(encoding="utf-8")
            with self.subTest(source):
                self.assertNotIn("FamilyStyles", text)
                self.assertEqual([n for n in names if f'"{n}"' in text], [])
                self.assertEqual([f for f in fields if f in text], [])


SEED = int(os.environ.get("DESIGN_PROPERTY_SEED", "20261130"))
DRAWS = 8
SCALAR_KINDS = ("size", "size0", "size:control", "ms", "count", "opacity", "opacity:series", "ratio")


def real(value):
    return design.real(design.Decimal(str(value)), "edit")


def resolved(text):
    field = re.compile(r"^\s+([a-z0-9_]+): (.*),$", re.M)
    tables = {name: dict(re.findall(r"([a-z0-9_]+): ([^,]+)", body)) for name, body in re.findall(r"^pub\(crate\) const ([A-Z_]+): (?:\w+) = \w+ \{ (.*) \};$", text, re.M)}
    rows = lambda name: [l.strip().rstrip(",") for l in text.split(f"pub(crate) const {name}:", 1)[1].split(chr(10) + "];", 1)[0].splitlines()[1:] if l.strip() not in ("[", "],")]
    types, shadows = rows("TYPE_SPECS"), rows("ELEVATIONS")
    element = {"TypeScale": lambda i: types[i], "Elevations": lambda i: f"{shadows[i]} | {shadows[len(shadows) // 2 + i]}"}
    blocks = {}
    for head in [h for h in re.findall(r"^impl (\w+) \{$", text, re.M) if h != "ColourRoles"]:
        body = text.split(f"impl {head} {{", 1)[1].split(chr(10) + "}" + chr(10), 1)[0].split("fn read(", 1)[0]
        read = re.search(r"map_or\(&([A-Z_]+),", body)
        design_values = tables.get(read[1], {}) if read else {}
        if "const DESIGN: Self = Self {" in body:
            design_values = dict(field.findall(body.split("const DESIGN: Self = Self {", 1)[1].split("};", 1)[0]))
            body = body.split("fn at(", 1)[1]
            blocks |= {(head, k): v for k, v in design_values.items()}
        fill = lambda v: re.sub(r"\bd\[(\d+)\]", lambda m: element[head](int(m[1])), re.sub(r"\bd\.([a-z0-9_]+)", lambda m: design_values[m[1]], v))
        blocks |= {(head, k): fill(v) for k, v in field.findall(body)}
    body = text.split("pub(crate) const MOTIONS: Motions = Motions {", 1)[1].split(chr(10) + "};", 1)[0]
    return blocks | {("MOTIONS", k): v for k, v in re.findall(r"^\s+([a-z0-9_]+): (.*),$", body, re.M)}


class Property(unittest.TestCase):
    """Seeded valid edits, one at a time; each is generated and compared with the committed module."""

    def setUp(self):
        self.rng = random.Random(SEED)
        self.tokens = json.loads((ROOT / "design" / "tokens.json").read_text(encoding="utf-8"))
        self.styles = json.loads((ROOT / "design" / "family-styles.json").read_text(encoding="utf-8"))
        self.schema = json.loads((ROOT / "design" / "schema.json").read_text(encoding="utf-8"))
        self.gen = design.Gen(json.loads((ROOT / "design" / "tokens.json").read_text(encoding="utf-8"), parse_float=design.Decimal), self.styles, self.schema)
        self.base = design.render(ROOT)

    def permutations(self):
        for n, table in enumerate(("colour", "colour", "colour", "type", "space", "radius", "stroke", "blur", "motion")):
            order = list(range(len(self.tokens[table])))
            while order == sorted(order):
                self.rng.shuffle(order)
            yield f"permute-{table}-{n}", None, lambda t, s, table=table, order=order: t.update({table: [t[table][i] for i in order]})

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
                "size:control": lambda: round(self.rng.uniform(0.25, 64), 2),
                "ms": lambda: self.rng.randrange(0, 2001),
                "count": lambda: self.rng.randrange(0, 65),
                "opacity": lambda: self.rng.choice([0, 1, round(self.rng.uniform(0, 1), 3)]),
                "opacity:series": lambda: self.rng.choice([0, 1, round(self.rng.uniform(0, 1), 3)]),
                "ratio": lambda: round(self.rng.uniform(0, 4), 3),
            }[kind]
            fields = self.drawn_opacities() if kind == "opacity" else self.scalar_keys(kind)
            (family, key), value = self.fresh(fields, lambda f: self.styles[f[0]][f[1]], draw)
            written = str(value) if kind in ("ms", "count") else real(value)
            expect = f"scale.px({written} * control_density())" if kind == "size:control" else f"scale.px({written})" if kind in ("size", "size0") else written
            yield f"range-{kind.replace(':', '-')}-{family}.{key}", (f"{design.pascal(family)}Style", expect), lambda t, s, family=family, key=key, value=value: s[family].update({key: value})
        space, value = self.fresh(list(range(len(self.tokens["space"]))), lambda i: self.tokens["space"][i]["value"], lambda: round(self.rng.uniform(0.5, 48), 2))
        yield f"size-{self.tokens['space'][space]['role']}", ("Space", f"scale.px({real(value)})"), lambda t, s: t["space"][space].update(value=value)
        stroke = self.rng.randrange(len(self.tokens["stroke"]))
        entry = self.tokens["stroke"][stroke]
        device, width = not entry["device"], round(self.rng.uniform(0.5, 4), 2)
        rule = "scale.device" if device else "scale.px"
        yield f"stroke-{entry['role']}", ("Strokes", f"{rule}({real(width)})"), lambda t, s: t["stroke"][stroke].update(device=device, value=width)
        motion, ms = self.fresh(list(range(len(self.tokens["motion"]))), lambda i: self.tokens["motion"][i]["ms"], lambda: self.rng.randrange(1, 2001))
        yield f"motion-{self.tokens['motion'][motion]['role']}", ("MOTIONS", f"Motion {{ duration_ms: {ms}, "), lambda t, s: t["motion"][motion].update(ms=ms)

    def test_seeded_valid_edits_keep_what_the_design_resolves_to(self):
        cases = [("base", None, lambda t, s: None), *self.permutations(), *self.ranges()]
        before = resolved(self.base)
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            for i, (label, follows, change) in enumerate(cases):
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
                        self.assertEqual(moved, set(), label)
                    else:
                        struct, expected = follows
                        self.assertEqual(len(moved), 1, f"{label}: {moved}")
                        field = moved.pop()
                        self.assertEqual(field[0], struct, label)
                        self.assertTrue(after[field].startswith(expected), f"{label}: {after[field]} is not {expected}")


if __name__ == "__main__":
    unittest.main()
