"""Generate and check scene-style's Rust values from the interface's design source (Python 3.11+).

usage:
  python tools/design.py generate   write crates/scene-style/src/generated.rs from design/*.json
  python tools/design.py check      exit 1 when the committed generated.rs differs from design/*.json

design/tokens.json and design/family-styles.json are the one source of every colour, size,
radius, stroke, blur, opacity and duration the interface draws. A restyle edits them and runs
`generate`; CI runs `check`, and scene-style's tests run the contrast and palette gate on the
generated values. Nothing here does colour arithmetic: the generator parses, checks the shape
and names, and writes data; the derivation and the gate are Rust.

Colour values are `#rrggbb`, `rgba(r,g,b,a)`, or a reference: `=canvas`, `=accent`, `=glow`
(theme inputs), `=<role>` (another colour role), `=sequential.<step>` (a ramp step, from 1), each
optionally followed by `/<alpha>`. A literal role carries a `derive` rule, or one per mode.
Numbers are read as written, as decimals, and must fit the Rust type they become.
Family-style numbers are logical pixels unless the key ends in Opacity (0 to 1), Ratio,
Ratios, Curvature (unitless), Count (a count) or Ms (milliseconds), and those words appear
nowhere else in a key; a radius, stroke or blur token, and a pixel key ending in Radius or
Stroke, is 0 or above, every other pixel size and space is above 0; a `{compact, normal,
comfortable}` object is a per-density size. A string under a key whose last word is in
ROLE_KEYS names an existing role of that kind; a role bound under Ink is gated as text and
one under Fill as a mark. Any other string is a keyword that becomes a variant of an enum
named for its family and key.
"""
import argparse
import json
from decimal import Decimal, InvalidOperation
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TOKENS = Path("design") / "tokens.json"
STYLES = Path("design") / "family-styles.json"
OUTPUT = Path("crates") / "scene-style" / "src" / "generated.rs"
MODES = ("dark", "light")
INPUTS = ("canvas", "accent", "glow")
DENSITIES = ("compact", "normal", "comfortable")
ROLE_PREFIXES = ("type-", "space-", "radius-", "stroke-", "blur-", "elevation-", "motion-", "glass-", "text-", "fill-")
UNITLESS = ("Opacity", "Ratio", "Ratios", "Curvature")
UNIT_WORDS = (*UNITLESS, "Count", "Ms")
MAY_BE_ZERO = ("Radius", "Stroke")
MAX_LIGHTS = 8
FLOAT_MAX = {"f32": Decimal("3.4028234663852886e38"), "f64": Decimal("1.7976931348623157e308")}
WHOLE_MAX = {"u16": 2**16 - 1, "u32": 2**32 - 1}
ROLE_KEYS = {
    "Ink": (("ColourRole",), "text"),
    "Fill": (("ColourRole",), "mark"),
    "Tint": (("ColourRole",), None),
    "Band": (("ColourRole",), None),
    "Baseline": (("ColourRole",), None),
    "Divider": (("ColourRole",), None),
    "Grid": (("ColourRole",), None),
    "Hatch": (("ColourRole",), None),
    "Rule": (("ColourRole",), None),
    "Tick": (("ColourRole",), None),
    "Track": (("ColourRole",), None),
    "Playhead": (("ColourRole",), None),
    "Font": (("TypeRole",), None),
    "Figure": (("TypeRole",), None),
    "Label": (("TypeRole",), None),
    "Radius": (("RadiusRole",), None),
    "Stroke": (("StrokeRole",), None),
    "Motion": (("MotionRole", "FollowerRole"), None),
    "Enter": (("MotionRole",), None),
    "Exit": (("MotionRole",), None),
    "Ramp": (("RampKind",), None),
}
HEX = re.compile(r"#([0-9a-fA-F]{6})")
RGBA = re.compile(r"rgba\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*([0-9.]+)\s*\)")
REF = re.compile(r"=([a-z][a-z0-9-]*)(?:\.(\d+))?(?:/([0-9.]+))?")
SHADOW = re.compile(r"(-?[0-9.]+)(?:px)?\s+(-?[0-9.]+)(?:px)?\s+(-?[0-9.]+)(?:px)?(?:\s+(-?[0-9.]+)(?:px)?)?\s+(rgba\([^)]*\)|#[0-9a-fA-F]{6})")
BEZIER = re.compile(r"cubic-bezier\(\s*([-0-9.]+)\s*,\s*([-0-9.]+)\s*,\s*([-0-9.]+)\s*,\s*([-0-9.]+)\s*\)")


class DesignError(Exception):
    pass


def fail(message):
    raise DesignError(message)


def pascal(name):
    words = re.split(r"[-_ ]+", name)
    words = [{"2xl": "Xxl", "3xl": "Xxxl"}.get(w, w) for w in words]
    out = "".join(w[:1].upper() + w[1:] for w in words if w)
    if not out or not out[0].isalpha():
        fail(f"{name!r} does not make a Rust name")
    return out


def snake(name):
    if "-" not in name and re.search(r"[A-Z]", name):
        name = re.sub(r"(?<!^)([A-Z])", r"_\1", name)
    words = [{"2xl": "xxl", "3xl": "xxxl"}.get(w, w) for w in re.split(r"[-_ ]+", name)]
    out = "_".join(w.lower() for w in words if w)
    if not re.fullmatch(r"[a-z][a-z0-9_]*", out):
        fail(f"{name!r} does not make a Rust name")
    return {"type": "r#type", "move": "r#move", "ref": "r#ref"}.get(out, out)


