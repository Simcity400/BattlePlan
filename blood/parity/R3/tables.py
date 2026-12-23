"""Writes the generated tables of blood/pkg/record/file, or with --check compares them.

    python blood/parity/R3/tables.py [--check]

table_names.blood: the recorded tables by number, from the recording format's schema.
early_rules.blood: how each structured column of format 1 is written today. The shapes in shapes-old.txt and
shapes-new.txt were printed by the two versions of the app themselves: the last nightly of format 1, and 19f46a0997.
Only the codecs that both versions write by hand are described here, in a little language:

  b h H u i U I   a byte, and numbers of 16, 32 and 64 bits; H is i16 and U is u64
  v  rN;  *       a varint, N bytes, or all that is left, as they are
  ?X  [X]  [X;N]  an option, a list, an array
  {XY}            a structure: a mask of the fields that are not empty, then those
  (XY)  z(XY)     fields without a mask; only the second kind counts as empty when all of them are
  <X|Y>           one of several, told by the byte in front
  %b(..)  %v(..)  a byte or a varint of flags, then the parts that are not empty; =X is always there, ~X only sets its
                  flag, #b takes two flags, +?[X] two for an option of a list; @N; names a part's first flag
  & m ^ d D       lists of ids, of ids with a marked count, of mostly zeros, of rising numbers, of pairs with rising keys
  WX  !c ..       nothing at all or X, and values with a layout of their own
"""
import json
from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parent
SCHEMA = HERE.parents[2] / "crates" / "recording-format" / "schema-v1.json"
TARGET = HERE.parents[1] / "pkg" / "record" / "file"

