"""Generate and check scene-style's Rust values from the interface's design source (Python 3.11+).

usage:
  python tools/design.py generate   write crates/scene-style/src/generated.rs and the generated files of
                                    blood/pkg/draw/style from design/*.json
  python tools/design.py check      exit 1 when a committed file differs from design/*.json

design/tokens.json and design/family-styles.json are the one source of every colour, size,
radius, stroke, blur, opacity and duration the interface draws. A restyle edits them and runs
`generate`; CI runs `check`, and scene-style's tests run the contrast and palette gate on the
generated values. Nothing here does colour arithmetic: the generator parses, checks the shape
and names, and writes data; the derivation and the gate are Rust.

Colour values are `#rrggbb`, `rgba(r,g,b,a)`, or a reference: `=canvas`, `=accent`, `=glow`
(theme inputs), `=<role>` (another colour role), `=sequential.<step>` (a ramp step, from 1), each
optionally followed by `/<alpha>`. A literal role carries a `derive` rule, or one per mode, and may
carry `contrast` ends per mode: its colour at the lowest and at the highest contrast. A shadow's
colour may name a colour role, `=<role>`, optionally followed by `/<alpha>`.
Numbers are read as written, as decimals, and are written into Rust as authored; each must fit
the Rust type it becomes, and a size must stay above 0 as that type holds it.

design/schema.json declares both files: every key, its kind and its range, so a Rust type is
never inferred from a value. A family-style key takes the kind its last word's rule gives, or the
kind its explicit entry gives; families and followers list their keys, and a key not listed, a
listed key missing, or a value of the wrong shape is refused by name. A key holding Min may not
be above its partner holding Max. Emitted names may not be Rust's reserved words or collide.

Every colour a widget draws comes through a family binding: a role, or {role, on, opacity}. A
binding whose kind is colour:text or colour:mark is a pairing: the gate measures its role, at
the opacity key it names, on each surface it names at every coverage of the backdrop lights,
against the text or the mark floor. A surface is a stack joined by `+`: first the ground it lies
on (a name from glass.surfaces, or backdrop for the bare backdrop: the canvas and its lights,
unsaturated and untinted; the panel when none is named), then the colour:surface
bindings of the same family laid over it, each at its own opacity key. An opacity key of kind opacity:series
is a pairing of every series colour at that opacity. Each lens face's inks, and the veil's, are
pairings on the bare backdrop under the face's fill and under its fillEdge, at the face's opacity.
gate.pending names pairings still below
their floor, each with its reason and the figure it measures today (`at`); each is held to that
figure and refused below it, and `check` and `generate` print them.

What the gate guarantees: a theme, built in or custom and at any contrast, is refused by name
unless every pairing the design declares clears its floor, or a pending pairing its recorded
figure, on each surface it names, on the full and the flat tier of the glass that surface lies on
at every coverage of the backdrop lights; and every series slot clears the mark floor and keeps the palette's separation
rules. It is measured on the composite of the colours with their alphas packed to 8 bits (steps
of 1/255) and the backdrop shader's saturation, before the render target rounds the composite to
8 bits: rgba(194,194,194,0.6) on black measures 4.5188 there, and its 8-bit pixel #747474
measures 4.49295. Nothing else is covered: a colour a widget composes for itself, such as the
label ink widget-core's readable_on picks over a fill, is outside the gate. `tools/check-widget-literals.py --colour-roles`
lists those uses, and for now reports them rather than refusing them.
"""
import argparse
import json
from fractions import Fraction
from decimal import Context, Decimal, InvalidOperation, localcontext
import re
import sys
from pathlib import Path
from types import SimpleNamespace

import design_blood

ROOT = Path(__file__).resolve().parents[1]
TOKENS = Path("design") / "tokens.json"
STYLES = Path("design") / "family-styles.json"
SCHEMA = Path("design") / "schema.json"
OUTPUT = Path("crates") / "scene-style" / "src" / "generated.rs"
MODES = ("dark", "light")
INPUTS = ("canvas", "accent", "glow")
DENSITIES = ("compact", "normal", "comfortable")
UNIT_WORDS = ("Opacity", "Ratio", "Ratios", "Curvature", "Count", "Ms")
with localcontext(Context(prec=400)):
    ROUNDS_TO_ZERO = {"f32": Decimal(2) ** -150, "f64": Decimal(2) ** -1075}
    OVERFLOWS = {"f32": Decimal(2) ** 128 - Decimal(2) ** 103, "f64": Decimal(2) ** 1024 - Decimal(2) ** 970}
F32_MAX = Fraction(2**24 - 1) * Fraction(2) ** 104
WHOLE_MAX = {"u16": 2**16 - 1, "u32": 2**32 - 1}
RENDERER_LIGHTS = 2
BACKDROP = "backdrop"
RENDERER_RAMP_STOPS = 16
ROLE_KINDS = {"colour": "ColourRole", "type": "TypeRole", "radius": "RadiusRole", "stroke": "StrokeRole", "motion": "MotionRole", "follower": "FollowerRole", "elevation": "ElevationRole"}
RUST_RESERVED = {
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn", "for",
    "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static",
    "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while", "abstract", "become", "box", "do",
    "final", "gen", "macro", "override", "priv", "try", "typeof", "unsized", "virtual", "yield",
}
HEX = re.compile(r"#([0-9a-fA-F]{6})")
RGBA = re.compile(r"rgba\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*([0-9.]+)\s*\)")
REF = re.compile(r"=([a-z][a-z0-9-]*)(?:\.(\d+))?(?:/([0-9.]+))?")
SHADOW = re.compile(r"(-?[0-9.]+)(?:px)?\s+(-?[0-9.]+)(?:px)?\s+(-?[0-9.]+)(?:px)?(?:\s+(-?[0-9.]+)(?:px)?)?\s+(rgba\([^)]*\)|#[0-9a-fA-F]{6}|=[a-z][a-z0-9-]*(?:/[0-9.]+)?)")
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
    if out in RUST_RESERVED:
        fail(f"{name!r} makes {out!r}, a reserved word in Rust")
    return out


def snake(name):
    if "-" not in name and re.search(r"[A-Z]", name):
        name = re.sub(r"(?<!^)([A-Z])", r"_\1", name)
    words = [{"2xl": "xxl", "3xl": "xxxl"}.get(w, w) for w in re.split(r"[-_ ]+", name)]
    out = "_".join(w.lower() for w in words if w)
    if not re.fullmatch(r"[a-z][a-z0-9_]*", out):
        fail(f"{name!r} does not make a Rust name")
    if out in RUST_RESERVED:
        fail(f"{name!r} makes {out!r}, a reserved word in Rust")
    return out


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


def shown(value):
    if isinstance(value, list):
        return "[" + ", ".join(shown(v) for v in value) + "]"
    return str(value) if isinstance(value, (int, float, Decimal)) and not isinstance(value, bool) else repr(value)


def is_number(value):
    return isinstance(value, (int, float, Decimal)) and not isinstance(value, bool)


def real(value, where, ty="f32"):
    d = decimal(value, where)
    if d.copy_abs() >= OVERFLOWS[ty]:
        fail(f"{where}: {value} is too large for an {ty}")
    text = format(d, "f")
    if "." in text:
        text = text.rstrip("0").rstrip(".")
    return text if "." in text else text + ".0"


def as_f32(d):
    x = abs(Fraction(d))
    if x == 0:
        return Fraction(0)
    e = max(x.numerator.bit_length() - x.denominator.bit_length() - 24, -149)
    while x / Fraction(2) ** e >= 2**24 and e >= -149:
        e += 1
    while e > -149 and x / Fraction(2) ** e < 2**23:
        e -= 1
    held = round(x / Fraction(2) ** e) * Fraction(2) ** e
    return held if d > 0 else -held


def whole(value, where, ty="u32", low=0):
    d = decimal(value, where) if is_number(value) else None
    if d is None or d != d.to_integral_value() or not low <= d <= WHOLE_MAX[ty]:
        fail(f"{where}: {shown(value)} is not a whole number from {low} to {WHOLE_MAX[ty]} ({ty})")
    return str(int(d))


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


def size(value, where, zero=False, ty="f32"):
    text = real(value, where, ty)
    d = decimal(value, where)
    if d < 0:
        fail(f"{where}: {value} is below 0; a size is 0 or above")
    if not zero and d <= ROUNDS_TO_ZERO[ty]:
        fail(f"{where}: {value} is 0 as an {ty}; this size is above 0")
    return text


def positive(value, where, ty="f32"):
    text = real(value, where, ty)
    if decimal(value, where) <= ROUNDS_TO_ZERO[ty]:
        fail(f"{where}: {shown(value)} is not above 0 as an {ty}")
    return text


def bounded(value, where, low=None, high=None, ty="f32"):
    text = real(value, where, ty)
    d = decimal(value, where)
    if low is not None and d < low or high is not None and d > high:
        fail(f"{where}: {value} is outside {low if low is not None else '-inf'} to {high if high is not None else 'inf'}")
    return text