def decimal(value, where):
    if isinstance(value, bool):
        fail(f"{where}: expected a number, got {value!r}")
    if isinstance(value, (int, Decimal)):
        d = Decimal(value)
    elif isinstance(value, float):
        d = Decimal(repr(value))
    elif isinstance(value, str):
        try:
            d = Decimal(value)
        except InvalidOperation:
            fail(f"{where}: {value} is not a number")
    else:
        fail(f"{where}: expected a number, got {value!r}")
    if not d.is_finite():
        fail(f"{where}: {value} is not a finite number")
    return d


def is_number(value):
    return isinstance(value, (int, float, Decimal)) and not isinstance(value, bool)


def real(value, where, ty="f32"):
    d = decimal(value, where)
    if abs(d) > FLOAT_MAX[ty]:
        fail(f"{where}: {value} is too large for an {ty}")
    text = format(d.normalize(), "f")
    return text if "." in text else text + ".0"


def whole(value, where, ty="u32"):
    if isinstance(value, bool) or not isinstance(value, int) or not 0 <= value <= WHOLE_MAX[ty]:
        fail(f"{where}: {value!r} is not a whole number from 0 to {WHOLE_MAX[ty]} ({ty})")
    return str(value)


def strip_prefix(role, prefix, where):
    if not role.startswith(prefix):
        fail(f"{where}: role {role!r} should start with {prefix!r}")
    return role[len(prefix):]


def rgb(text, where):
    if m := HEX.fullmatch(text):
        n = int(m[1], 16)
        return (n >> 16, (n >> 8) & 255, n & 255), 1.0
    if m := RGBA.fullmatch(text):
        channels = tuple(int(m[i]) for i in (1, 2, 3))
        alpha = number(m[4], where)
        if any(c > 255 for c in channels) or not 0 <= alpha <= 1:
            fail(f"{where}: {text!r} is out of range")
        return channels, alpha
    fail(f"{where}: {text!r} is not #rrggbb or rgba(r,g,b,a)")


def srgb8(channels):
    return "Srgb8::new(%d, %d, %d)" % channels


def number(text, where):
    try:
        return Decimal(text)
    except InvalidOperation:
        fail(f"{where}: alpha {text} is not a number")


def alpha_opt(text, where):
    if text is None:
        return "None"
    alpha = number(text, where)
    if not 0 <= alpha <= 1:
        fail(f"{where}: alpha {text} is outside 0 to 1")
    return f"Some({real(alpha, where)})"


def size(value, where, zero=False):
    text = real(value, where)
    if decimal(value, where) < 0 or (decimal(value, where) == 0 and not zero):
        fail(f"{where}: {value} is below the floor; a radius, stroke or blur is 0 or above, any other size is above 0")
    return text


def key_words(key):
    return [w[:1].upper() + w[1:] for w in re.findall(r"^[a-z0-9]+|[A-Z][a-z0-9]*", key)]