PLAIN = {"u8": "b", "i8": "b", "bool": "b", "u16": "h", "i16": "H", "u32": "u", "i32": "i", "u64": "U", "i64": "I"}
AIR = "%v(~b@0;u@2;u@3;u@4;b@5;i@6;i@7;U@8;~b@1;i@9;I@10;i@11;i@12;I@13;!m@14;U@15;b@16;U@17;?i@18;I@19;I@20;!m@21;!m@22;I@23;I@24;b@25;?u@26;%v(" + "i" * 24 + ")@27;%v(" + "I" * 24 + ")@28;)"
UNIT = "%v(=UUu?[u;3]?I[b]?[b][b]?U[b])"
GROUP = "%b(=U=uU@2;#b@0;?[b]@3;[b]@4;&@5;&@6;)"
FLEET = "%b(=U?[b]@0;[b]@1;)"
WING = f"%v(=U?u?i[b]uu?[b][b]?{AIR}?u[b])"
SITE = f"%b(#b@0;=u=U?u@2;?I@3;?b@4;[{WING}]@5;[b]@6;)"
CONTEXT = "(u%v(" + "I" * 24 + "))"
TRAIT = "%b(=i=iu@2;#b@0;[b]@3;)"
PRESENTATION = f"%v(UbuuUUb[b][b][b][!p][{TRAIT}])"
HIT = "%b(u@4;[b]@5;#b@0;I@6;I@7;#b@2;)"
AIR_HIT = "(Uiu)"
SOURCE = "%v(buuUIIIuu[%b(=uIuu)])"
SHIP = f"%v(UuiiIIbb[b][b][b][b]UUi[{HIT}][{AIR_HIT}][{AIR_HIT}])"
PLANE = f"%v(UIIiiiu[b][{HIT}][{AIR_HIT}][{AIR_HIT}])"
EVENT = "(?iuuuubb?bu?[b]?[b]?[b]??[b]?[(?u?[b])])"
INTEL = "{uuub[{ub}]}"
BY_HAND = {
    "AirCombatRecord": "%b(=u=i=iu@0;z(bb)@1;b@2;u@3;[(uI)]@4;[(uI)]@5;+?[(UI)]@6;)",
    "FuelDemandUnit": UNIT, "FuelDemandGroup": GROUP, "FuelDemandFleet": FLEET, "FuelDemandSite": SITE, "FuelDemandContext": CONTEXT,
    "FuelDemandPart": f"<{UNIT}|{GROUP}|{FLEET}|{UNIT}|{SITE}|{CONTEXT}>", "FuelDemandHour": "<()|r4;>", "FuelAwardDayHour": "<()|r4;>",
    "DivisionAttackStats": "%b(^IIIIII)", "DivisionMovementStats": "%b(^?[I;3]II)", "CommanderAttackStats": "%b(U^IIII)", "CommanderMovementStats": "(^)",
    "NameOperands": "%b(i@4;i@5;#b@0;#b@2;[b]@6;[b]@7;)", "LandEquipmentLoss": "(UI)", "Node": "(uI[b])", "SourceNode": "(u[b]D)",
    "LandCombatCommanderTrait": TRAIT, "LandCombatCommanderLearningTrait": "(iiiI[b])", "LandCombatCommanderTimedTrait": "(iii)",
    "CharacterPortrait": "!p", "CombatCommanderPresentation": PRESENTATION,
    "LandCombatSideDetails": f"%v(m&ibu[b][i]uIIIuUiiu[b]U{PRESENTATION}[{TRAIT}])",
    "NavalCombatAirHit": AIR_HIT, "NavalCombatHit": HIT, "NavalShipModifierSource": SOURCE,
    "DivisionAcclimatization": "(uI)", "DivisionCamouflage": "(?u)", "ProvinceWeatherModifiers": "(D)", "TemperaturePass": "!t",
    "DivisionSupplyFooter": "!s", "CombatModifierValue": "!c", "EventFeedScope": "!e", "EventFeedCountry": "(vvv)", "EventFeedCoverage": "(b)",
    "MapEventFamilyHealth": "(bbbhU)", "MapEventPayload": f"<{INTEL}|{INTEL}|{{u}}|{{uuu}}|{{uubb}}|{{uuu[b]}}|{{uuu(b)}}|u>", "NuclearStrikePart": "(b)",
    "EventPresentation": EVENT, "EventWindows": f"(<[b]|[(Ub)]>[{EVENT}]?[b])", "StrategicAction": "<()|{I?I?I}|b>",
    "TemplateNameValue": "<()|([b]?[b])>", "LaunchNavalBases": "<()|[{uu}]|()>", "ReservedCountryIntelSample": "(iu)",
    "VariantBonusSource": "(?{uu[b][b]}?[b]?u[{uI}][I])", "SharedMarketPool": "({b[{UI}]})", "SharedMarketPriceLevels": "([{Ui}])",
    "SharedMarketSubsidies": "([{Iub[u][b]}])", "SharedMarketVariables": "([{[b]I}])", "UnitCombatReference": "(Ub)", "ManpowerReferences": "[U]",
    "SpottingLanes": "<[I]|()>", "PacketHour": "()", "Retired": "()", "PowerAction": "(b)", "PowerObjectKind": "(b)", "PowerOriginKind": "(b)",
    "SparseBytes": "*", "events": "*",
    "TemperatureFacts": "([%b(~b@0;d@1;?u@2;?i@3;[b]@4;)][%b(=u[!d]@0;[b]@1;)](IIIIi[(iI)]))",
}
# Values of these are left out of a structure when they are empty, though they are written by hand.
MAY_BE_EMPTY = {"ManpowerReferences"}
OPS = {
    "b": "Byte", "h": "U16", "H": "I16", "u": "U32", "i": "I32", "U": "U64", "I": "I64", "v": "Varint", "*": "Rest", "&": "Ids", "m": "MarkedIds",
    "^": "MostlyZeros", "d": "Rising", "D": "RisingPairs", "!c": "CombatModifier", "!m": "FuelModifier", "!p": "Portrait", "!t": "TemperaturePass",
    "!s": "SupplyFooter", "!e": "EventScope", "!d": "TemperaturePeriod",
}