def check_shape(value, spec, where):
    if spec == "any":
        return
    if spec == "text":
        if not isinstance(value, str):
            fail(f"{where}: {value!r} is not text")
        return
    if spec == "number":
        if not is_number(value):
            fail(f"{where}: {value!r} is not a number")
        return
    if spec == "bool":
        if not isinstance(value, bool):
            fail(f"{where}: {value!r} is not true or false")
        return
    if isinstance(spec, list):
        if not isinstance(value, list):
            fail(f"{where}: {value!r} is not a list")
        if len(spec) > 1 and len(value) != spec[1]:
            fail(f"{where}: holds {len(value)} values; the schema gives {spec[1]}")
        for i, item in enumerate(value):
            name = item.get("role") if isinstance(item, dict) else None
            check_shape(item, spec[0], f"{where}.{name}" if isinstance(name, str) else f"{where}[{i}]")
        return
    if not isinstance(value, dict):
        fail(f"{where}: {value!r} is not an object")
    for key, item in value.items():
        rule = spec.get(key, spec.get(key + "?", spec.get("*")))
        if rule is None:
            fail(f"{where}.{key}: not a key of {where}")
        check_shape(item, rule, f"{where}.{key}")
    for key in spec:
        if key != "*" and not key.endswith("?") and key not in value:
            fail(f"{where}.{key}: missing")


def key_words(key):
    return [w[:1].upper() + w[1:] for w in re.findall(r"^[a-z0-9]+|[A-Z][a-z0-9]*", key)]