class Gen:
    def __init__(self, tokens, styles):
        self.t = tokens
        self.s = styles
        self.out = []
        self.enums = {}
        self.sources = {m: {} for m in MODES}

    def w(self, line=""):
        self.out.append(line)

    def role_enum(self, name, roles, names=None):
        names = names or roles
        variants = [pascal(r) for r in names]
        if len(set(variants)) != len(variants):
            fail(f"{name}: two roles make the same name")
        self.enums[name] = dict(zip(roles, variants))
        self.w("#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]")
        self.w(f"pub enum {name} {{")
        for v in variants:
            self.w(f"    {v},")
        self.w("}")
        self.w()
        self.w(f"impl {name} {{")
        self.w(f"    pub const COUNT: usize = {len(roles)};")
        self.w(f"    pub const ALL: [Self; {len(roles)}] = [{', '.join('Self::' + v for v in variants)}];")
        self.w("    pub const fn name(self) -> &'static str {")
        self.w("        match self {")
        for r, v in zip(roles, variants):
            self.w(f"            Self::{v} => {json.dumps(r)},")
        self.w("        }")
        self.w("    }")
        self.w("}")
        self.w()

    def alpha_of(self, role, mode, seen=()):
        if role in seen:
            fail(f"colour.{role}: roles refer to each other in a cycle")
        source = self.sources[mode][role]
        if source[0] == "role":
            return source[2] if source[2] is not None else self.alpha_of(source[1], mode, (*seen, role))
        return source[1]

    def bindings(self):
        rows = [(f"{family}.{k}", k, v) for family, table in self.s.items() for k, v in table.items()]
        rows += [(f"followers.{e['role']}.{k}", k, v) for e in self.t["followers"] for k, v in e.items() if k not in ("role", "use")]
        return [(where, key, value) for where, key, value in rows if isinstance(value, str)]

    def role(self, enum, name, where):
        if name not in self.enums[enum]:
            fail(f"{where}: {name!r} is not a {enum}")
        return f"{enum}::{self.enums[enum][name]}"

    def table_struct(self, struct, enum, roles, fields, ty):
        names = [snake(f) for f in fields]
        self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
        self.w(f"pub struct {struct} {{")
        for n in names:
            self.w(f"    pub {n}: {ty},")
        self.w("}")
        self.w()
        self.w(f"impl {struct} {{")
        self.w(f"    pub const fn get(&self, role: {enum}) -> {ty} {{")
        self.w("        match role {")
        for r, n in zip(roles, names):
            self.w(f"            {enum}::{self.enums[enum][r]} => self.{n},")
        self.w("        }")
        self.w("    }")
        return names

    def generate(self):
        t, s = self.t, self.s
        self.w("//! Generated by `python tools/design.py generate` from design/tokens.json and design/family-styles.json; do not edit.")
        self.w("use crate::colour::{Colour, Srgb8};")
        self.w("use crate::gate::GateDesign;")
        self.w("use crate::glass::{Blend, ShadowLayer};")
        self.w("use crate::motion::{CubicBezier, Easing, Motion};")
        self.w("use crate::palette::RampKind;")
        self.w("use crate::scale::{ByDensity, Scale};")
        self.w("use crate::theme::{Anchor, Floor, FloorOn, Input, Keep, Mode, Rule, Source, ThemeInputs};")
        self.w("use crate::type_scale::TypeStyle;")
        self.w()
        self.colours()
        self.palettes()
        self.gate()
        self.type_scale()
        self.simple("SpaceRole", "Space", "space", "space-", size)
        self.simple("RadiusRole", "Radii", "radius", "radius-", lambda v, where: size(v, where, zero=True))
        self.strokes()
        self.simple("BlurRole", "Blurs", "blur", "blur-", lambda v, where: size(v, where, zero=True))
        self.focus_ring()
        self.elevation()
        self.glass()
        self.motion()
        self.followers()
        self.families()
        return "\n".join(self.out).rstrip() + "\n"

    def colours(self):
        t = self.t
        entries = t["colour"]
        roles = [e["role"] for e in entries]
        if len(set(roles)) != len(roles):
            fail("colour: a role is listed twice")
        self.role_enum("ColourRole", roles)
        self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
        self.w("pub struct ColourRoles {")
        for r in roles:
            self.w(f"    pub {snake(r)}: Colour,")
        self.w("}")
        self.w()
        self.w("impl ColourRoles {")
        self.w("    pub const fn get(&self, role: ColourRole) -> Colour {")
        self.w("        match role {")
        for r in roles:
            self.w(f"            ColourRole::{pascal(r)} => self.{snake(r)},")
        self.w("        }")
        self.w("    }")
        self.w()
        self.w(f"    pub(crate) const fn from_array(c: [Colour; {len(roles)}]) -> Self {{")
        self.w("        Self {")
        for i, r in enumerate(roles):
            self.w(f"            {snake(r)}: c[{i}],")
        self.w("        }")
        self.w("    }")
        self.w("}")
        self.w()

        inputs = t["themeInputs"]
        if set(inputs) != set(MODES):
            fail("themeInputs: give dark and light")
        for mode in MODES:
            i = inputs[mode]
            if i.get("mode") != mode:
                fail(f"themeInputs.{mode}: mode should be {mode}")
            channels = {}
            for k in INPUTS:
                channels[k], alpha = rgb(i[k], f"themeInputs.{mode}.{k}")
                if alpha != 1.0:
                    fail(f"themeInputs.{mode}.{k}: a theme input is opaque")
            self.w(f"pub(crate) const {mode.upper()}_INPUTS: ThemeInputs = ThemeInputs {{")
            self.w(f"    mode: Mode::{pascal(mode)},")
            for k in INPUTS:
                self.w(f"    {k}: {srgb8(channels[k])},")
            self.w(f"    contrast: {real(i['contrast'], f'themeInputs.{mode}.contrast')},")
            self.w("};")
            self.w()

        lo, hi = t["derivation"]["contrastRange"]
        if not decimal(lo, "derivation.contrastRange") <= decimal(hi, "derivation.contrastRange"):
            fail("derivation.contrastRange: give the lowest contrast first")
        self.w(f"pub(crate) const NEUTRAL_CHROMA_MIN: f64 = {real(t['derivation']['neutralChromaMin'], 'derivation.neutralChromaMin', 'f64')};")
        self.w(f"pub(crate) const CONTRAST_RANGE: (f64, f64) = ({real(lo, 'derivation.contrastRange', 'f64')}, {real(hi, 'derivation.contrastRange', 'f64')});")
        self.w()

        steps = {name: len(t[name]["dark"]) for name in ("sequential", "diverging")}
        deps = {r: set() for r in roles}
        mode_deps = {m: {r: set() for r in roles} for m in MODES}

        def depend(role, names):
            deps[role] |= set(names)
            mode_deps[mode][role] |= set(names)
        glass = t["glass"]
        panel = glass["surfaces"][glass["gatedSurface"]]
        panel_roles = {panel["tint"], panel["flatTint"], glass["backdrop"]["canvas"], *glass["backdrop"]["lights"]}
        calm_roles = {panel["tint"], glass["backdrop"]["canvas"]}

        def anchor(name, where, role):
            if name in INPUTS:
                return f"Anchor::Input(Input::{pascal(name)})"
            if name == "neutral":
                return "Anchor::Neutral"
            if name in deps:
                depend(role, [name])
                return f"Anchor::Role({self.role('ColourRole', name, where)})"
            fail(f"{where}: unknown anchor {name!r}")

        def rule(spec, where, role):
            unknown = set(spec) - {"from", "keep", "floor", "fade"}
            if unknown:
                fail(f"{where}: unknown keys {sorted(unknown)}")
            keep = spec.get("keep")
            if keep == "fixed":
                if "from" in spec:
                    fail(f"{where}: a fixed role names no anchor")
                k = "Keep::Fixed"
            elif keep in ("offset", "hue"):
                k = f"Keep::{pascal(keep)}({anchor(spec.get('from', ''), where, role)})"
            else:
                fail(f"{where}: keep is fixed, offset or hue")
            floor = "None"
            if f := spec.get("floor"):
                on = f["on"]
                floors.append((role, mode, on))
                if on == "calm":
                    depend(role, calm_roles)
                    target = "FloorOn::Calm"
                elif on == "panels":
                    depend(role, panel_roles)
                    target = "FloorOn::Panels"
                else:
                    depend(role, [on])
                    target = f"FloorOn::Role({self.role('ColourRole', on, where)})"
                floor = f"Some(Floor {{ ratio: {real(f['ratio'], where, 'f64')}, on: {target} }})"
            fade = "true" if spec.get("fade", False) is True else "false"
            return f"Rule {{ keep: {k}, floor: {floor}, fade: {fade} }}"

        floors = []
        self.w(f"pub(crate) const COLOUR_SOURCES: [[Source; {len(roles)}]; 2] = [")
        for mode in MODES:
            self.w("    [")
            for e in entries:
                role, where = e["role"], f"colour.{e['role']}.{mode}"
                value = e[mode]
                spec = e.get("derive")
                if isinstance(spec, dict) and set(spec) <= set(MODES):
                    spec = spec.get(mode)
                if value.startswith("="):
                    m = REF.fullmatch(value) or fail(f"{where}: {value!r} is not a reference")
                    if spec is not None:
                        fail(f"{where}: a reference follows its referent and takes no derive rule")
                    name, step, alpha = m[1], m[2], m[3]
                    if name in INPUTS and step is None:
                        src = f"Source::Input {{ input: Input::{pascal(name)}, alpha: {alpha_opt(alpha, where)} }}"
                        self.sources[mode][role] = ("input", 1.0 if alpha is None else number(alpha, where))
                    elif name in ("sequential", "diverging") and step is not None:
                        n = int(step)
                        if not 1 <= n <= steps[name]:
                            fail(f"{where}: {name} has steps 1 to {steps[name]}")
                        if alpha is not None:
                            fail(f"{where}: a ramp step takes no alpha")
                        src = f"Source::Ramp {{ ramp: RampKind::{pascal(name)}, step: {n - 1} }}"
                        self.sources[mode][role] = ("ramp", 1.0)
                    elif name in deps and step is None:
                        depend(role, [name])
                        src = f"Source::Role {{ role: {self.role('ColourRole', name, where)}, alpha: {alpha_opt(alpha, where)} }}"
                        self.sources[mode][role] = ("role", name, None if alpha is None else number(alpha, where))
                    else:
                        fail(f"{where}: {value!r} names nothing")
                else:
                    channels, alpha = rgb(value, where)
                    if spec is None:
                        fail(f"{where}: a literal role needs a derive rule")
                    src = f"Source::Literal {{ srgb: {srgb8(channels)}, alpha: {real(alpha, where)}, rule: {rule(spec, where, role)} }}"
                    self.sources[mode][role] = ("literal", alpha)
                self.w(f"        {src},")
            self.w("    ],")
        self.w("];")
        self.w()
        for role, mode, on in floors:
            if on not in ("calm", "panels") and (a := self.alpha_of(on, mode)) != 1:
                fail(f"colour.{role}.{mode}: its floor is measured on {on}, which is translucent in {mode} (alpha {a}); a floor is measured on an opaque colour")

        def resolve_order(listed):
            order, state = [], {}

            def visit(r, path):
                if state.get(r) == "done":
                    return
                if state.get(r) == "open":
                    cycle = path[path.index(r):] + [r]
                    edges = list(zip(cycle, cycle[1:]))
                    for m in MODES:
                        if all(b in mode_deps[m][a] for a, b in edges):
                            fail(f"colour: roles depend on each other in a cycle in {m}: " + " -> ".join(cycle))
                    each = "; ".join(f"{a} depends on {b} in {' and '.join(m for m in MODES if b in mode_deps[m][a])}" for a, b in edges)
                    fail(f"colour: {each}. One resolve order serves both modes, so a role may not depend on another in one mode while that one depends on it in the other")
                state[r] = "open"
                for d in sorted(deps[r]):
                    if d == r:
                        fail(f"colour.{r}: a role cannot derive from itself")
                    visit(d, path + [r])
                state[r] = "done"
                order.append(r)

            for r in listed:
                visit(r, [])
            return order

        for name, listed, test_only in (("RESOLVE_ORDER", roles, False), ("RESOLVE_ORDER_REVERSED", roles[::-1], True)):
            if test_only:
                self.w("#[cfg(test)]")
            self.w(f"pub(crate) const {name}: [ColourRole; {len(roles)}] = [")
            for r in resolve_order(listed):
                self.w(f"    ColourRole::{pascal(r)},")
            self.w("];")
            self.w()

    def palettes(self):
        t = self.t
        for name in ("series", "sequential", "diverging"):
            block = t[name]
            counts = {len(block[m]) for m in MODES}
            if len(counts) != 1:
                fail(f"{name}: dark and light need the same number of colours")
            n = counts.pop()
            if n < (1 if name == "series" else 2):
                fail(f"{name}: a ramp needs at least two steps" if name != "series" else "series: give at least one colour")
            const = name.upper()
            self.w(f"pub(crate) const {const}: [[Srgb8; {n}]; 2] = [")
            for mode in MODES:
                values = []
                for i, v in enumerate(block[mode]):
                    channels, alpha = rgb(v, f"{name}.{mode}[{i}]")
                    if alpha != 1.0:
                        fail(f"{name}.{mode}[{i}]: data colours are opaque")
                    values.append(srgb8(channels))
                self.w(f"    [{', '.join(values)}],")
            self.w("];")
            self.w()
        spec = t["sequential"].get("derive", {"keep": "fixed"})
        keep = spec.get("keep")
        if keep == "fixed":
            k = "Keep::Fixed"
        elif keep in ("offset", "hue") and spec.get("from") in INPUTS:
            k = f"Keep::{pascal(keep)}(Anchor::Input(Input::{pascal(spec['from'])}))"
        else:
            fail("sequential.derive: keep fixed, or offset or hue from a theme input")
        self.w(f"pub(crate) const SEQUENTIAL_KEEP: Keep = {k};")
        self.w()

    def gate(self):
        g, glass = self.t["gate"], self.t["glass"]
        gated = {"text": list(g["textRoles"]), "mark": list(g["markRoles"])}
        for where, key, value in self.bindings():
            kinds, gate = ROLE_KEYS.get(key_words(key)[-1], ((), None))
            if gate and value in self.enums["ColourRole"] and value not in gated[gate]:
                gated[gate].append(value)
        roles = [self.role("ColourRole", r, "gate.textRoles") for r in gated["text"]]
        marks = [self.role("ColourRole", r, "gate.markRoles") for r in gated["mark"]]
        panel = glass["surfaces"].get(glass["gatedSurface"]) or fail(f"glass.gatedSurface: {glass['gatedSurface']!r} is not a glass surface")
        backdrop = glass["backdrop"]
        canvas = backdrop["canvas"]
        self.role("ColourRole", canvas, "glass.backdrop.canvas")
        for mode in MODES:
            if (a := self.alpha_of(canvas, mode)) != 1:
                fail(f"glass.backdrop.canvas: {canvas} is translucent in {mode} (alpha {a}); the backdrop canvas is opaque")
        if glass["blend"] not in ("srgb", "linear"):
            fail("glass.blend is srgb or linear")
        if len(backdrop["lights"]) > MAX_LIGHTS:
            fail(f"glass.backdrop.lights: {len(backdrop['lights'])} lights; the gate measures every on/off corner of the lights and takes at most {MAX_LIGHTS}")
        lights = ", ".join(self.role("ColourRole", r, "glass.backdrop.lights") for r in backdrop["lights"])
        bands = ", ".join(f"({real(g['lightnessBand'][m][0], 'gate.lightnessBand', 'f64')}, {real(g['lightnessBand'][m][1], 'gate.lightnessBand', 'f64')})" for m in MODES)
        self.w(f"pub(crate) const MAX_LIGHTS: usize = {MAX_LIGHTS};")
        self.w()
        self.w("pub(crate) const GATE: GateDesign = GateDesign {")
        self.w(f"    canvas: {self.role('ColourRole', backdrop['canvas'], 'glass.backdrop.canvas')},")
        self.w(f"    lights: &[{lights}],")
        self.w(f"    tint: {self.role('ColourRole', panel['tint'], 'glass.surfaces.tint')},")
        self.w(f"    flat_tint: {self.role('ColourRole', panel['flatTint'], 'glass.surfaces.flatTint')},")
        self.w(f"    blend: Blend::{pascal(glass['blend'])},")
        self.w(f"    saturation: {real(glass['saturation'], 'glass.saturation')},")
        self.w(f"    text: {real(g['text'], 'gate.text', 'f64')},")
        self.w(f"    text_roles: &[{', '.join(roles)}],")
        self.w(f"    marks: {real(g['marks'], 'gate.marks', 'f64')},")
        self.w(f"    mark_roles: &[{', '.join(marks)}],")
        self.w(f"    cvd_target: {real(g['cvdTarget'], 'gate.cvdTarget', 'f64')},")
        self.w(f"    normal_floor: {real(g['normalFloor'], 'gate.normalFloor', 'f64')},")
        self.w(f"    chroma_floor: {real(g['chromaFloor'], 'gate.chromaFloor', 'f64')},")
        self.w(f"    lightness_band: [{bands}],")
        self.w("};")
        self.w()

    def type_scale(self):
        entries = self.t["type"]
        roles = [e["role"] for e in entries]
        names = [strip_prefix(r, "type-", "type") for r in roles]
        self.role_enum("TypeRole", roles, names)
        floor = self.t["typeMinSize"]
        self.w(f"pub(crate) const TYPE_MIN_SIZE: f32 = {size(floor, 'typeMinSize')};")
        self.w()
        fields = self.table_struct("TypeScale", "TypeRole", roles, names, "TypeStyle")
        self.w()
        self.w("    pub(crate) fn at(scale: Scale) -> Self {")
        self.w("        Self {")
        for e, n in zip(entries, fields):
            where = f"type.{e['role']}"
            if e["size"] < floor:
                fail(f"{where}: {e['size']} is below the {floor} px floor")
            tracking = e["tracking"]
            em = 0 if tracking == "0" else decimal(strip_suffix(tracking, "em", where), where)
            tabular = "true" if e["tabular"] is True else "false"
            self.w(f"            {n}: TypeStyle::new({size(e['size'], where)}, {size(e['line'], where)}, {whole(e['weight'], where, 'u16')}, {real(em, where)}, {tabular}, scale),")
        self.w("        }")
        self.w("    }")
        self.w("}")
        self.w()

    def simple(self, enum, struct, key, prefix, number=real):
        entries = self.t[key]
        roles = [e["role"] for e in entries]
        names = [strip_prefix(r, prefix, key) for r in roles]
        self.role_enum(enum, roles, names)
        fields = self.table_struct(struct, enum, roles, names, "f32")
        self.w()
        self.w("    pub(crate) fn at(scale: Scale) -> Self {")
        self.w("        Self {")
        for e, n in zip(entries, fields):
            self.w(f"            {n}: scale.px({number(e['value'], key + '.' + e['role'])}),")
        self.w("        }")
        self.w("    }")
        self.w("}")
        self.w()

    def strokes(self):
        entries = self.t["stroke"]
        roles = [e["role"] for e in entries]
        names = [strip_prefix(r, "stroke-", "stroke") for r in roles]
        self.role_enum("StrokeRole", roles, names)
        fields = self.table_struct("Strokes", "StrokeRole", roles, names, "f32")
        self.w()
        self.w("    pub(crate) fn at(scale: Scale) -> Self {")
        self.w("        Self {")
        for e, n in zip(entries, fields):
            value = size(e["value"], "stroke." + e["role"], zero=True)
            if e["device"] is True:
                self.w(f"            {n}: scale.device({value}),")
            else:
                self.w(f"            {n}: scale.px({value}),")
        self.w("        }")
        self.w("    }")
        self.w("}")
        self.w()

    def focus_ring(self):
        f = self.t["focusRing"]
        width = self.role("StrokeRole", f["width"], "focusRing.width")
        radius = self.role("RadiusRole", f["rowRadius"], "focusRing.rowRadius")
        self.w(f"pub(crate) const FOCUS_RING_WIDTH: StrokeRole = {width};")
        self.w()
        self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
        self.w("pub struct FocusRing {")
        self.w("    pub width: f32,")
        self.w("    pub offset: f32,")
        self.w("    pub gap: f32,")
        self.w("    pub row_radius: f32,")
        self.w("    pub colour: ColourRole,")
        self.w("    pub gap_colour: ColourRole,")
        self.w("}")
        self.w()
        self.w("impl FocusRing {")
        self.w("    pub(crate) fn at(scale: Scale, strokes: &Strokes, radii: &Radii) -> Self {")
        self.w("        Self {")
        self.w("            width: strokes.get(FOCUS_RING_WIDTH),")
        self.w(f"            offset: scale.px({real(f['offset'], 'focusRing.offset')}),")
        self.w(f"            gap: scale.px({real(f['gap'], 'focusRing.gap')}),")
        self.w(f"            row_radius: radii.get({radius}),")
        self.w(f"            colour: {self.role('ColourRole', f['colour'], 'focusRing.colour')},")
        self.w(f"            gap_colour: {self.role('ColourRole', f['gapColour'], 'focusRing.gapColour')},")
        self.w("        }")
        self.w("    }")
        self.w("}")
        self.w()

    def elevation(self):
        entries = self.t["elevation"]
        roles = [e["role"] for e in entries]
        names = [strip_prefix(r, "elevation-", "elevation") for r in roles]
        layers = {}
        for e in entries:
            for mode in MODES:
                where = f"elevation.{e['role']}.{mode}"
                parts = [p.strip() for p in split_top(e[mode])]
                parsed = []
                for p in parts:
                    m = SHADOW.fullmatch(p) or fail(f"{where}: {p!r} is not 'x y blur [spread] colour'")
                    channels, alpha = rgb(m[5], where)
                    parsed.append((real(m[1], where), real(m[2], where), size(m[3], where, zero=True),
                                   real(m[4] or 0, where), srgb8(channels), real(alpha, where)))
                layers[(e["role"], mode)] = parsed
        counts = {len(v) for v in layers.values()}
        if len(counts) != 1:
            fail("elevation: every shadow needs the same number of layers")
        self.w(f"pub const SHADOW_LAYERS: usize = {counts.pop()};")
        self.w()
        self.role_enum("ElevationRole", roles, names)
        fields = self.table_struct("Elevations", "ElevationRole", roles, names, "[ShadowLayer; SHADOW_LAYERS]")
        self.w()
        self.w("    pub(crate) fn at(mode: Mode, scale: Scale) -> Self {")
        self.w("        match mode {")
        for mode in MODES:
            self.w(f"            Mode::{pascal(mode)} => Self {{")
            for r, f in zip(roles, fields):
                items = ", ".join(f"ShadowLayer::new({x}, {y}, {b}, {sp}, Colour::new({c}, {a}), scale)" for x, y, b, sp, c, a in layers[(r, mode)])
                self.w(f"                {f}: [{items}],")
            self.w("            },")
        self.w("        }")
        self.w("    }")
        self.w("}")
        self.w()

    def glass(self):
        g = self.t["glass"]
        surfaces = g["surfaces"]
        roles = list(surfaces)
        self.role_enum("GlassSurface", roles)
        self.w("pub(crate) struct GlassSpec {")
        for k in ("tint", "flat_tint"):
            self.w(f"    pub {k}: ColourRole,")
        self.w("    pub blur: BlurRole,")
        self.w("    pub radius: RadiusRole,")
        self.w("    pub elevation: ElevationRole,")
        self.w("}")
        self.w()
        self.w("impl GlassSurface {")
        self.w("    pub(crate) const fn spec(self) -> GlassSpec {")
        self.w("        match self {")
        for r in roles:
            spec, where = surfaces[r], f"glass.surfaces.{r}"
            self.w(f"            Self::{pascal(r)} => GlassSpec {{")
            self.w(f"                tint: {self.role('ColourRole', spec['tint'], where)},")
            self.w(f"                flat_tint: {self.role('ColourRole', spec['flatTint'], where)},")
            self.w(f"                blur: {self.role('BlurRole', spec['blur'], where)},")
            self.w(f"                radius: {self.role('RadiusRole', spec['radius'], where)},")
            self.w(f"                elevation: {self.role('ElevationRole', spec['elevation'], where)},")
            self.w("            },")
        self.w("        }")
        self.w("    }")
        self.w("}")
        self.w()
        b = g["backdrop"]
        if g["blend"] not in ("srgb", "linear"):
            fail("glass.blend is srgb or linear")
        self.w(f"pub(crate) const GLASS_SATURATION: f32 = {real(g['saturation'], 'glass.saturation')};")
        self.w(f"pub(crate) const GLASS_BLEND: Blend = Blend::{pascal(g['blend'])};")
        self.w(f"pub(crate) const GLASS_HIGHLIGHT: ColourRole = {self.role('ColourRole', g['highlight'], 'glass.highlight')};")
        self.w(f"pub(crate) const GLASS_EDGE: ColourRole = {self.role('ColourRole', g['edge'], 'glass.edge')};")
        self.w(f"pub(crate) const GLASS_EDGE_WIDTH: StrokeRole = {self.role('StrokeRole', g['edgeWidth'], 'glass.edgeWidth')};")
        self.w(f"pub(crate) const BACKDROP_CANVAS: ColourRole = {self.role('ColourRole', b['canvas'], 'glass.backdrop')};")
        lights = ", ".join(self.role("ColourRole", r, "glass.backdrop.lights") for r in b["lights"])
        self.w(f"pub(crate) const BACKDROP_LIGHTS: [ColourRole; {len(b['lights'])}] = [{lights}];")
        self.w(f"pub(crate) const BACKDROP_BAKE_BLUR: BlurRole = {self.role('BlurRole', b['bakeBlur'], 'glass.backdrop.bakeBlur')};")
        self.w()

    def motion(self):
        entries = self.t["motion"]
        roles = [e["role"] for e in entries]
        names = [strip_prefix(r, "motion-", "motion") for r in roles]
        self.role_enum("MotionRole", roles, names)
        fields = self.table_struct("Motions", "MotionRole", roles, names, "Motion")
        self.w("}")
        self.w()
        self.w("pub(crate) const MOTIONS: Motions = Motions {")
        for e, n in zip(entries, fields):
            where = "motion." + e["role"]
            easing = e["easing"]
            if easing == "none":
                ez = "Easing::None"
            elif easing == "spring(critical)":
                ez = "Easing::Spring"
            elif m := BEZIER.fullmatch(easing):
                ez = "Easing::CubicBezier(CubicBezier { x1: %s, y1: %s, x2: %s, y2: %s })" % tuple(real(m[i], where) for i in range(1, 5))
            else:
                fail(f"{where}: easing is none, spring(critical) or cubic-bezier(x1, y1, x2, y2)")
            self.w(f"    {n}: Motion {{ duration_ms: {whole(e['ms'], where)}, easing: {ez} }},")
        self.w("};")
        self.w()
        self.w(f"pub(crate) const SPRING_OMEGA_SETTLE: f32 = {real(self.t['spring']['omegaSettle'], 'spring.omegaSettle')};")
        self.w()

    def followers(self):
        entries = self.t["followers"]
        roles = [e["role"] for e in entries]
        self.role_enum("FollowerRole", roles)
        self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
        self.w("pub struct Followers {")
        for e in entries:
            self.w(f"    pub {snake(e['role'])}: {pascal(e['role'])},")
        self.w("}")
        self.w()
        self.w("pub(crate) const FOLLOWERS: Followers = Followers {")
        for e in entries:
            body = ", ".join(f"{snake(k)}: {self.style_value(v, k, 'followers.' + e['role'], scaled=False)}" for k, v in e.items() if k not in ("role", "use"))
            self.w(f"    {snake(e['role'])}: {pascal(e['role'])} {{ {body} }},")
        self.w("};")
        self.w()
        for e in entries:
            self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
            self.w(f"pub struct {pascal(e['role'])} {{")
            for k, v in e.items():
                if k not in ("role", "use"):
                    self.w(f"    pub {snake(k)}: {self.style_type(v, k, 'followers', e['role'])},")
            self.w("}")
            self.w()

    def kind(self, key, value, where):
        if isinstance(value, bool):
            fail(f"{where}: booleans are not style values")
        words = key_words(key)
        if misplaced := [w for w in words[:-1] if w in UNIT_WORDS]:
            fail(f"{where}: the unit word {misplaced[0]} must end the key")
        last = words[-1] if words else ""
        if is_number(value):
            if last == "Ms":
                return "ms"
            if last == "Count":
                return "count"
            if last in UNITLESS:
                return "unitless"
            return "px"
        if isinstance(value, list):
            if not value or not all(is_number(v) for v in value):
                fail(f"{where}: a list holds numbers")
            return "list-unitless" if last in UNITLESS else "list-px"
        if isinstance(value, dict):
            if set(value) != set(DENSITIES):
                fail(f"{where}: an object is a per-density size with keys {', '.join(DENSITIES)}")
            return "density"
        if isinstance(value, str):
            if last in ROLE_KEYS:
                kinds = ROLE_KEYS[last][0]
                for enum in kinds:
                    if enum == "RampKind" and value in ("sequential", "diverging") or value in self.enums.get(enum, {}):
                        return enum
                fail(f"{where}: {value!r} is not a {' or '.join(kinds)}; a key ending in {last} names an existing role")
            if value.startswith(ROLE_PREFIXES):
                fail(f"{where}: {value!r} names no token role")
            return "keyword"
        fail(f"{where}: {value!r} is not a style value")

    def style_type(self, value, key, family, owner=None):
        kind = self.kind(key, value, f"{family}.{key}")
        return {"ms": "u32", "count": "u32", "unitless": "f32", "px": "f32", "density": "ByDensity",
                "list-unitless": f"[f32; {len(value) if isinstance(value, list) else 0}]",
                "list-px": f"[f32; {len(value) if isinstance(value, list) else 0}]",
                "keyword": pascal((owner or family) + "-" + snake(key))}.get(kind, kind)

    def style_value(self, value, key, where, scaled=True):
        kind = self.kind(key, value, where)
        zero = key_words(key)[-1] in MAY_BE_ZERO
        if kind in ("ms", "count"):
            return whole(value, where)
        if kind == "unitless":
            if key_words(key)[-1] == "Opacity" and not 0 <= decimal(value, where) <= 1:
                fail(f"{where}: an opacity is from 0 to 1, not {value}")
            return real(value, where)
        if kind == "px":
            return size(value, where, zero)
        if kind == "list-unitless":
            return "[" + ", ".join(real(v, where) for v in value) + "]"
        if kind == "list-px":
            return "[" + ", ".join(size(v, where, zero) for v in value) + "]"
        if kind == "density":
            return "ByDensity { " + ", ".join(f"{d}: {size(value[d], f'{where}.{d}', zero)}" for d in DENSITIES) + " }"
        if kind == "RampKind":
            return f"RampKind::{pascal(value)}"
        if kind == "keyword":
            return None
        return self.role(kind, value, where)

    def families(self):
        s = self.s
        structs = []
        for family, table in s.items():
            struct = pascal(family) + "Style"
            structs.append((family, struct))
            keyword_enums = []
            self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
            self.w(f"pub struct {struct} {{")
            for key, value in table.items():
                ty = self.style_type(value, key, family)
                if self.kind(key, value, f"{family}.{key}") == "keyword":
                    keyword_enums.append((ty, value))
                self.w(f"    pub {snake(key)}: {ty},")
            self.w("}")
            self.w()
            for ty, value in keyword_enums:
                self.w("#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]")
                self.w(f"pub enum {ty} {{")
                self.w(f"    {pascal(value)},")
                self.w("}")
                self.w()
            self.w(f"impl {struct} {{")
            self.w("    pub(crate) fn at(scale: Scale) -> Self {")
            self.w("        Self {")
            for key, value in table.items():
                where = f"{family}.{key}"
                kind = self.kind(key, value, where)
                v = self.style_value(value, key, where)
                if kind == "keyword":
                    v = f"{self.style_type(value, key, family)}::{pascal(value)}"
                elif kind == "px":
                    v = f"scale.px({v})"
                elif kind == "list-px":
                    v = f"{v}.map(|v| scale.px(v))"
                elif kind == "density":
                    v = f"{v}.at(scale)"
                self.w(f"            {snake(key)}: {v},")
            self.w("        }")
            self.w("    }")
            self.w("}")
            self.w()
        self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
        self.w("pub struct FamilyStyles {")
        for family, struct in structs:
            self.w(f"    pub {snake(family)}: {struct},")
        self.w("}")
        self.w()
        self.w("impl FamilyStyles {")
        self.w("    pub fn at(scale: Scale) -> Self {")
        self.w("        Self {")
        for family, struct in structs:
            self.w(f"            {snake(family)}: {struct}::at(scale),")
        self.w("        }")
        self.w("    }")
        self.w("}")