def shape_at(text, at=0):
    """The shape that starts at `at`, as nested tuples, and where it ends."""
    if text[at] in "~?":
        inner, end = shape_at(text, at + 1)
        return (text[at], inner), end
    if text[at] == "[":
        inner, at = shape_at(text, at + 1)
        length = None
        if text[at] == ";":
            found = re.compile(r"\d+").match(text, at + 1)
            length, at = int(found[0]), found.end()
        assert text[at] == "]", text[at:at + 40]
        return ("[", inner, length), at + 1
    if text[at] == "{":
        fields, at = [], at + 1
        while text[at] != "}":
            name = re.compile(r"\+?[\w.]+(@Step \{[^}]*\})?:").match(text, at)
            inner, at = shape_at(text, name.end())
            fields.append((name[0].split(":")[0].split("@")[0].strip("+"), inner))
            at += text[at] == ","
        return ("{", fields), at + 1
    if text[at] == "!":
        found = re.compile(r"!((?:\w+::)*(\w+))").match(text, at)
        name, at = found[2], found.end()
        if at == len(text) or text[at] != "<":
            return ("!", name, None), at
        depth = 0
        for end in range(at, len(text)):
            depth += (text[end] == "<") - (text[end] == ">")
            if depth == 0:
                return ("!", name, text[at + 1:end]), end + 1
    found = re.compile(r"\w+").match(text, at)
    return ("plain", found[0]), found.end()


def shapes(path):
    """The shape of each structured column, by table and column, and the lines about steps."""
    held, steps = {}, []
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("step"):
            steps.append(line)
            continue
        table, column, _, rest = line.split(" ", 3)
        assert rest.startswith("step None "), line
        shape, end = shape_at(rest, len("step None "))
        assert end == len(rest), line
        held[int(table), int(column)] = shape
    return held, sorted(steps)


class Rules:
    """The rule of each column, as text in the little language."""

    def __init__(self):
        (self.old, old_steps), (self.new, new_steps) = shapes(HERE / "shapes-old.txt"), shapes(HERE / "shapes-new.txt")
        assert old_steps == new_steps, "a column is stored in other units now"
        inputs = [dict(shape[1][1])["commander_inputs"][1] for shape in (self.old[164, 4], self.new[164, 4])]
        self.context = self.rule(*inputs)
        self.by_column = {key: self.rule(shape, self.new[key]) for key, shape in sorted(self.old.items())}

    def by_hand(self, name, argument):
        if name == "Witnessed":
            return "W" + ("U" if argument == "u64" else "()")
        if name == "NavalResultSideDetails":
            return f"%b(UU&[{SHIP}][{PLANE}][{SOURCE}]?{self.context}?{self.context})"
        return BY_HAND[name]

    def rule(self, old, new, in_structure=False):
        if old[0] == "~":
            old = old[1]
        if new[0] == "~":
            return f"({self.rule(old, new[1])})"
        if new[0] == "!":
            text = self.by_hand(new[1], new[2])
            return f"({text})" if in_structure and new[1] not in MAY_BE_EMPTY else text
        assert old[0] == new[0], (old, new)
        if old[0] == "plain":
            assert old == new
            return PLAIN[old[1]]
        if old[0] == "?":
            return "?" + self.rule(old[1], new[1])
        if old[0] == "[":
            assert old[2] == new[2]
            length = "" if old[2] is None else f";{old[2]}"
            return f"[{self.rule(old[1], new[1], old[2] is not None and in_structure)}{length}]"
        assert [name for name, _ in old[1]] == [name for name, _ in new[1]] and len(old[1]) <= 64, (old, new)
        return "{" + "".join(self.rule(a, b, True) for (_, a), (_, b) in zip(old[1], new[1])) + "}"


