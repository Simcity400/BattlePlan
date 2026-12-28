"""Generate and check the interface's values from its design source (Python 3.11+).

usage:
  python tools/design.py generate   write the generated files of pkg/draw/style from design/*.json
  python tools/design.py check      exit 1 when a committed file differs from design/*.json

design/tokens.json and design/family-styles.json are the one source of every colour, size,
radius, stroke, blur, opacity and duration the interface draws. A restyle edits them and runs
`generate`; CI runs `check`, and the tests of draw.style run the contrast and palette gate on the
generated values. Nothing here does colour arithmetic: this file parses and checks the shape and
names, design_blood.py writes data; the derivation and the gate are in pkg/draw/style.

Colour values are `#rrggbb`, `rgba(r,g,b,a)`, or a reference: `=canvas`, `=accent`, `=glow`
(theme inputs), `=<role>` (another colour role), `=sequential.<step>` (a ramp step, from 1), each
optionally followed by `/<alpha>`. A literal role carries a `derive` rule, or one per mode, and may
carry `contrast` ends per mode: its colour at the lowest and at the highest contrast. A shadow's
colour may name a colour role, `=<role>`, optionally followed by `/<alpha>`.
Numbers are read as written, as decimals, and are written into Blood as authored; each must fit
the type it becomes, and a size must stay above 0 as that type holds it.

design/schema.json declares both files: every key, its kind and its range, so a type is
never inferred from a value. A family-style key takes the kind its last word's rule gives, or the
kind its explicit entry gives; families and followers list their keys, and a key not listed, a
listed key missing, or a value of the wrong shape is refused by name. A key holding Min may not
be above its partner holding Max. Emitted names may not be words that Blood keeps, or collide.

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
label ink a widget picks to be readable over a fill, is outside the gate.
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
        fail(f"{name!r} does not make a name")
    if out == "Self":
        fail(f"{name!r} makes 'Self', a word that Blood keeps")
    return out


def snake(name):
    if "-" not in name and re.search(r"[A-Z]", name):
        name = re.sub(r"(?<!^)([A-Z])", r"_\1", name)
    words = [{"2xl": "xxl", "3xl": "xxxl"}.get(w, w) for w in re.split(r"[-_ ]+", name)]
    out = "_".join(w.lower() for w in words if w)
    if not re.fullmatch(r"[a-z][a-z0-9_]*", out):
        fail(f"{name!r} does not make a name")
    if out in design_blood.KEPT_WORDS:
        fail(f"{name!r} makes {out!r}, a word that Blood keeps")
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


def number(text, where):
    try:
        return Decimal(text)
    except InvalidOperation:
        fail(f"{where}: alpha {text} is not a number")


def alpha_given(text, where):
    """The alpha behind a reference, 0 to 1. None where none is written."""
    if text is None:
        return None
    alpha = number(text, where)
    if not 0 <= alpha <= 1:
        fail(f"{where}: alpha {text} is outside 0 to 1")
    return alpha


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


class Design:
    """The design source, checked: `Design(tokens, styles, schema).check()` refuses by name whatever the interface could not
    draw. `enums` then holds the name in Blood of every role, by the enum and the role as authored, and `pending` the pairings
    that are still below their floor."""

    def __init__(self, tokens, styles, schema):
        self.t = tokens
        self.s = styles
        self.schema = schema
        self.types = set()
        self.enums = {}
        self.pending = []
        self.sources = {mode: {} for mode in MODES}

    def check(self):
        self.colours()
        self.palettes()
        self.gate()
        self.type_scale()
        self.sizes("SpaceRole", "Space", "space", "space-", False)
        self.grid()
        self.control_density()
        self.sizes("RadiusRole", "Radii", "radius", "radius-", True)
        self.sizes("StrokeRole", "Strokes", "stroke", "stroke-", True)
        self.sizes("BlurRole", "Blurs", "blur", "blur-", True)
        self.focus_ring()
        self.elevation()
        self.glass()
        self.lens()
        self.motion()
        self.followers()
        self.appearance()
        self.themes()
        self.families()
        return self

    def typename(self, name):
        if name in self.types:
            fail(f"two declarations make the type {name}")
        self.types.add(name)
        return name

    def role_enum(self, name, roles, names=None):
        variants = [pascal(role) for role in names or roles]
        if len(set(variants)) != len(variants):
            fail(f"{name}: two roles make the same name")
        self.enums[self.typename(name)] = dict(zip(roles, variants))

    def role_table(self, enum, struct, key, prefix):
        """The roles of a list of the source, as an enum and a struct with a field for each. Answers its entries."""
        entries = self.t[key]
        names = [strip_prefix(entry["role"], prefix, key) for entry in entries]
        self.role_enum(enum, [entry["role"] for entry in entries], names)
        for name in names:
            snake(name)
        self.typename(struct)
        return entries

    def role(self, enum, name, where):
        if name not in self.enums[enum]:
            fail(f"{where}: {name!r} is not a {enum}")

    def alpha_of(self, role, mode, seen=()):
        if role in seen:
            fail(f"colour.{role}: roles refer to each other in a cycle")
        named, alpha = self.sources[mode][role]
        return alpha if alpha is not None else self.alpha_of(named, mode, (*seen, role))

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

    def theme_inputs(self, given, where):
        for key in INPUTS:
            if rgb(given[key], f"{where}.{key}")[1] != 1:
                fail(f"{where}.{key}: a theme input is opaque")
        real(given["contrast"], f"{where}.contrast")

    def colours(self):
        t, entries = self.t, self.t["colour"]
        roles = [entry["role"] for entry in entries]
        if len(set(roles)) != len(roles):
            fail("colour: a role is listed twice")
        self.role_enum("ColourRole", roles)
        inputs = t["themeInputs"]
        if set(inputs) != set(MODES):
            fail("themeInputs: give dark and light")
        for mode in MODES:
            if inputs[mode].get("mode") != mode:
                fail(f"themeInputs.{mode}: mode should be {mode}")
            self.theme_inputs(inputs[mode], f"themeInputs.{mode}")
        low, high = t["derivation"]["contrastRange"]
        if not decimal(low, "derivation.contrastRange") <= decimal(high, "derivation.contrastRange"):
            fail("derivation.contrastRange: give the lowest contrast first")
        for value, where in ((t["derivation"]["neutralChromaMin"], "neutralChromaMin"), (low, "contrastRange"), (high, "contrastRange")):
            real(value, f"derivation.{where}", "f64")
        glass = t["glass"]
        panel = glass["surfaces"].get("panel") or fail("glass.surfaces.panel: missing; the gate measures text and marks on the panel surface")
        backdrop = glass["backdrop"]
        measured = {"calm": {panel["tint"], backdrop["canvas"]}, "panels": {panel["tint"], panel["flatTint"], backdrop["canvas"], *backdrop["lights"]}}
        needs = {mode: {role: set() for role in roles} for mode in MODES}
        floors = []
        for mode in MODES:
            for entry in entries:
                self.sources[mode][entry["role"]] = self.source(entry, mode, needs[mode], measured, floors)
        for role, mode, on in floors:
            if on not in measured and (alpha := self.alpha_of(on, mode)) != 1:
                fail(f"colour.{role}.{mode}: its floor is measured on {on}, which is translucent in {mode} (alpha {alpha}); a floor is measured on an opaque colour")
        for mode in MODES:
            refuse_cycles(roles, needs[mode], mode)

    def source(self, entry, mode, needs, measured, floors):
        """Checks a colour role of one mode. Answers the role it refers to and its own alpha, None for that role's; notes in
        `needs` the roles it is worked out of and in `floors` what it is measured on."""
        role, value, where = entry["role"], entry[mode], f"colour.{entry['role']}.{mode}"
        spec = entry.get("derive")
        if isinstance(spec, dict) and set(spec) <= set(MODES):
            spec = spec.get(mode)
        ends = entry.get("contrast", {}).get(mode)

        def floor(given):
            on = given["on"]
            floors.append((role, mode, on))
            needs[role] |= measured.get(on, {on})
            if on not in measured:
                self.role("ColourRole", on, where)
            real(given["ratio"], where, "f64")

        if value.startswith("="):
            found = REF.fullmatch(value) or fail(f"{where}: {value!r} is not a reference")
            name, step, written = found[1], found[2], found[3]
            if ends is not None:
                fail(f"{where}: a reference follows its referent and takes no contrast ends")
            if spec is not None and not (isinstance(spec, dict) and set(spec) == {"floor"} and name in needs and step is None):
                fail(f"{where}: a reference follows its referent and takes no derive rule")
            if name in INPUTS and step is None:
                alpha = alpha_given(written, where)
                return None, 1 if alpha is None else alpha
            if name in ("sequential", "diverging") and step is not None:
                steps = len(self.t[name]["dark"])
                if not 1 <= int(step) <= steps:
                    fail(f"{where}: {name} has steps 1 to {steps}")
                if written is not None:
                    fail(f"{where}: a ramp step takes no alpha")
                return None, 1
            if name not in needs or step is not None:
                fail(f"{where}: {value!r} names nothing")
            if written is None and name in self.glass_tints():
                fail(f"{where}: {value!r}: a colour may not alias a glass tint: appearance settings rewrite the tint and would not follow")
            needs[role].add(name)
            alpha = alpha_given(written, where)
            if spec is not None:
                floor(spec["floor"])
            return name, alpha
        _, alpha = rgb(value, where)
        if spec is None:
            fail(f"{where}: a literal role needs a derive rule")
        for at, end in enumerate(ends or ()):
            rgb(end, f"{where}.contrast[{at}]")
        if unknown := set(spec) - {"from", "keep", "floor"}:
            fail(f"{where}: unknown keys {sorted(unknown)}")
        keep, anchor = spec.get("keep"), spec.get("from", "")
        if keep == "fixed":
            if "from" in spec:
                fail(f"{where}: a fixed role names no anchor")
        elif keep not in ("offset", "hue"):
            fail(f"{where}: keep is fixed, offset or hue")
        elif anchor in needs:
            needs[role].add(anchor)
        elif anchor not in (*INPUTS, "neutral"):
            fail(f"{where}: unknown anchor {anchor!r}")
        if spec.get("floor"):
            floor(spec["floor"])
        return None, alpha

    def palettes(self):
        for name in ("series", "sequential", "diverging"):
            block = self.t[name]
            counts = {len(block[mode]) for mode in MODES}
            if len(counts) != 1:
                fail(f"{name}: dark and light need the same number of colours")
            count = counts.pop()
            if name != "series" and count > RENDERER_RAMP_STOPS:
                fail(f"{name}: {count} steps; the renderer draws a ramp of at most {RENDERER_RAMP_STOPS}")
            if count < (1 if name == "series" else 2):
                fail(f"{name}: a ramp needs at least two steps" if name != "series" else "series: give at least one colour")
            for mode in MODES:
                self.data_colours(block[mode], f"{name}.{mode}")
        spec = self.t["sequential"].get("derive", {"keep": "fixed"})
        if spec.get("keep") != "fixed" and not (spec.get("keep") in ("offset", "hue") and spec.get("from") in INPUTS):
            fail("sequential.derive: keep fixed, or offset or hue from a theme input")

    def data_colours(self, values, where):
        for at, value in enumerate(values):
            if rgb(value, f"{where}[{at}]")[1] != 1:
                fail(f"{where}[{at}]: data colours are opaque")

    def gate(self):
        gate, glass = self.t["gate"], self.t["glass"]
        names = {name for name, *_ in self.pairings()}
        for at, entry in enumerate(gate["pending"]):
            name = entry["pairing"]
            if name not in names:
                fail(f"gate.pending[{at}]: {name!r} is not a pairing; a pairing is a binding whose kind is colour:text or colour:mark")
            if name in [known for known, *_ in self.pending]:
                fail(f"gate.pending[{at}]: {name!r} is listed twice")
            self.pending.append((name, entry["reason"], bounded(entry["at"], f"gate.pending[{at}].at", 0, None, "f64")))
        for mode in MODES:
            low, high = gate["lightnessBand"][mode]
            if not 0 <= decimal(low, "gate.lightnessBand") <= decimal(high, "gate.lightnessBand") <= 1:
                fail(f"gate.lightnessBand.{mode}: give a band from 0 to 1, lowest first")
        canvas, lights = glass["backdrop"]["canvas"], glass["backdrop"]["lights"]
        self.role("ColourRole", canvas, "glass.backdrop.canvas")
        for mode in MODES:
            if (alpha := self.alpha_of(canvas, mode)) != 1:
                fail(f"glass.backdrop.canvas: {canvas} is translucent in {mode} (alpha {alpha}); the backdrop canvas is opaque")
        if len(lights) != RENDERER_LIGHTS:
            fail(f"glass.backdrop.lights: {len(lights)} lights; the renderer draws exactly {RENDERER_LIGHTS}")
        for role in lights:
            self.role("ColourRole", role, "glass.backdrop.lights")
        for name, spec in glass["surfaces"].items():
            for key in ("tint", "flatTint"):
                self.role("ColourRole", spec[key], f"glass.surfaces.{name}.{key}")
        real(glass["saturation"], "glass.saturation")
        for key in ("text", "marks", "seriesApart"):
            positive(gate[key], f"gate.{key}", "f64")
        for key in ("cvdTarget", "normalFloor", "chromaFloor"):
            real(gate[key], f"gate.{key}", "f64")

    def type_scale(self):
        floor = self.t["typeMinSize"]
        size(floor, "typeMinSize")
        for entry in self.role_table("TypeRole", "TypeScale", "type", "type-"):
            where, tracking = f"type.{entry['role']}", entry["tracking"]
            if entry["size"] < floor:
                fail(f"{where}: {entry['size']} is below the {floor} px floor")
            real(0 if tracking == "0" else decimal(strip_suffix(tracking, "em", where), where), where)
            size(entry["size"], where)
            size(entry["line"], where)
            whole(entry["weight"], where, "u16")

    def sizes(self, enum, struct, key, prefix, zero):
        for entry in self.role_table(enum, struct, key, prefix):
            size(entry["value"], f"{key}.{entry['role']}", zero)

    def grid(self):
        for key in ("row", "gap", "least"):
            size(self.t["grid"][key], f"grid.{key}", zero=key == "gap")

    def control_density(self):
        density = self.t["controlDensity"]
        if density["choice"] not in DENSITIES:
            fail(f"controlDensity.choice: {density['choice']!r} is not one of {', '.join(DENSITIES)}")
        for name in DENSITIES:
            positive(density["scale"][name], f"controlDensity.scale.{name}")
        scales = [decimal(density["scale"][name], "controlDensity.scale") for name in DENSITIES]
        if scales != sorted(scales):
            fail("controlDensity.scale: give compact <= normal <= comfortable")

    def focus_ring(self):
        ring = self.t["focusRing"]
        for enum, key in (("StrokeRole", "width"), ("RadiusRole", "rowRadius"), ("ColourRole", "colour"), ("ColourRole", "gapColour")):
            self.role(enum, ring[key], f"focusRing.{key}")
        for key in ("offset", "gap"):
            real(ring[key], f"focusRing.{key}")

    def elevation(self):
        counts = set()
        for entry in self.t["elevation"]:
            for mode in MODES:
                where, parts = f"elevation.{entry['role']}.{mode}", split_top(entry[mode])
                counts.add(len(parts))
                for part in map(str.strip, parts):
                    found = SHADOW.fullmatch(part) or fail(f"{where}: {part!r} is not 'x y blur [spread] colour'")
                    if ref := REF.fullmatch(found[5]):
                        if ref[2] is not None:
                            fail(f"{where}: {found[5]!r}: a shadow names a colour role, not a ramp step")
                        self.role("ColourRole", ref[1], where)
                        alpha_given(ref[3], where)
                    else:
                        rgb(found[5], where)
                    for length in (found[1], found[2], found[4] or 0):
                        real(length, where)
                    size(found[3], where, zero=True)
        if len(counts) != 1:
            fail("elevation: every shadow needs the same number of layers")
        self.role_table("ElevationRole", "Elevations", "elevation", "elevation-")

    def glass(self):
        glass = self.t["glass"]
        if BACKDROP in glass["surfaces"]:
            fail(f"glass.surfaces.{BACKDROP}: {BACKDROP} names the bare backdrop a pairing may lie on; a glass surface takes another name")
        self.role_enum("GlassSurface", list(glass["surfaces"]))
        for name, spec in glass["surfaces"].items():
            where = f"glass.surfaces.{name}"
            for mode in MODES:
                bounded(spec["saturation"][mode], f"{where}.saturation.{mode}", 0, 4)
            self.role("BlurRole", spec["blur"], where)
            bounded(spec["rim"], f"{where}.rim", 0, 1)
            self.role("RadiusRole", spec["radius"], where)
            self.role("ElevationRole", spec["elevation"], where)
        for enum, key in (("ColourRole", "highlight"), ("ColourRole", "edge"), ("StrokeRole", "edgeWidth")):
            self.role(enum, glass[key], f"glass.{key}")
        bounded(glass["grain"], "glass.grain", 0, 3.9)
        if not glass["legible"]:
            fail("glass.legible: empty; the material keeps at least one text role legible")
        for role in glass["legible"]:
            self.role("ColourRole", role, "glass.legible")
        self.role("BlurRole", glass["backdrop"]["bakeBlur"], "glass.backdrop.bakeBlur")

    def lens(self):
        lens = self.t["lens"]
        self.role_enum("LensFaceRole", list(lens["faces"]))
        bend, hover, veil = lens["refraction"], lens["hover"], lens["veil"]

        def factors(part, *keys):
            for key in keys:
                for mode in MODES:
                    bounded(lens[part][key][mode], f"lens.{part}.{key}.{mode}", 0, 4)

        def sizes(part, *keys):
            for key in keys:
                size(lens[part][key], f"lens.{part}.{key}", zero=True)

        low, high = lens["fill"]["stops"]
        if not 0 <= decimal(low, "lens.fill.stops") < decimal(high, "lens.fill.stops"):
            fail("lens.fill.stops: give two stops from 0, lowest first")
        if decimal(bend["min"], "lens.refraction.min") > decimal(bend["max"], "lens.refraction.max"):
            fail(f"lens.refraction.min: {bend['min']} is above lens.refraction.max ({bend['max']})")
        for part in ("fill", "sheen"):
            for value in lens[part]["centre"]:
                real(value, f"lens.{part}.centre")
            for value in lens[part]["radii"]:
                positive(value, f"lens.{part}.radii")
        for stop in (low, high):
            real(stop, "lens.fill.stops")
        positive(lens["sheen"]["reach"], "lens.sheen.reach")
        for key in ("offset", "spread"):
            real(lens["specular"][key], f"lens.specular.{key}")
        sizes("specular", "blur", "ring", "glow")
        bounded(lens["bevel"]["fraction"], "lens.bevel.fraction", 0, 0.5)
        sizes("bevel", "min")
        bounded(bend["fraction"], "lens.refraction.fraction", 0)
        sizes("refraction", "min", "max")
        sizes("frost", "blur")
        factors("frost", "saturation", "brightness")
        for name, face in lens["faces"].items():
            where = f"lens.faces.{name}"
            for key in ("fill", "fillEdge", "lit", "shade", "ring", "glow", "sheen"):
                if key in face:
                    self.role("ColourRole", face[key], f"{where}.{key}")
            self.role("ElevationRole", face["shadow"], f"{where}.shadow")
        self.role("ColourRole", hover["glow"], "lens.hover.glow")
        factors("hover", "lift")
        self.role("ElevationRole", hover["shadow"], "lens.hover.shadow")
        positive(hover["pressScale"], "lens.hover.pressScale")
        bounded(hover["pressLift"], "lens.hover.pressLift", 0, 4)
        sizes("veil", "blur", "reach")
        for key, most in (("saturation", 4), ("brightness", 4), ("fade", 1)):
            bounded(veil[key], f"lens.veil.{key}", 0, most)
        self.role("ColourRole", lens["flat"], "lens.flat")

    def motion(self):
        for entry in self.role_table("MotionRole", "Motions", "motion", "motion-"):
            where, easing = f"motion.{entry['role']}", entry["easing"]
            if curve := BEZIER.fullmatch(easing):
                if not all(0 <= decimal(curve[at], where) <= 1 for at in (1, 3)):
                    fail(f"{where}: a cubic-bezier's x controls are from 0 to 1")
                for at in range(1, 5):
                    real(curve[at], where)
            elif easing not in ("none", "spring(critical)"):
                fail(f"{where}: easing is none, spring(critical) or cubic-bezier(x1, y1, x2, y2)")
            whole(entry["ms"], where)
        positive(self.t["spring"]["omegaSettle"], "spring.omegaSettle")

    def followers(self):
        entries, declared = self.t["followers"], self.schema["followers"]
        roles = [entry["role"] for entry in entries]
        if set(roles) != set(declared):
            fail(f"followers: give exactly {', '.join(declared)}")
        self.role_enum("FollowerRole", roles)
        for entry in entries:
            role = entry["role"]
            snake(role)
            self.typename(pascal(role))
            self.fields(f"followers.{role}", {key: value for key, value in entry.items() if key not in ("role", "use")}, declared[role], pascal(role))

    def setting_range(self, entry, where):
        for key in ("reference", "min", "max"):
            real(entry[key], where)
        low, reference, high = (as_f32(decimal(entry[key], f"{where}.{key}")) for key in ("min", "reference", "max"))
        if not 0 <= low <= reference < high or reference <= 0:
            fail(f"{where}: give 0 <= min <= reference < max with reference above 0, as each is held in an f32")

    def appearance(self):
        looks = self.t["appearance"]
        for surface in ("menus", "hovers", "popups", "dialogs"):
            where = f"appearance.floatingOpacity.{surface}"
            if int(whole(looks["floatingOpacity"][surface], where, low=50)) > 100:
                fail(f"{where}: opacity cannot exceed 100 percent")
        claimed = {}
        for key in ("glass", "chromeGlass"):
            entry, where = looks[key], f"appearance.{key}"
            for surface in entry["surfaces"]:
                if surface in claimed:
                    fail(f"{where}.surfaces: {surface!r} follows one setting only")
                claimed[surface] = where
                self.role("GlassSurface", surface, f"{where}.surfaces")
            size(entry["blurOffset"], f"{where}.blurOffset", zero=True)
            self.setting_range(entry, where)
        glass = self.t["glass"]
        users = [(f"glass.surfaces.{name}.{key}", spec[key], claimed.get(name, "no setting")) for name, spec in glass["surfaces"].items() for key in ("blur", "tint", "flatTint")]
        users.append(("glass.backdrop.bakeBlur", glass["backdrop"]["bakeBlur"], "no setting"))
        for at, (where, role, owner) in enumerate(users):
            for other, other_role, other_owner in users[:at]:
                if role == other_role and owner != other_owner:
                    fail(f"{where}: {role} is also {other}, which follows {other_owner} while this follows {owner}; a role a setting writes has that one owner")
        corners = looks["corners"]
        self.setting_range(corners, "appearance.corners")
        positive(corners["roleMax"], "appearance.corners.roleMax")
        round_role = next((entry for entry in self.t["radius"] if entry["role"] == "radius-round"), None)
        if round_role is None or decimal(round_role["value"], "radius.radius-round") <= decimal(corners["roleMax"], "appearance.corners.roleMax"):
            fail("appearance.corners.roleMax: radius-round is the round corner and stays above roleMax")
        chart, where = looks["chartMotion"], "appearance.chartMotion"
        feel = {key: int(whole(chart[key], f"{where}.{key}", low=1)) for key in ("snappyMs", "smoothMs", "cinematicMs")}
        for role in chart["roles"]:
            self.role("MotionRole", role, f"{where}.roles")
        motions = {entry["role"]: entry["ms"] for entry in self.t["motion"]}
        scaled = [(f"motion.{role}", motions[role]) for role in chart["roles"]]
        scaled += [(f"followers.{entry['role']}.{key}", value) for entry in self.t["followers"] for key, value in entry.items() if key not in ("role", "use") and self.kind_of(f"followers.{entry['role']}", key) == "ms"]
        smooth = feel["smoothMs"]
        for key in ("snappyMs", "cinematicMs"):
            for name, value in scaled:
                ms = int(whole(value, name))
                if ms > 0 and (ms * feel[key] + smooth // 2) // smooth == 0:
                    fail(f"{where}.{key}: scales {name} from {ms} ms to 0 ms; a chart duration stays above 0 at every choice")

    def themes(self):
        t = self.t
        kinds = ("built-in", "palette", "signature")
        choices = (("backdrop", ("ambient", "solid", "image", "clear")), ("pattern", ("none", "grid", "grain", "contours", "scanlines")), ("panels", ("glass", "flat", "outlined")))
        corner_keys = [entry["role"][len("radius-"):] for entry in t["radius"]]
        role_max = decimal(t["appearance"]["corners"]["roleMax"], "appearance.corners.roleMax")
        glass, slots, entries = t["appearance"]["glass"], len(t["series"]["dark"]), t["themes"]
        ids = [entry["id"] for entry in entries]
        if len(set(ids)) != len(ids):
            fail("themes: an id is listed twice")
        if not entries or entries[0]["kind"] != "built-in" or any(entry["kind"] == "built-in" for entry in entries[1:]):
            fail("themes: the built-in theme comes first and only once")
        for entry in entries:
            where = f"themes.{entry['id']}"
            if not re.fullmatch(r"[a-z][a-z0-9-]*", entry["id"]):
                fail(f"{where}: an id is lowercase words joined by hyphens")
            if entry["kind"] not in kinds:
                fail(f"{where}.kind: one of {', '.join(kinds)}")
            built_in = entry["kind"] == "built-in"
            if [mode in entry for mode in MODES] != [not built_in] * 2:
                fail(f"{where}: the built-in theme takes themeInputs; every other theme gives dark and light")
            for mode in () if built_in else MODES:
                half, at = entry[mode], f"{where}.{mode}"
                self.theme_inputs(half, at)
                for role, value in half["colours"].items():
                    rgb(value, f"{at}.colours.{role}")
                    self.role("ColourRole", role, f"{at}.colours")
                if len(half["series"]) > slots:
                    fail(f"{at}.series: {len(half['series'])} colours; the palette has {slots} slots")
                self.data_colours(half["series"], f"{at}.series")
            style, at = entry["style"], f"{where}.style"
            for key, allowed in choices:
                if style[key] not in allowed:
                    fail(f"{at}.{key}: one of {', '.join(allowed)}")
            if not decimal(glass["min"], "appearance.glass.min") <= decimal(style["glass"], f"{at}.glass") <= decimal(glass["max"], "appearance.glass.max"):
                fail(f"{at}.glass: inside appearance.glass")
            if built_in == ("corners" in style):
                fail(f"{at}.corners: the built-in theme's corners are the radius roles' values; every other theme gives its own")
            if built_in:
                continue
            corners = style["corners"]
            if set(corners) != set(corner_keys):
                fail(f"{at}.corners: give {', '.join(corner_keys)}")
            for key, value in corners.items():
                if value != "round" and not (is_number(value) and 0 <= decimal(value, f"{at}.corners.{key}") <= role_max):
                    fail(f"{at}.corners.{key}: a number from 0 to appearance.corners.roleMax, or round")

    def fields(self, owner, table, declared, type_prefix):
        """Checks the values of a family or a follower, which become the fields of one struct."""
        if unknown := [key for key in table if key not in declared]:
            fail(f"{owner}.{unknown[0]}: not a key of {owner}")
        derived = [key for key in declared if self.kind_of(owner, key) == "panel-tint"]
        if authored := [key for key in derived if key in table]:
            fail(f"{owner}.{authored[0]}: the panel's tint comes from glass.surfaces.panel.tint; it is not authored here")
        if missing := [key for key in declared if key not in table and key not in derived]:
            fail(f"{owner}.{missing[0]}: missing")
        names = set()
        for key in declared:
            name = snake(key)
            if name in names:
                fail(f"{owner}.{key}: makes the field {name}, which another key makes too")
            names.add(name)
            if key not in derived:
                self.field(owner, key, table[key], type_prefix)
        for key in table:
            words = key_words(key)
            if "Min" in words and is_number(table[key]):
                partner = "".join("Max" if at == words.index("Min") else word for at, word in enumerate(words))
                partner = partner[:1].lower() + partner[1:]
                if is_number(table.get(partner)) and decimal(table[key], owner) > decimal(table[partner], owner):
                    fail(f"{owner}.{key}: {table[key]} is above {owner}.{partner} ({table[partner]})")

    def field(self, owner, key, value, type_prefix):
        where, kind = f"{owner}.{key}", self.kind_of(owner, key)
        if not isinstance(kind, dict):
            self.scalar(kind, value, where)
        elif "list" in kind:
            if not isinstance(value, list):
                fail(f"{where}: {value!r} is not a list")
            if len(value) != kind["length"]:
                fail(f"{where}: holds {len(value)} values; the schema gives {kind['length']}")
            for item in value:
                self.scalar(kind["list"], item, where)
        else:
            self.typename(pascal(type_prefix + "-" + snake(key)))
            if not isinstance(value, str) or value not in kind["keyword"]:
                fail(f"{where}: {value!r} is not one of {', '.join(kind['keyword'])}")
            for word in kind["keyword"]:
                pascal(word)

    def scalar(self, kind, value, where):
        base = kind.partition(":")[0]
        if base == "colour":
            value = self.binding(where, value)[0]
        if base in ROLE_KINDS or base == "ramp":
            enum = ROLE_KINDS.get(base, "RampKind")
            names = ("sequential", "diverging") if base == "ramp" else self.enums[enum]
            if not isinstance(value, str) or value not in names:
                fail(f"{where}: {shown(value)} is not a {enum}")
        elif base == "density":
            if not isinstance(value, dict) or set(value) != set(DENSITIES):
                fail(f"{where}: {value!r} is not a per-density size with keys {', '.join(DENSITIES)}")
            for name in DENSITIES:
                size(value[name], f"{where}.{name}")
        elif base == "bool":
            if not isinstance(value, bool):
                fail(f"{where}: {shown(value)} is not true or false")
        elif not is_number(value):
            fail(f"{where}: {shown(value)} is not a number")
        elif base in ("ms", "count"):
            whole(value, where)
        elif base == "step":
            whole(value, where, low=1)
        elif base == "opacity":
            bounded(value, where, 0, 1)
        elif base == "ratio":
            bounded(value, where, 0)
        elif base in ("size", "size0"):
            size(value, where, zero=base == "size0")
        else:
            fail(f"{where}: the schema kind {kind!r} is unknown")

    def families(self):
        declared, cornered = self.schema["families"], self.schema["cornered"]
        if list(self.s) != list(declared):
            unknown = [family for family in self.s if family not in declared] or [family for family in declared if family not in self.s]
            fail(f"family-styles.{unknown[0] if unknown else ''}: the families are {', '.join(declared)}, in that order")
        for family, table in self.s.items():
            self.typename(pascal(family) + "Style")
            snake(family)
            self.fields(family, table, declared[family], family)
        for at, role in cornered["fields"].items():
            family, _, key = at.partition(".")
            if family not in self.s or key not in self.s[family]:
                fail(f"cornered.{at}: not a family style key")
            if self.kind_of(family, key) != "size0" or not is_number(self.s[family][key]):
                fail(f"cornered.{at}: only a radius written as a size follows a role")
            self.role("RadiusRole", role, f"cornered.{at}")
        for family, table in self.s.items():
            for key, value in table.items():
                if key.endswith("Radius") and is_number(value) and f"{family}.{key}" not in cornered["fields"] and f"{family}.{key}" not in cornered["shapes"]:
                    fail(f"{family}.{key}: a radius written as a size names the radius role it follows in schema cornered")


def refuse_cycles(roles, needs, mode):
    """Refuses colour roles that are worked out of each other."""
    state = {}

    def visit(role, path):
        if state.get(role) == "done":
            return
        if state.get(role) == "open":
            fail(f"colour: roles depend on each other in a cycle in {mode}: " + " -> ".join(path[path.index(role):] + [role]))
        state[role] = "open"
        for other in sorted(needs[role]):
            if other == role:
                fail(f"colour.{role}: a role cannot derive from itself")
            visit(other, path + [role])
        state[role] = "done"

    for role in roles:
        visit(role, [])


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


def outputs(root=ROOT):
    """The text of each generated file by its path below the root. Refuses a source that is wrong."""
    tokens = json.loads((root / TOKENS).read_text(encoding="utf-8"), parse_float=Decimal)
    styles = json.loads((root / STYLES).read_text(encoding="utf-8"), parse_float=Decimal)
    schema = json.loads((root / SCHEMA).read_text(encoding="utf-8"))
    check_shape(tokens, schema["tokens"], "tokens")
    design = Design(tokens, styles, schema).check()
    return {design_blood.FOLDER / name: text for name, text in design_blood.Blood(design, SimpleNamespace(**globals())).files().items()}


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