def strip_suffix(text, suffix, where):
    if not text.endswith(suffix):
        fail(f"{where}: {text!r} should end in {suffix!r}")
    return text[: -len(suffix)]


def split_top(text):
    parts, depth, start = [], 0, 0
    for i, ch in enumerate(text):
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
        elif ch == "," and depth == 0:
            parts.append(text[start:i])
            start = i + 1
    parts.append(text[start:])
    return parts


def render(root=ROOT):
    tokens = json.loads((root / TOKENS).read_text(encoding="utf-8"), parse_float=Decimal)
    styles = json.loads((root / STYLES).read_text(encoding="utf-8"), parse_float=Decimal)
    return Gen(tokens, styles).generate()


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("command", choices=("generate", "check"))
    parser.add_argument("--root", type=Path, default=ROOT)
    args = parser.parse_args(argv)
    try:
        text = render(args.root)
    except (DesignError, KeyError, ValueError) as error:
        print(f"FAIL design source: {error}")
        return 1
    path = args.root / OUTPUT
    if args.command == "generate":
        path.write_text(text, encoding="utf-8", newline="\n")
        print(f"wrote {OUTPUT.as_posix()}")
        return 0
    current = path.read_text(encoding="utf-8") if path.is_file() else ""
    if current.replace("\r\n", "\n") != text:
        print(f"FAIL {OUTPUT.as_posix()} does not match design/*.json; run python tools/design.py generate")
        return 1
    print(f"{OUTPUT.as_posix()} matches design/*.json")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