class Compiled:
    """Rules as rows of numbers. Equal rules share one row."""

    def __init__(self):
        self.held, self.parts = {}, []

    def add(self, op, own=(), count=None):
        key = (op, tuple(own), count)
        if key not in self.held:
            self.held[key] = (len(self.held), op, len(self.parts), len(own) if count is None else count)
            self.parts.extend(own)
        return self.held[key][0]

    @staticmethod
    def number(text, at):
        found = re.compile(r"\d+").match(text, at)
        return int(found[0]), found.end()

    def compile(self, text, at=0):
        """The number of the rule that starts at `at`, and where its text ends."""
        first = text[at]
        if first == "r":
            count, at = self.number(text, at + 1)
            return self.add("Raw", (), count), at + 1
        if first in "?W":
            inner, at = self.compile(text, at + 1)
            return self.add("Maybe" if first == "?" else "Witness", [(inner, "Always", 0)]), at
        if first == "[":
            inner, at = self.compile(text, at + 1)
            if text[at] == ";":
                count, at = self.number(text, at + 1)
                return self.add("Array", [(inner, "Always", 0)], count), at + 1
            return self.add("List", [(inner, "Always", 0)]), at + 1
        if first in "{(<z":
            end, op = {"{": ("}", "Masked"), "(": (")", "Plain"), "z": (")", "PlainOrEmpty"), "<": (">", "Union")}[first]
            own, at = [], at + (2 if first == "z" else 1)
            while text[at] != end:
                inner, at = self.compile(text, at)
                own.append((inner, "Always", 0))
                at += text[at] == "|"
            return self.add(op, own), at + 1
        if first == "%":
            op, at, own, following = "FlagByte" if text[at + 1] == "b" else "FlagVarint", at + 3, [], 0
            while text[at] != ")":
                presence = {"=": "Always", "~": "FlagOnly", "#": "TwoFlags", "+": "OptionOfList"}.get(text[at], "Flagged")
                inner, at = self.compile(text, at + (presence != "Flagged"))
                flag = following if presence != "Always" else 0
                if text[at] == "@":
                    flag, at = self.number(text, at + 1)
                    at += 1
                elif presence != "Always":
                    following += 1
                own.append((inner, presence, flag))
            return self.add(op, own), at + 1
        name = text[at:at + 2] if first == "!" else first
        return self.add(OPS[name]), at + len(name)


def constant(name, kind, rows, about=""):
    return f"{about}const {name}: [{kind}; {len(rows)}] = [\n" + "".join(f"    {row}\n" for row in rows) + "]\n"


def table_names(schema):
    tables = sorted(schema["tables"], key=lambda table: table["id"])
    assert [table["id"] for table in tables] == list(range(len(tables)))
    return ("/// The recorded tables by number. Generated by blood/parity/R3/tables.py from the format's schema.\nnamespace record.file\n\n"
            + constant("TABLE_NAMES", "str", [f'"{table["name"]}"' for table in tables]))


def early_rules(schema):
    rules = Rules().by_column
    kinds = {(table["id"], at): column["kind"] for table in schema["tables"] for at, column in enumerate(table["columns"])}
    assert not (missing := [key for key, kind in kinds.items() if kind == "Opaque" and key not in rules]), missing
    compiled, roots = Compiled(), {}
    for text in sorted(set(rules.values())):
        roots[text], end = compiled.compile(text)
        assert end == len(text), text
    plain = sorted(key for key, kind in kinds.items() if kind in ("OptionalI32", "OptionalU32"))
    return "\n".join([
        "/// How each structured column of format 1 is written today. Generated by blood/parity/R3/tables.py from the shapes\n"
        "/// that the old and the pinned version of the app print themselves. early_values.blood follows the rules.\nnamespace record.file\n",
        constant("EARLY_RULES", "Rule", [f"Rule {{ op: .{op}, first: {first}, count: {count} }}" for _, op, first, count in compiled.held.values()]),
        constant("EARLY_PARTS", "RulePart", [f"RulePart {{ rule: {rule}, presence: .{presence}, flag: {flag} }}" for rule, presence, flag in compiled.parts]),
        constant("EARLY_STRUCTURED", "(u16, u16, u16)", [f"({table}, {column}, {roots[text]})," for (table, column), text in sorted(rules.items())],
                 "/// Table, column and rule of each structured column, in order.\n"),
        constant("EARLY_OPTIONAL", "(u16, u16)", [f"({table}, {column})," for table, column in plain],
                 "/// Table and column of each optional 32-bit number, in order. Format 1 writes the least 64-bit number for none.\n"),
    ])


def main():
    check = sys.argv[1:] == ["--check"]
    if sys.argv[1:] and not check:
        sys.exit(__doc__)
    schema, wrong = json.loads(SCHEMA.read_text(encoding="utf-8")), []
    for name, make in (("table_names", table_names), ("early_rules", early_rules)):
        path, text = TARGET / f"{name}.blood", make(schema).encode()
        if check:
            wrong += [path.name] if path.read_bytes() != text else []
        else:
            path.write_bytes(text)
    if wrong:
        sys.exit(f"{', '.join(wrong)} differ from what tables.py writes")


if __name__ == "__main__":
    main()