class Gen:
    def __init__(self, tokens, styles, schema):
        self.t = tokens
        self.s = styles
        self.schema = schema
        self.types = set()
        self.out = []
        self.enums = {}
        self.sources = {m: {} for m in MODES}

    def w(self, line=""):
        self.out.append(line)

    def role_enum(self, name, roles, names=None, meta=None):
        names = names or roles
        variants = [pascal(r) for r in names]
        if len(set(variants)) != len(variants):
            fail(f"{name}: two roles make the same name")
        self.typename(name)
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
        if meta:
            fns = ["name", *(fn for fn, _ in meta)]
            ty = ", ".join(["&str"] * len(fns))
            self.w(f"    const META: [({ty}); {len(roles)}] = [")
            for i, r in enumerate(roles):
                self.w(f"        ({', '.join(json.dumps(x) for x in (r, *(column[i] for _, column in meta)))}),")
            self.w("    ];")
            for at, fn in enumerate(fns):
                self.w(f"    pub const fn {fn}(self) -> &'static str {{")
                self.w(f"        Self::META[self as usize].{at}")
                self.w("    }")
            self.w("}")
            self.w()
            return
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

    def typename(self, name):
        if name in self.types:
            fail(f"two declarations make the Rust type {name}")
        self.types.add(name)
        return name

    def kind_of(self, owner, key):
        words = key_words(key)
        if misplaced := [w for w in words[:-1] if w in UNIT_WORDS]:
            fail(f"{owner}.{key}: the unit word {misplaced[0]} must end the key")
        explicit = self.schema["explicit"].get(f"{owner}.{key}")
        if explicit is not None:
            return explicit
        return self.schema["rules"].get(words[-1] if words else "", self.schema["default"])

    def colour_class(self, family, key):
        kind = self.kind_of(family, key)
        if not (isinstance(kind, str) and kind.split(":")[0] == "colour"):
            return None
        return kind.partition(":")[2] or "decoration"

    def glass_tints(self):
        owned = [*self.t["appearance"]["glass"]["surfaces"], *self.t["appearance"]["chromeGlass"]["surfaces"]]
        return {self.t["glass"]["surfaces"][name][key] for name in owned if name in self.t["glass"]["surfaces"] for key in ("tint", "flatTint")}

    def binding(self, where, value):
        if isinstance(value, str):
            return value, ["panel"], None
        if not isinstance(value, dict) or not isinstance(value.get("role"), str) or set(value) - {"role", "on", "opacity"}:
            fail(f"{where}: {shown(value)} is not a ColourRole, nor a {{role, on, opacity}} binding")
        on = value.get("on", ["panel"])
        if not isinstance(on, list) or not on or not all(isinstance(x, str) for x in on):
            fail(f"{where}.on: give a list of surfaces")
        opacity = value.get("opacity")
        if opacity is not None and not isinstance(opacity, str):
            fail(f"{where}.opacity: name an opacity key")
        return value["role"], on, opacity

    def opacity_of(self, family, ref, where):
        if ref is None:
            return "1.0"
        owner, _, key = ref.rpartition(".")
        owner = owner or family
        table = self.s.get(owner, {})
        if key not in table or self.kind_of(owner, key) not in ("opacity", "opacity:series"):
            fail(f"{where}.opacity: {ref!r} is not an opacity key")
        return bounded(table[key], f"{owner}.{key}", 0, 1)

    def pairings(self):
        out = []
        for family, table in self.s.items():
            for key, value in table.items():
                cls = self.colour_class(family, key)
                if cls is None:
                    continue
                where = f"{family}.{key}"
                role, on, opacity = self.binding(where, value)
                self.role("ColourRole", role, where)
                if cls in ("surface", "decoration") and on != ["panel"]:
                    fail(f"{where}: a {cls} lies on the panel; only an ink or a mark names what it is drawn on")
                if cls == "decoration" and opacity is not None:
                    fail(f"{where}: a decoration takes no opacity key")
                if cls not in ("text", "mark"):
                    continue
                stacks = []
                grounds = [*self.t["glass"]["surfaces"], BACKDROP]
                for surface in on:
                    names = surface.split("+")
                    if names[0] in grounds and names[0] in table:
                        fail(f"{where}.on: {names[0]!r} names both a glass surface and a key of {family}")
                    ground = names.pop(0) if names[0] in grounds else "panel"
                    layers = []
                    for name in names:
                        if name not in table or self.colour_class(family, name) != "surface":
                            fail(f"{where}.on: {name!r} is not a surface of {family}, nor a glass surface")
                        band, _, band_opacity = self.binding(f"{family}.{name}", table[name])
                        self.role("ColourRole", band, f"{family}.{name}")
                        layers.append((band, self.opacity_of(family, band_opacity, f"{family}.{name}")))
                    stacks.append((ground, layers))
                self.role("ColourRole", role, where)
                out.append((where, role, cls, stacks, self.opacity_of(family, opacity, where)))
        for family, table in self.s.items():
            for key, value in table.items():
                if self.kind_of(family, key) == "opacity:series":
                    out.append((f"{family}.{key}", None, "mark", [("panel", [])], bounded(value, f"{family}.{key}", 0, 1)))
        ring = self.t["focusRing"]["colour"]
        self.role("ColourRole", ring, "focusRing.colour")
        out.append(("focusRing.colour", ring, "mark", [("panel", [])], "1.0"))
        lens = self.t["lens"]
        laid = [(f"lens.faces.{name}", face, bounded(face.get("opacity", 1), f"lens.faces.{name}.opacity", 0, 1)) for name, face in lens["faces"].items()]
        laid.append(("lens.veil", {"fill": lens["veil"]["fill"], "fillEdge": lens["veil"]["fill"], "inks": lens["veil"]["inks"]}, "1.0"))
        for where, face, opacity in laid:
            if not face["inks"]:
                fail(f"{where}.inks: empty; a face names the inks drawn on it")
            for key in ("fill", "fillEdge"):
                self.role("ColourRole", face[key], f"{where}.{key}")
            keys = ["fill"] if face["fillEdge"] == face["fill"] else ["fill", "fillEdge"]
            stacks = [(BACKDROP, [(face[key], opacity)]) for key in keys]
            for ink in face["inks"]:
                self.role("ColourRole", ink, f"{where}.inks")
                out.append((f"{where}.{ink}", ink, "text", stacks, "1.0"))
        return out

    def role(self, enum, name, where):
        if name not in self.enums[enum]:
            fail(f"{where}: {name!r} is not a {enum}")
        return f"{enum}::{self.enums[enum][name]}"

    def table_struct(self, struct, enum, roles, fields, ty, mapped=False):
        names = [snake(f) for f in fields]
        self.typename(struct)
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
        if mapped:
            self.w()
            self.w(f"    pub(crate) fn map(&self, f: impl Fn({enum}, {ty}) -> {ty}) -> Self {{")
            self.w("        Self {")
            for r, n in zip(roles, names):
                self.w(f"            {n}: f({enum}::{self.enums[enum][r]}, self.{n}),")
            self.w("        }")
            self.w("    }")
        return names

    def generate(self):
        t, s = self.t, self.s
        self.w("//! Generated by `python tools/design.py generate` from design/tokens.json and design/family-styles.json; do not edit.")
        self.w("use crate::appearance::{ChartMotionSetting, CornersSetting, GlassSetting};")
        self.w("use crate::colour::{Colour, Srgb8};")
        self.w("use crate::gate::{GateDesign, Ground, Pairing, PairingInk as Ink};")
        self.w("use crate::library::{BackdropStyle, BuiltInTheme, Corners, PanelStyle, Pattern, ThemeFonts, ThemeHalf, ThemeKind, ThemeStyle};")
        self.w("use crate::glass::{Bevel, Ellipse, FaceDesign, FrostDesign, HoverDesign, LensDesign, LensSpecular, Refraction, ShadowInk, ShadowLayer, ShadowSpec, VeilDesign};")
        self.w("use crate::motion::{CubicBezier, Easing, Motion};")
        self.w("use crate::palette::RampKind;")
        self.w("use crate::scale::{ByDensity, Density, Scale};")
        self.w("use crate::theme::{Anchor, Ends, Floor, FloorOn, Input, Keep, Mode, Rule, Source, ThemeInputs};")
        self.w("use crate::type_scale::{TypeSpec, TypeStyle};")
        self.w()
        self.colours()
        self.palettes()
        self.gate()
        self.type_scale()
        self.simple("SpaceRole", "Space", "space", "space-", size, mapped=True)
        self.grid()
        self.control_density()
        self.simple("RadiusRole", "Radii", "radius", "radius-", lambda v, where: size(v, where, zero=True), mapped=True, scaled=False)
        self.strokes()
        self.simple("BlurRole", "Blurs", "blur", "blur-", lambda v, where: size(v, where, zero=True), mapped=True)
        self.focus_ring()
        self.elevation()
        self.glass()
        self.lens()
        self.motion()
        self.followers()
        self.appearance()
        self.themes()
        self.families()
        self.compiled()
        return "\n".join(self.out).rstrip() + "\n"

    def compiled(self):
        text = compact(self.t)
        if '"##' in text:
            fail('tokens.json: holds the text "##, which the compiled copy cannot carry in a raw string')
        self.w()
        self.w(f'pub(crate) const COMPILED_TOKENS: &str = r##"{text}"##;')

    def colours(self):
        t = self.t
        entries = t["colour"]
        roles = [e["role"] for e in entries]
        if len(set(roles)) != len(roles):
            fail("colour: a role is listed twice")
        self.role_enum("ColourRole", roles, meta=[(name, [e.get(key, "") for e in entries]) for name, key in (("group", "group"), ("usage", "use"))])
        self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
        self.w("pub struct ColourRoles([Colour; ColourRole::COUNT]);")
        self.w()
        self.w("impl ColourRoles {")
        self.w("    pub const fn get(&self, role: ColourRole) -> Colour {")
        self.w("        self.0[role as usize]")
        self.w("    }")
        self.w()
        self.w("    pub fn get_mut(&mut self, role: ColourRole) -> &mut Colour {")
        self.w("        &mut self.0[role as usize]")
        self.w("    }")
        self.w()
        self.w("    pub(crate) const fn from_array(c: [Colour; ColourRole::COUNT]) -> Self {")
        self.w("        Self(c)")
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
        panel = glass["surfaces"].get("panel") or fail("glass.surfaces.panel: missing; the gate measures text and marks on the panel surface")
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

        def floor_expr(f, where, role):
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
            ratio = real(f["ratio"], where, "f64")
            return f"Floor {{ ratio: {ratio}, on: {target} }}"

        def ends_expr(entry, where):
            pair = entry.get("contrast", {}).get(mode)
            if pair is None:
                return "None"
            colours = []
            for i, end in enumerate(pair):
                channels, alpha = rgb(end, f"{where}.contrast[{i}]")
                colours.append(f"Colour::new({srgb8(channels)}, {real(alpha, where)})")
            return f"Some(Ends {{ soft: {colours[0]}, strong: {colours[1]} }})"

        def rule(spec, where, role, ends="None"):
            unknown = set(spec) - {"from", "keep", "floor"}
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
            floor = f"Some({floor_expr(f, where, role)})" if (f := spec.get("floor")) else "None"
            return f"Rule {{ keep: {k}, floor: {floor}, contrast: {ends} }}"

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
                    name, step, alpha = m[1], m[2], m[3]
                    if e.get("contrast", {}).get(mode) is not None:
                        fail(f"{where}: a reference follows its referent and takes no contrast ends")
                    if spec is not None and not (isinstance(spec, dict) and set(spec) == {"floor"} and name in deps and step is None):
                        fail(f"{where}: a reference follows its referent and takes no derive rule")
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
                        if alpha is None and name in self.glass_tints():
                            fail(f"{where}: {value!r}: a colour may not alias a glass tint: appearance settings rewrite the tint and would not follow")
                        depend(role, [name])
                        if spec is not None:
                            src = f"Source::Floored {{ role: {self.role('ColourRole', name, where)}, alpha: {alpha_opt(alpha, where)}, floor: {floor_expr(spec['floor'], where, role)} }}"
                        else:
                            src = f"Source::Role {{ role: {self.role('ColourRole', name, where)}, alpha: {alpha_opt(alpha, where)} }}"
                        self.sources[mode][role] = ("role", name, None if alpha is None else number(alpha, where))
                    else:
                        fail(f"{where}: {value!r} names nothing")
                else:
                    channels, alpha = rgb(value, where)
                    if spec is None:
                        fail(f"{where}: a literal role needs a derive rule")
                    src = f"Source::Literal {{ srgb: {srgb8(channels)}, alpha: {real(alpha, where)}, rule: {rule(spec, where, role, ends_expr(e, where))} }}"
                    self.sources[mode][role] = ("literal", alpha)
                self.w(f"        {src},")
            self.w("    ],")
        self.w("];")
        self.w()
        for role, mode, on in floors:
            if on not in ("calm", "panels") and (a := self.alpha_of(on, mode)) != 1:
                fail(f"colour.{role}.{mode}: its floor is measured on {on}, which is translucent in {mode} (alpha {a}); a floor is measured on an opaque colour")

        def resolve_order(listed, mode):
            order, state = [], {}

            def visit(r, path):
                if state.get(r) == "done":
                    return
                if state.get(r) == "open":
                    fail(f"colour: roles depend on each other in a cycle in {mode}: " + " -> ".join(path[path.index(r):] + [r]))
                state[r] = "open"
                for d in sorted(mode_deps[mode][r]):
                    if d == r:
                        fail(f"colour.{r}: a role cannot derive from itself")
                    visit(d, path + [r])
                state[r] = "done"
                order.append(r)

            for r in listed:
                visit(r, [])
            return order

        self.w(f"pub(crate) const RESOLVE_ORDER: [[ColourRole; {len(roles)}]; 2] = [")
        for mode in MODES:
            order = resolve_order(roles, mode)
            self.w(f"    [{', '.join(f'ColourRole::{pascal(r)}' for r in order)}],")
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
            if name != "series" and n > RENDERER_RAMP_STOPS:
                fail(f"{name}: {n} steps; the renderer draws a ramp of at most {RENDERER_RAMP_STOPS}")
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
        pairings = self.pairings()
        names = {name for name, *_ in pairings}
        self.pending = []
        for i, entry in enumerate(g["pending"]):
            name = entry["pairing"]
            if name not in names:
                fail(f"gate.pending[{i}]: {name!r} is not a pairing; a pairing is a binding whose kind is colour:text or colour:mark")
            if name in [n for n, *_ in self.pending]:
                fail(f"gate.pending[{i}]: {name!r} is listed twice")
            self.pending.append((name, entry["reason"], bounded(entry["at"], f"gate.pending[{i}].at", 0, None, "f64")))
        for m in MODES:
            low, high = g["lightnessBand"][m]
            if not 0 <= decimal(low, "gate.lightnessBand") <= decimal(high, "gate.lightnessBand") <= 1:
                fail(f"gate.lightnessBand.{m}: give a band from 0 to 1, lowest first")
        backdrop = glass["backdrop"]
        canvas = backdrop["canvas"]
        self.role("ColourRole", canvas, "glass.backdrop.canvas")
        for mode in MODES:
            if (a := self.alpha_of(canvas, mode)) != 1:
                fail(f"glass.backdrop.canvas: {canvas} is translucent in {mode} (alpha {a}); the backdrop canvas is opaque")
        if len(backdrop["lights"]) != RENDERER_LIGHTS:
            fail(f"glass.backdrop.lights: {len(backdrop['lights'])} lights; the renderer draws exactly {RENDERER_LIGHTS}")
        lights = ", ".join(self.role("ColourRole", r, "glass.backdrop.lights") for r in backdrop["lights"])
        bands = ", ".join(f"({real(g['lightnessBand'][m][0], 'gate.lightnessBand', 'f64')}, {real(g['lightnessBand'][m][1], 'gate.lightnessBand', 'f64')})" for m in MODES)
        self.w(f"pub(crate) const RENDERER_RAMP_STOPS: usize = {RENDERER_RAMP_STOPS};")
        self.w()
        self.w("pub(crate) const GATE: GateDesign = GateDesign {")
        self.w(f"    canvas: {self.role('ColourRole', backdrop['canvas'], 'glass.backdrop.canvas')},")
        self.w(f"    lights: &[{lights}],")
        tints = ", ".join(f"({self.role('ColourRole', spec['tint'], f'glass.surfaces.{name}.tint')}, {self.role('ColourRole', spec['flatTint'], f'glass.surfaces.{name}.flatTint')})" for name, spec in glass["surfaces"].items())
        self.w(f"    glass: [{tints}],")
        self.w(f"    saturation: {real(glass['saturation'], 'glass.saturation')},")
        self.w(f"    text: {positive(g['text'], 'gate.text', 'f64')},")
        self.w(f"    marks: {positive(g['marks'], 'gate.marks', 'f64')},")
        self.w(f"    cvd_target: {real(g['cvdTarget'], 'gate.cvdTarget', 'f64')},")
        self.w(f"    normal_floor: {real(g['normalFloor'], 'gate.normalFloor', 'f64')},")
        self.w(f"    series_apart: {positive(g['seriesApart'], 'gate.seriesApart', 'f64')},")
        self.w(f"    chroma_floor: {real(g['chromaFloor'], 'gate.chromaFloor', 'f64')},")
        self.w(f"    lightness_band: [{bands}],")
        self.w("    pairings: &[")
        for name, role, cls, stacks, opacity in pairings:
            ink = "Ink::Series" if role is None else f"Ink::Role({self.role('ColourRole', role, name)})"
            on = ", ".join(f"({'Ground::Backdrop' if ground == BACKDROP else f'Ground::Glass(GlassSurface::{pascal(ground)})'}, &[" + ", ".join(f"({self.role('ColourRole', band, name)}, {o})" for band, o in layers) + "])" for ground, layers in stacks)
            self.w(f"        Pairing {{ name: {json.dumps(name)}, ink: {ink}, text: {'true' if cls == 'text' else 'false'}, on: &[{on}], opacity: {opacity} }},")
        self.w("    ],")
        self.w(f"    pending: &[{', '.join(f'({json.dumps(n)}, {at})' for n, _, at in self.pending)}],")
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
        self.w("        let d = crate::live::get().map_or(&TYPE_SPECS, |live| &live.type_specs);")
        self.w("        Self {")
        for i, n in enumerate(fields):
            self.w(f"            {n}: d[{i}].at(scale),")
        self.w("        }")
        self.w("    }")
        self.w("}")
        self.w()
        self.w(f"pub(crate) const TYPE_SPECS: [TypeSpec; {len(entries)}] = [")
        for e in entries:
            where = f"type.{e['role']}"
            if e["size"] < floor:
                fail(f"{where}: {e['size']} is below the {floor} px floor")
            tracking = e["tracking"]
            em = 0 if tracking == "0" else decimal(strip_suffix(tracking, "em", where), where)
            tabular = "true" if e["tabular"] else "false"
            self.w(f"    TypeSpec {{ size: {size(e['size'], where)}, line: {size(e['line'], where)}, weight: {whole(e['weight'], where, 'u16')}, tracking: {real(em, where)}, tabular: {tabular} }},")
        self.w("];")
        self.w()

    def simple(self, enum, struct, key, prefix, number=real, mapped=False, scaled=True):
        entries = self.t[key]
        roles = [e["role"] for e in entries]
        names = [strip_prefix(r, prefix, key) for r in roles]
        self.role_enum(enum, roles, names)
        fields = self.table_struct(struct, enum, roles, names, "f32", mapped)
        values = [number(e["value"], f"{key}.{e['role']}") for e in entries]
        if not scaled:
            self.w("}")
            self.w()
            return
        const = key.upper()
        self.w()
        self.w("    pub(crate) fn at(scale: Scale) -> Self {")
        self.w(f"        let d = crate::live::get().map_or(&{const}, |live| &live.{key});")
        self.w("        Self {")
        for n in fields:
            self.w(f"            {n}: scale.px(d.{n}),")
        self.w("        }")
        self.w("    }")
        self.w("}")
        self.w()
        self.w(f"pub(crate) const {const}: {struct} = {struct} {{ {', '.join(f'{n}: {v}' for n, v in zip(fields, values))} }};")
        self.w()

    def grid(self):
        g = self.t["grid"]
        self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
        self.w("pub struct Grid {")
        self.w("    pub row: f32,")
        self.w("    pub gap: f32,")
        self.w("    pub least: f32,")
        self.w("}")
        self.w()
        self.w("impl Grid {")
        self.w("    pub(crate) fn at(scale: Scale) -> Self {")
        self.w("        let d = crate::live::get().map_or(&GRID, |live| &live.grid);")
        self.w("        Self {")
        self.w("            row: scale.px(d.row),")
        self.w("            gap: scale.px(d.gap),")
        self.w("            least: scale.px(d.least),")
        self.w("        }")
        self.w("    }")
        self.w("}")
        self.w()
        self.w(f"pub(crate) const GRID: Grid = Grid {{ row: {size(g['row'], 'grid.row')}, gap: {size(g['gap'], 'grid.gap', zero=True)}, least: {size(g['least'], 'grid.least')} }};")
        self.w()

    def control_density(self):
        cd = self.t["controlDensity"]
        choice = cd["choice"]
        if choice not in DENSITIES:
            fail(f"controlDensity.choice: {choice!r} is not one of {', '.join(DENSITIES)}")
        scales = {}
        for d in DENSITIES:
            where = f"controlDensity.scale.{d}"
            scales[d] = (decimal(cd["scale"][d], where), positive(cd["scale"][d], where))
        if not scales["compact"][0] <= scales["normal"][0] <= scales["comfortable"][0]:
            fail("controlDensity.scale: give compact <= normal <= comfortable")
        self.w(f"pub const CONTROL_DENSITY: Density = Density::{pascal(choice)};")
        self.w(f"pub const CONTROL_DENSITY_SCALE: f32 = {scales[choice][1]};")
        self.w()
        self.w("pub(crate) fn control_density() -> f32 {")
        self.w("    crate::live::get().map_or(CONTROL_DENSITY_SCALE, |live| live.control_density)")
        self.w("}")
        self.w()

    def strokes(self):
        entries = self.t["stroke"]
        roles = [e["role"] for e in entries]
        names = [strip_prefix(r, "stroke-", "stroke") for r in roles]
        self.role_enum("StrokeRole", roles, names)
        fields = self.table_struct("Strokes", "StrokeRole", roles, names, "f32", mapped=True)
        self.w()
        self.w("    pub(crate) fn at(scale: Scale) -> Self {")
        self.w("        let d = crate::live::get().map_or(&STROKE, |live| &live.stroke);")
        self.w("        Self {")
        for e, n in zip(entries, fields):
            self.w(f"            {n}: scale.{'device' if e['device'] else 'px'}(d.{n}),")
        self.w("        }")
        self.w("    }")
        self.w("}")
        self.w()
        values = ", ".join(f"{n}: {size(e['value'], 'stroke.' + e['role'], zero=True)}" for e, n in zip(entries, fields))
        self.w(f"pub(crate) const STROKE: Strokes = Strokes {{ {values} }};")
        self.w(f"pub(crate) const STROKE_DEVICE: [bool; {len(entries)}] = [{', '.join('true' if e['device'] else 'false' for e in entries)}];")
        self.w()

    def focus_ring(self):
        f = self.t["focusRing"]
        width = self.role("StrokeRole", f["width"], "focusRing.width")
        radius = self.role("RadiusRole", f["rowRadius"], "focusRing.rowRadius")
        self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
        self.w("pub(crate) struct FocusRingDesign {")
        self.w("    pub width: StrokeRole,")
        self.w("    pub offset: f32,")
        self.w("    pub gap: f32,")
        self.w("    pub row_radius: RadiusRole,")
        self.w("    pub colour: ColourRole,")
        self.w("    pub gap_colour: ColourRole,")
        self.w("}")
        self.w()
        self.w(
            f"pub(crate) const FOCUS_RING: FocusRingDesign = FocusRingDesign {{ width: {width}, offset: {real(f['offset'], 'focusRing.offset')}, gap: {real(f['gap'], 'focusRing.gap')}, "
            f"row_radius: {radius}, colour: {self.role('ColourRole', f['colour'], 'focusRing.colour')}, gap_colour: {self.role('ColourRole', f['gapColour'], 'focusRing.gapColour')} }};"
        )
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
        self.w("        let d = crate::live::get().map_or(&FOCUS_RING, |live| &live.focus_ring);")
        self.w("        Self {")
        self.w("            width: strokes.get(d.width),")
        self.w("            offset: scale.px(d.offset),")
        self.w("            gap: scale.px(d.gap),")
        self.w("            row_radius: radii.get(d.row_radius),")
        self.w("            colour: d.colour,")
        self.w("            gap_colour: d.gap_colour,")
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
                    if ref := REF.fullmatch(m[5]):
                        if ref[2] is not None:
                            fail(f"{where}: {m[5]!r}: a shadow names a colour role, not a ramp step")
                        role = self.role("ColourRole", ref[1], where)
                        colour = f"ShadowInk::Role {{ role: {role}, alpha: {'None' if ref[3] is None else 'Some(' + bounded(ref[3], where, 0, 1) + ')'} }}"
                    else:
                        channels, alpha = rgb(m[5], where)
                        colour = f"ShadowInk::Literal(Colour::new({srgb8(channels)}, {real(alpha, where)}))"
                    parsed.append((real(m[1], where), real(m[2], where), size(m[3], where, zero=True), real(m[4] or 0, where), colour))
                layers[(e["role"], mode)] = parsed
        counts = {len(v) for v in layers.values()}
        if len(counts) != 1:
            fail("elevation: every shadow needs the same number of layers")
        self.w(f"pub const SHADOW_LAYERS: usize = {counts.pop()};")
        self.w()
        self.role_enum("ElevationRole", roles, names)
        fields = self.table_struct("Elevations", "ElevationRole", roles, names, "[ShadowLayer; SHADOW_LAYERS]")
        self.w()
        self.w("    pub(crate) fn at(mode: Mode, scale: Scale, colour: &ColourRoles) -> Self {")
        self.w("        let d = &crate::live::get().map_or(&ELEVATIONS, |live| &live.elevations)[mode.index()];")
        self.w("        Self {")
        for i, f in enumerate(fields):
            self.w(f"            {f}: d[{i}].map(|layer| layer.at(scale, colour)),")
        self.w("        }")
        self.w("    }")
        self.w("}")
        self.w()
        self.w(f"pub(crate) const ELEVATIONS: [[[ShadowSpec; SHADOW_LAYERS]; {len(roles)}]; 2] = [")
        for mode in MODES:
            self.w("    [")
            for r in roles:
                items = ", ".join(f"ShadowSpec {{ x: {x}, y: {y}, blur: {b}, spread: {sp}, ink: {c} }}" for x, y, b, sp, c in layers[(r, mode)])
                self.w(f"        [{items}],")
            self.w("    ],")
        self.w("];")
        self.w()

    def glass(self):
        g = self.t["glass"]
        surfaces = g["surfaces"]
        roles = list(surfaces)
        if BACKDROP in roles:
            fail(f"glass.surfaces.{BACKDROP}: {BACKDROP} names the bare backdrop a pairing may lie on; a glass surface takes another name")
        self.role_enum("GlassSurface", roles)
        self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
        self.w("pub(crate) struct GlassSpec {")
        for k in ("tint", "flat_tint"):
            self.w(f"    pub {k}: ColourRole,")
        self.w("    pub blur: BlurRole,")
        self.w("    pub saturation: [f32; 2],")
        self.w("    pub rim: f32,")
        self.w("    pub solid: bool,")
        self.w("    pub radius: RadiusRole,")
        self.w("    pub elevation: ElevationRole,")
        self.w("}")
        self.w()
        self.w("impl GlassSurface {")
        self.w("    pub(crate) fn spec(self) -> GlassSpec {")
        self.w("        crate::live::get().map_or(&GLASS_SPECS, |live| &live.glass)[self as usize]")
        self.w("    }")
        self.w("}")
        self.w()
        self.w(f"pub(crate) const GLASS_SPECS: [GlassSpec; {len(roles)}] = [")
        for r in roles:
            spec, where = surfaces[r], f"glass.surfaces.{r}"
            saturation = ", ".join(bounded(spec["saturation"][m], f"{where}.saturation.{m}", low=0, high=4) for m in MODES)
            self.w("    GlassSpec {")
            self.w(f"        tint: {self.role('ColourRole', spec['tint'], where)},")
            self.w(f"        flat_tint: {self.role('ColourRole', spec['flatTint'], where)},")
            self.w(f"        blur: {self.role('BlurRole', spec['blur'], where)},")
            self.w(f"        saturation: [{saturation}],")
            self.w(f"        rim: {bounded(spec['rim'], f'{where}.rim', low=0, high=1)},")
            self.w(f"        solid: {'true' if spec['solid'] else 'false'},")
            self.w(f"        radius: {self.role('RadiusRole', spec['radius'], where)},")
            self.w(f"        elevation: {self.role('ElevationRole', spec['elevation'], where)},")
            self.w("    },")
        self.w("];")
        self.w()
        b = g["backdrop"]
        self.w(f"pub(crate) const GLASS_SATURATION: f32 = {real(g['saturation'], 'glass.saturation')};")
        self.w()
        self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
        self.w("pub(crate) struct GlassFinish {")
        self.w("    pub highlight: ColourRole,")
        self.w("    pub edge: ColourRole,")
        self.w("    pub edge_width: StrokeRole,")
        self.w("    pub grain: f32,")
        self.w("}")
        self.w()
        self.w(
            f"pub(crate) const GLASS_FINISH: GlassFinish = GlassFinish {{ highlight: {self.role('ColourRole', g['highlight'], 'glass.highlight')}, edge: {self.role('ColourRole', g['edge'], 'glass.edge')}, "
            f"edge_width: {self.role('StrokeRole', g['edgeWidth'], 'glass.edgeWidth')}, grain: {bounded(g['grain'], 'glass.grain', low=0, high=3.9)} }};"
        )
        self.w()
        self.w("pub(crate) fn glass_finish() -> GlassFinish {")
        self.w("    crate::live::get().map_or(GLASS_FINISH, |live| live.glass_finish)")
        self.w("}")
        self.w()
        if not g["legible"]:
            fail("glass.legible: empty; the material keeps at least one text role legible")
        legible = ", ".join(self.role("ColourRole", r, "glass.legible") for r in g["legible"])
        self.w(f"pub(crate) const GLASS_LEGIBLE: [ColourRole; {len(g['legible'])}] = [{legible}];")
        self.w(f"pub(crate) const BACKDROP_CANVAS: ColourRole = {self.role('ColourRole', b['canvas'], 'glass.backdrop')};")
        lights = ", ".join(self.role("ColourRole", r, "glass.backdrop.lights") for r in b["lights"])
        self.w(f"pub(crate) const BACKDROP_LIGHTS: [ColourRole; {len(b['lights'])}] = [{lights}];")
        self.w(f"pub(crate) const BACKDROP_BAKE_BLUR: BlurRole = {self.role('BlurRole', b['bakeBlur'], 'glass.backdrop.bakeBlur')};")
        self.w()

    def lens(self):
        g = self.t["lens"]
        faces = g["faces"]
        self.role_enum("LensFaceRole", list(faces))
        colour = lambda name, where: self.role("ColourRole", name, where)
        unit = lambda v, where: bounded(v, where, 0, 4)

        def ellipse(spec, where):
            centre = ", ".join(real(v, f"{where}.centre") for v in spec["centre"])
            radii = ", ".join(positive(v, f"{where}.radii") for v in spec["radii"])
            return f"Ellipse {{ centre: [{centre}], radii: [{radii}] }}"

        def per_mode(spec, where, check):
            return "[" + ", ".join(check(spec[m], f"{where}.{m}") for m in MODES) + "]"

        fill, sheen, spec, bevel, bend, frost, hover, veil = (g[k] for k in ("fill", "sheen", "specular", "bevel", "refraction", "frost", "hover", "veil"))
        low, high = fill["stops"]
        if not 0 <= decimal(low, "lens.fill.stops") < decimal(high, "lens.fill.stops"):
            fail("lens.fill.stops: give two stops from 0, lowest first")
        if decimal(bend["min"], "lens.refraction.min") > decimal(bend["max"], "lens.refraction.max"):
            fail(f"lens.refraction.min: {bend['min']} is above lens.refraction.max ({bend['max']})")
        self.w("pub(crate) const LENS: LensDesign = LensDesign {")
        self.w(f"    fill: {ellipse(fill, 'lens.fill')},")
        self.w(f"    fill_stops: [{real(low, 'lens.fill.stops')}, {real(high, 'lens.fill.stops')}],")
        self.w(f"    sheen: {ellipse(sheen, 'lens.sheen')},")
        self.w(f"    sheen_reach: {positive(sheen['reach'], 'lens.sheen.reach')},")
        self.w(
            f"    specular: LensSpecular {{ offset: {real(spec['offset'], 'lens.specular.offset')}, spread: {real(spec['spread'], 'lens.specular.spread')}, "
            f"blur: {size(spec['blur'], 'lens.specular.blur', zero=True)}, ring: {size(spec['ring'], 'lens.specular.ring', zero=True)}, glow: {size(spec['glow'], 'lens.specular.glow', zero=True)} }},"
        )
        self.w(f"    bevel: Bevel {{ fraction: {bounded(bevel['fraction'], 'lens.bevel.fraction', 0, 0.5)}, min: {size(bevel['min'], 'lens.bevel.min', zero=True)} }},")
        self.w(
            f"    refraction: Refraction {{ fraction: {bounded(bend['fraction'], 'lens.refraction.fraction', 0)}, "
            f"min: {size(bend['min'], 'lens.refraction.min', zero=True)}, max: {size(bend['max'], 'lens.refraction.max', zero=True)} }},"
        )
        self.w(
            f"    frost: FrostDesign {{ blur: {size(frost['blur'], 'lens.frost.blur', zero=True)}, "
            f"saturation: {per_mode(frost['saturation'], 'lens.frost.saturation', unit)}, brightness: {per_mode(frost['brightness'], 'lens.frost.brightness', unit)} }},"
        )
        self.w("    faces: [")
        for name, face in faces.items():
            where = f"lens.faces.{name}"
            layers = ", ".join(f"{snake(k)}: " + (f"Some({colour(face[k], f'{where}.{k}')})" if k in face else "None") for k in ("lit", "shade", "ring", "glow", "sheen"))
            self.w(
                f"        FaceDesign {{ fill: {colour(face['fill'], f'{where}.fill')}, fill_edge: {colour(face['fillEdge'], f'{where}.fillEdge')}, "
                f"opacity: {bounded(face.get('opacity', 1), f'{where}.opacity', 0, 1)}, {layers}, ink: {colour(face['inks'][0], f'{where}.inks')}, "
                f"shadow: {self.role('ElevationRole', face['shadow'], f'{where}.shadow')} }},"
            )
        self.w("    ],")
        self.w(
            f"    hover: HoverDesign {{ glow: {colour(hover['glow'], 'lens.hover.glow')}, lift: {per_mode(hover['lift'], 'lens.hover.lift', unit)}, "
            f"shadow: {self.role('ElevationRole', hover['shadow'], 'lens.hover.shadow')}, "
            f"press_scale: {positive(hover['pressScale'], 'lens.hover.pressScale')}, press_lift: {unit(hover['pressLift'], 'lens.hover.pressLift')} }},"
        )
        self.w(
            f"    veil: VeilDesign {{ fill: {colour(veil['fill'], 'lens.veil.fill')}, blur: {size(veil['blur'], 'lens.veil.blur', zero=True)}, "
            f"saturation: {unit(veil['saturation'], 'lens.veil.saturation')}, brightness: {unit(veil['brightness'], 'lens.veil.brightness')}, "
            f"fade: {bounded(veil['fade'], 'lens.veil.fade', 0, 1)}, reach: {size(veil['reach'], 'lens.veil.reach', zero=True)} }},"
        )
        self.w(f"    flat: {colour(g['flat'], 'lens.flat')},")
        self.w("};")
        self.w()

    def motion(self):
        entries = self.t["motion"]
        roles = [e["role"] for e in entries]
        names = [strip_prefix(r, "motion-", "motion") for r in roles]
        self.role_enum("MotionRole", roles, names)
        fields = self.table_struct("Motions", "MotionRole", roles, names, "Motion", mapped=True)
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
                if not all(0 <= decimal(m[i], where) <= 1 for i in (1, 3)):
                    fail(f"{where}: a cubic-bezier's x controls are from 0 to 1")
                ez = "Easing::CubicBezier(CubicBezier { x1: %s, y1: %s, x2: %s, y2: %s })" % tuple(real(m[i], where) for i in range(1, 5))
            else:
                fail(f"{where}: easing is none, spring(critical) or cubic-bezier(x1, y1, x2, y2)")
            self.w(f"    {n}: Motion {{ duration_ms: {whole(e['ms'], where)}, easing: {ez} }},")
        self.w("};")
        self.w()
        self.w(f"pub(crate) const SPRING_OMEGA_SETTLE: f32 = {positive(self.t['spring']['omegaSettle'], 'spring.omegaSettle')};")
        self.w()

    def followers(self):
        entries = self.t["followers"]
        declared = self.schema["followers"]
        roles = [e["role"] for e in entries]
        if set(roles) != set(declared):
            fail(f"followers: give exactly {', '.join(declared)}")
        self.role_enum("FollowerRole", roles)
        self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
        self.w("pub struct Followers {")
        for e in entries:
            self.w(f"    pub {snake(e['role'])}: {pascal(e['role'])},")
        self.w("}")
        self.w()
        bodies = {}
        for e in entries:
            owner = f"followers.{e['role']}"
            table = {k: v for k, v in e.items() if k not in ("role", "use")}
            fields = self.fields(owner, table, declared[e["role"]], pascal(e["role"]), scaled=False)
            bodies[e["role"]] = fields
        self.w("impl Followers {")
        self.w("    pub(crate) fn scaled(self, ms: impl Fn(u32) -> u32) -> Self {")
        self.w("        Self {")
        for e in entries:
            role = snake(e["role"])
            durations = {snake(k) for k in declared[e["role"]] if self.kind_of(f"followers.{e['role']}", k) == "ms"}
            body = ", ".join(f"{name}: ms(self.{role}.{name})" if name in durations else f"{name}: self.{role}.{name}" for name, _, _, _ in bodies[e["role"]])
            self.w(f"            {role}: {pascal(e['role'])} {{ {body} }},")
        self.w("        }")
        self.w("    }")
        self.w()
        self.w("    pub(crate) fn read(r: &crate::live::Reader) -> Result<Self, String> {")
        self.w("        r.followers()?;")
        self.w("        Ok(Self {")
        for e in entries:
            owner = f"followers.{e['role']}"
            keys = list(declared[e["role"]])
            reads = ", ".join(f"{name}: {self.reading(owner, key, ty, variants)}" for key, (name, ty, _, variants) in zip(keys, bodies[e["role"]]))
            self.w(f"            {snake(e['role'])}: {{")
            self.w(f"                let t = r.follower({json.dumps(e['role'])}, &[{', '.join(json.dumps(k) for k in keys)}])?;")
            self.w(f"                {pascal(e['role'])} {{ {reads} }}")
            self.w("            },")
        self.w("        })")
        self.w("    }")
        self.w("}")
        self.w()
        self.w("pub(crate) const FOLLOWERS: Followers = Followers {")
        for e in entries:
            body = ", ".join(f"{name}: {expr}" for name, _, expr, _ in bodies[e["role"]])
            self.w(f"    {snake(e['role'])}: {pascal(e['role'])} {{ {body} }},")
        self.w("};")
        self.w()
        for e in entries:
            self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
            self.w(f"pub struct {self.typename(pascal(e['role']))} {{")
            for name, ty, _, _ in bodies[e["role"]]:
                self.w(f"    pub {name}: {ty},")
            self.w("}")
            self.w()
            self.keyword_enums(bodies[e["role"]])

    def setting_range(self, entry, where):
        low, reference, high = (as_f32(decimal(entry[k], f"{where}.{k}")) for k in ("min", "reference", "max"))
        if not 0 <= low <= reference < high or reference <= 0:
            fail(f"{where}: give 0 <= min <= reference < max with reference above 0, as each is held in an f32")
        return f"reference: {real(entry['reference'], where)}, min: {real(entry['min'], where)}, max: {real(entry['max'], where)}"

    def appearance(self):
        a = self.t["appearance"]
        opacity = a["floatingOpacity"]
        defaults = []
        for surface in ("menus", "hovers", "popups", "dialogs"):
            where = f"appearance.floatingOpacity.{surface}"
            value = whole(opacity[surface], where, low=50)
            if int(value) > 100:
                fail(f"{where}: opacity cannot exceed 100 percent")
            defaults.append(value)
        self.w(f"pub const FLOATING_OPACITY: [u8; 4] = [{', '.join(defaults)}];")
        claimed = {}
        for key, const in (("glass", "GLASS_SETTING"), ("chromeGlass", "CHROME_GLASS_SETTING")):
            entry, where = a[key], f"appearance.{key}"
            for surface in entry["surfaces"]:
                if surface in claimed:
                    fail(f"{where}.surfaces: {surface!r} follows one setting only")
                claimed[surface] = where
            surfaces = ", ".join(self.role("GlassSurface", s, f"{where}.surfaces") for s in entry["surfaces"])
            offset = size(entry["blurOffset"], f"{where}.blurOffset", zero=True)
            self.w(f"pub(crate) const {const}: GlassSetting = GlassSetting {{ {self.setting_range(entry, where)}, blur_offset: {offset}, surfaces: &[{surfaces}] }};")
        glass = self.t["glass"]
        users = [(f"glass.surfaces.{name}.{key}", spec[key], claimed.get(name, "no setting")) for name, spec in glass["surfaces"].items() for key in ("blur", "tint", "flatTint")]
        users.append(("glass.backdrop.bakeBlur", glass["backdrop"]["bakeBlur"], "no setting"))
        for at, (where, role, owner) in enumerate(users):
            for other, other_role, other_owner in users[:at]:
                if role == other_role and owner != other_owner:
                    fail(f"{where}: {role} is also {other}, which follows {other_owner} while this follows {owner}; a role a setting writes has that one owner")
        entry, where = a["corners"], "appearance.corners"
        self.w(f"pub(crate) const CORNERS_SETTING: CornersSetting = CornersSetting {{ {self.setting_range(entry, where)}, role_max: {positive(entry['roleMax'], f'{where}.roleMax')} }};")
        round_role = next((r for r in self.t["radius"] if r["role"] == "radius-round"), None)
        if round_role is None or decimal(round_role["value"], "radius.radius-round") <= decimal(entry["roleMax"], f"{where}.roleMax"):
            fail(f"{where}.roleMax: radius-round is the round corner and stays above roleMax")
        self.w(f"pub const ROUND: f32 = {real(round_role['value'], 'radius.radius-round')};")
        entry, where = a["chartMotion"], "appearance.chartMotion"
        feel = {k: whole(entry[k], f"{where}.{k}", low=1) for k in ("snappyMs", "smoothMs", "cinematicMs")}
        roles = ", ".join(self.role("MotionRole", r, f"{where}.roles") for r in entry["roles"])
        motions = {m["role"]: m["ms"] for m in self.t["motion"]}
        scaled = [(f"motion.{r}", motions[r]) for r in entry["roles"]]
        scaled += [(f"followers.{f['role']}.{k}", v) for f in self.t["followers"] for k, v in f.items() if k not in ("role", "use") and self.kind_of(f"followers.{f['role']}", k) == "ms"]
        smooth = int(feel["smoothMs"])
        for key in ("snappyMs", "cinematicMs"):
            for name, value in scaled:
                ms = int(whole(value, name))
                if ms > 0 and (ms * int(feel[key]) + smooth // 2) // smooth == 0:
                    fail(f"{where}.{key}: scales {name} from {ms} ms to 0 ms; a chart duration stays above 0 at every choice")
        self.w(f"pub(crate) const CHART_MOTION_SETTING: ChartMotionSetting = ChartMotionSetting {{ snappy_ms: {feel['snappyMs']}, smooth_ms: {feel['smoothMs']}, cinematic_ms: {feel['cinematicMs']}, roles: &[{roles}] }};")
        self.w()

    def themes(self):
        t = self.t
        kinds = {"built-in": "BuiltIn", "palette": "Palette", "signature": "Signature"}
        backdrops = ("ambient", "solid", "image", "clear")
        patterns = ("none", "grid", "grain", "contours", "scanlines")
        panels = ("glass", "flat", "outlined")
        corner_keys = [r["role"][len("radius-"):] for r in t["radius"]]
        role_max = decimal(t["appearance"]["corners"]["roleMax"], "appearance.corners.roleMax")
        glass = t["appearance"]["glass"]
        slots = len(t["series"]["dark"])
        entries = t["themes"]
        ids = [e["id"] for e in entries]
        if len(set(ids)) != len(ids):
            fail("themes: an id is listed twice")
        if not entries or entries[0]["kind"] != "built-in" or any(e["kind"] == "built-in" for e in entries[1:]):
            fail("themes: the built-in theme comes first and only once")
        self.w(f"pub const BUILT_IN_THEMES: [BuiltInTheme; {len(entries)}] = [")
        for e in entries:
            where = f"themes.{e['id']}"
            if not re.fullmatch(r"[a-z][a-z0-9-]*", e["id"]):
                fail(f"{where}: an id is lowercase words joined by hyphens")
            if e["kind"] not in kinds:
                fail(f"{where}.kind: one of {', '.join(kinds)}")
            built_in = e["kind"] == "built-in"
            if built_in != ("dark" not in e and "light" not in e) or (not built_in and not ("dark" in e and "light" in e)):
                fail(f"{where}: the built-in theme takes themeInputs; every other theme gives dark and light")
            halves = []
            for mode in MODES:
                if built_in:
                    halves.append(f"ThemeHalf {{ inputs: {mode.upper()}_INPUTS, colours: &[], series: &[] }}")
                    continue
                h, at = e[mode], f"{where}.{mode}"
                channels = {}
                for k in INPUTS:
                    channels[k], alpha = rgb(h[k], f"{at}.{k}")
                    if alpha != 1.0:
                        fail(f"{at}.{k}: a theme input is opaque")
                inputs = f"ThemeInputs {{ mode: Mode::{pascal(mode)}, canvas: {srgb8(channels['canvas'])}, accent: {srgb8(channels['accent'])}, glow: {srgb8(channels['glow'])}, contrast: {real(h['contrast'], f'{at}.contrast')} }}"
                colours = []
                for role, value in h["colours"].items():
                    c, alpha = rgb(value, f"{at}.colours.{role}")
                    colours.append(f"({self.role('ColourRole', role, f'{at}.colours')}, Colour::new({srgb8(c)}, {real(alpha, f'{at}.colours.{role}')}))")
                if len(h["series"]) > slots:
                    fail(f"{at}.series: {len(h['series'])} colours; the palette has {slots} slots")
                series = []
                for i, value in enumerate(h["series"]):
                    c, alpha = rgb(value, f"{at}.series[{i}]")
                    if alpha != 1.0:
                        fail(f"{at}.series[{i}]: data colours are opaque")
                    series.append(srgb8(c))
                halves.append(f"ThemeHalf {{ inputs: {inputs}, colours: &[{', '.join(colours)}], series: &[{', '.join(series)}] }}")
            st, at = e["style"], f"{where}.style"
            for key, allowed in (("backdrop", backdrops), ("pattern", patterns), ("panels", panels)):
                if st[key] not in allowed:
                    fail(f"{at}.{key}: one of {', '.join(allowed)}")
            if not decimal(glass["min"], "appearance.glass.min") <= decimal(st["glass"], f"{at}.glass") <= decimal(glass["max"], "appearance.glass.max"):
                fail(f"{at}.glass: inside appearance.glass")
            if built_in != ("corners" not in st):
                fail(f"{at}.corners: the built-in theme's corners are the radius roles' values; every other theme gives its own")
            corners = st.get("corners") or {r["role"][len("radius-"):]: ("round" if decimal(r["value"], f"radius.{r['role']}") > role_max else r["value"]) for r in t["radius"]}
            if set(corners) != set(corner_keys):
                fail(f"{at}.corners: give {', '.join(corner_keys)}")
            radii = []
            for key in corner_keys:
                value = corners[key]
                if value == "round":
                    radii.append(f"{key}: ROUND")
                    continue
                if not is_number(value) or not 0 <= decimal(value, f"{at}.corners.{key}") <= role_max:
                    fail(f"{at}.corners.{key}: a number from 0 to appearance.corners.roleMax, or round")
                radii.append(f"{key}: {size(value, f'{at}.corners.{key}', zero=True)}")
            fonts = ", ".join(f"{k}: {json.dumps(st['fonts'][k])}" for k in ("titles", "text", "figures"))
            style = (f"ThemeStyle {{ backdrop: BackdropStyle::{pascal(st['backdrop'])}, pattern: Pattern::{pascal(st['pattern'])}, panels: PanelStyle::{pascal(st['panels'])}, "
                     f"glass: {real(st['glass'], f'{at}.glass')}, corners: Corners {{ scale: {real(t['appearance']['corners']['reference'], 'appearance.corners.reference')}, radii: Radii {{ {', '.join(radii)} }} }} }}")
            self.w(f"    BuiltInTheme {{ id: {json.dumps(e['id'])}, name: {json.dumps(e['name'])}, mood: {json.dumps(e['mood'])}, kind: ThemeKind::{kinds[e['kind']]},")
            self.w(f"        halves: [{halves[0]},")
            self.w(f"            {halves[1]}],")
            self.w(f"        style: {style},")
            self.w(f"        fonts: ThemeFonts {{ {fonts} }} }},")
        self.w("];")
        self.w()

    def fields(self, owner, table, declared, type_prefix, scaled=True):
        unknown = [k for k in table if k not in declared]
        if unknown:
            fail(f"{owner}.{unknown[0]}: not a key of {owner}")
        derived = [k for k in declared if self.kind_of(owner, k) == "panel-tint"]
        if authored := [k for k in derived if k in table]:
            fail(f"{owner}.{authored[0]}: the panel's tint comes from glass.surfaces.panel.tint; it is not authored here")
        missing = [k for k in declared if k not in table and k not in derived]
        if missing:
            fail(f"{owner}.{missing[0]}: missing")
        out, names = [], set()
        for key in declared:
            name = snake(key)
            if name in names:
                fail(f"{owner}.{key}: makes the field {name}, which another key makes too")
            names.add(name)
            if key in derived:
                tint = self.t["glass"]["surfaces"]["panel"]["tint"]
                out.append((name, "ColourRole", self.role("ColourRole", tint, "glass.surfaces.panel.tint"), None))
                continue
            ty, expr, variants = self.field(owner, key, table[key], type_prefix, scaled)
            out.append((name, ty, expr, variants))
        for key in declared:
            words = key_words(key)
            if "Min" in words and is_number(table[key]):
                partner = "".join(words[:words.index("Min")] + ["Max"] + words[words.index("Min") + 1:])
                partner = partner[:1].lower() + partner[1:]
                if partner in table and is_number(table[partner]) and decimal(table[key], owner) > decimal(table[partner], owner):
                    fail(f"{owner}.{key}: {table[key]} is above {owner}.{partner} ({table[partner]})")
        return out

    def field(self, owner, key, value, type_prefix, scaled):
        where = f"{owner}.{key}"
        kind = self.kind_of(owner, key)
        if isinstance(kind, dict) and "list" in kind:
            if not isinstance(value, list):
                fail(f"{where}: {value!r} is not a list")
            if len(value) != kind["length"]:
                fail(f"{where}: holds {len(value)} values; the schema gives {kind['length']}")
            items = [self.scalar(kind["list"], v, where, False)[1] for v in value]
            return f"[f32; {kind['length']}]", "[" + ", ".join(items) + "]", None
        if isinstance(kind, dict) and "keyword" in kind:
            ty = pascal(type_prefix + "-" + snake(key))
            if not isinstance(value, str) or value not in kind["keyword"]:
                fail(f"{where}: {value!r} is not one of {', '.join(kind['keyword'])}")
            return ty, f"{ty}::{pascal(value)}", kind["keyword"]
        ty, expr = self.scalar(kind, value, where, scaled)
        return ty, expr, None

    def scalar(self, kind, value, where, scaled):
        base, _, sub = kind.partition(":")
        if base == "colour":
            value = self.binding(where, value)[0]
        if base in ROLE_KINDS or base == "ramp":
            enum = ROLE_KINDS.get(base, "RampKind")
            names = ("sequential", "diverging") if base == "ramp" else self.enums[enum]
            if not isinstance(value, str) or value not in names:
                fail(f"{where}: {shown(value)} is not a {enum}")
            return enum, f"RampKind::{pascal(value)}" if base == "ramp" else self.role(enum, value, where)
        if base == "density":
            if not isinstance(value, dict) or set(value) != set(DENSITIES):
                fail(f"{where}: {value!r} is not a per-density size with keys {', '.join(DENSITIES)}")
            body = "ByDensity { " + ", ".join(f"{d}: {size(value[d], f'{where}.{d}')}" for d in DENSITIES) + " }"
            return "ByDensity", f"{body}.at(scale)" if scaled else body
        if base == "bool":
            if not isinstance(value, bool):
                fail(f"{where}: {shown(value)} is not true or false")
            return "bool", "true" if value else "false"
        if not is_number(value):
            fail(f"{where}: {shown(value)} is not a number")
        if base in ("ms", "count"):
            return "u32", whole(value, where)
        if base == "step":
            return "f32", real(whole(value, where, low=1), where)
        if base == "opacity":
            return "f32", bounded(value, where, 0, 1)
        if base == "ratio":
            return "f32", bounded(value, where, 0)
        if base in ("size", "size0"):
            text = size(value, where, zero=base == "size0")
            if sub == "control":
                return "f32", f"scale.px({text} * CONTROL_DENSITY_SCALE)" if scaled else text
            return "f32", f"scale.px({text})" if scaled else text
        fail(f"{where}: the schema kind {kind!r} is unknown")

    def applied(self, owner, key):
        kind = self.kind_of(owner, key)
        base, _, sub = kind.partition(":") if isinstance(kind, str) else ("", "", "")
        if base in ("size", "size0"):
            return "scale.px({} * control_density())" if sub == "control" else "scale.px({})"
        return "{}.at(scale)" if base == "density" else "{}"

    def reading(self, owner, key, ty, variants):
        kind = self.kind_of(owner, key)
        k = json.dumps(key)
        if kind == "panel-tint":
            return "r.panel_tint()?"
        if isinstance(kind, dict):
            if "list" in kind:
                return f"t.list({k})?"
            pairs = ", ".join(f"({json.dumps(v)}, {ty}::{pascal(v)})" for v in variants)
            return f"t.keyword({k}, &[{pairs}])?"
        base = kind.partition(":")[0]
        if base == "colour":
            return f"t.colour({k})?"
        if base == "ramp":
            return f"t.keyword({k}, &[(\"sequential\", RampKind::Sequential), (\"diverging\", RampKind::Diverging)])?"
        if base in ROLE_KINDS:
            enum = ROLE_KINDS[base]
            return f"t.role({k}, &{enum}::ALL, {enum}::name)?"
        if base == "density":
            return f"t.density({k})?"
        if base == "bool":
            return f"t.flag({k})?"
        if base in ("ms", "count"):
            return f"t.whole({k})?"
        return f"t.real({k})?"

    def keyword_enums(self, fields):
        for _, ty, _, variants in fields:
            if variants:
                self.typename(ty)
                self.w("#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]")
                self.w(f"pub enum {ty} {{")
                for v in variants:
                    self.w(f"    {pascal(v)},")
                self.w("}")
                self.w()

    def families(self):
        declared = self.schema["families"]
        if list(self.s) != list(declared):
            unknown = [f for f in self.s if f not in declared] or [f for f in declared if f not in self.s]
            fail(f"family-styles.{unknown[0] if unknown else ''}: the families are {', '.join(declared)}, in that order")
        structs = []
        for family, table in self.s.items():
            struct = self.typename(pascal(family) + "Style")
            structs.append((family, struct))
            fields = self.fields(family, table, declared[family], family)
            self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
            self.w(f"pub struct {struct} {{")
            for name, ty, _, _ in fields:
                self.w(f"    pub {name}: {ty},")
            self.w("}")
            self.w()
            self.keyword_enums(fields)
            raw = self.fields(family, table, declared[family], family, scaled=False)
            keys = list(declared[family])
            self.w(f"impl {struct} {{")
            self.w(f"    pub(crate) const DESIGN: Self = Self {{")
            for name, _, expr, _ in raw:
                self.w(f"        {name}: {expr},")
            self.w("    };")
            self.w()
            scaled = [(name, self.applied(family, key)) for key, (name, _, _, _) in zip(keys, fields) if self.applied(family, key) != "{}"]
            self.w("    fn at(d: &Self, scale: Scale) -> Self {")
            self.w("        Self {")
            for name, applied in scaled:
                self.w(f"            {name}: {applied.format('d.' + name)},")
            if len(scaled) < len(fields):
                self.w("            ..*d")
            self.w("        }")
            self.w("    }")
            self.w()
            authored = [k for k in keys if self.kind_of(family, k) != "panel-tint"]
            self.w("    pub(crate) fn read(r: &crate::live::Reader) -> Result<Self, String> {")
            self.w(f"        let t = r.family({json.dumps(family)}, &[{', '.join(json.dumps(k) for k in authored)}])?;")
            self.w("        Ok(Self {")
            for key, (name, ty, _, variants) in zip(keys, fields):
                self.w(f"            {name}: {self.reading(family, key, ty, variants)},")
            self.w("        })")
            self.w("    }")
            self.w("}")
            self.w()
        self.w("#[derive(Clone, Copy, Debug, PartialEq)]")
        self.w("pub struct FamilyStyles {")
        for family, struct in structs:
            self.w(f"    pub {snake(family)}: {struct},")
        self.w("}")
        self.w()
        cornered = []
        for at, role in self.schema["cornered"]["fields"].items():
            family, _, key = at.partition(".")
            if family not in self.s or key not in self.s[family]:
                fail(f"cornered.{at}: not a family style key")
            if self.kind_of(family, key) != "size0" or not is_number(self.s[family][key]):
                fail(f"cornered.{at}: only a radius written as a size follows a role")
            cornered.append((snake(family), snake(key), self.role("RadiusRole", role, f"cornered.{at}")))
        for family, table in self.s.items():
            for key, value in table.items():
                if key.endswith("Radius") and is_number(value) and f"{family}.{key}" not in self.schema["cornered"]["fields"] and f"{family}.{key}" not in self.schema["cornered"]["shapes"]:
                    fail(f"{family}.{key}: a radius written as a size names the radius role it follows in schema cornered")
        self.w("impl FamilyStyles {")
        self.w("    pub(crate) const DESIGN: Self = Self {")
        for family, struct in structs:
            self.w(f"        {snake(family)}: {struct}::DESIGN,")
        self.w("    };")
        self.w()
        self.w("    pub fn at(scale: Scale) -> Self {")
        self.w("        let d = crate::live::get().map_or(&Self::DESIGN, |live| &live.families);")
        self.w("        Self {")
        for family, struct in structs:
            self.w(f"            {snake(family)}: {struct}::at(&d.{snake(family)}, scale),")
        self.w("        }")
        self.w("    }")
        self.w()
        self.w("    pub(crate) fn read(r: &crate::live::Reader) -> Result<Self, String> {")
        self.w(f"        r.families(&[{', '.join(json.dumps(f) for f, _ in structs)}])?;")
        self.w("        Ok(Self {")
        for family, struct in structs:
            self.w(f"            {snake(family)}: {struct}::read(r)?,")
        self.w("        })")
        self.w("    }")
        self.w()
        self.w("    pub fn cornered(self, by: impl Fn(RadiusRole) -> f32) -> Self {")
        self.w("        let mut out = self;")
        for family, key, role in cornered:
            self.w(f"        out.{family}.{key} *= by({role});")
        self.w("        out")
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


def compact(value):
    """JSON text of a source as read, its numbers written as they were."""
    if isinstance(value, dict):
        return "{" + ",".join(f"{json.dumps(k, ensure_ascii=False)}:{compact(v)}" for k, v in value.items()) + "}"
    if isinstance(value, list):
        return "[" + ",".join(compact(v) for v in value) + "]"
    if isinstance(value, Decimal):
        return str(value)
    return json.dumps(value, ensure_ascii=False)


def generator(root):
    tokens = json.loads((root / TOKENS).read_text(encoding="utf-8"), parse_float=Decimal)
    styles = json.loads((root / STYLES).read_text(encoding="utf-8"), parse_float=Decimal)
    schema = json.loads((root / SCHEMA).read_text(encoding="utf-8"))
    check_shape(tokens, schema["tokens"], "tokens")
    return Gen(tokens, styles, schema)


def render(root=ROOT):
    return generator(root).generate()


def outputs(root=ROOT):
    """The text of each generated file by its path below the root."""
    gen = generator(root)
    out = {OUTPUT: gen.generate()}
    if (root / design_blood.FOLDER).is_dir():
        for name, text in design_blood.Blood(gen, SimpleNamespace(**globals())).files().items():
            out[design_blood.FOLDER / name] = text
    return out


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=("generate", "check"))
    parser.add_argument("--root", type=Path, default=ROOT)
    args = parser.parse_args(argv)
    try:
        texts = outputs(args.root)
    except (DesignError, KeyError, ValueError) as error:
        print(f"FAIL design source: {error}")
        return 1
    tokens = json.loads((args.root / TOKENS).read_text(encoding="utf-8"), parse_float=Decimal)
    for entry in tokens["gate"]["pending"]:
        print(f"warning: {entry['pairing']} is pending at {entry['at']}, refused below that and reported up to its floor: {entry['reason']}")
    differs = False
    for output, text in texts.items():
        path = args.root / output
        if args.command == "generate":
            generated = text.encode("utf-8")
            if not path.is_file() or path.read_bytes() != generated:
                path.write_bytes(generated)
                print(f"wrote {output.as_posix()}")
            else:
                print(f"{output.as_posix()} is up to date")
            continue
        current = path.read_text(encoding="utf-8") if path.is_file() else ""
        if current.replace("\r\n", "\n") != text:
            print(f"FAIL {output.as_posix()} does not match design/*.json; run python tools/design.py generate")
            differs = True
        else:
            print(f"{output.as_posix()} matches design/*.json")
    if differs:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
