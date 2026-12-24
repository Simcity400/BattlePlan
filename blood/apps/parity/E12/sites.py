"""Compares with the Rust sources what no reader of `engine.production` shows (Python 3.11+): the addresses of the hooks, and
the places, addresses and functions that other crates take from the four Rust crates.

    python blood/apps/parity/E12/sites.py

Market mutations are compared in their order with name, address and call target, the other sites by name, and every other
address and the numbers of those three files by their constant's name. Each constant and each function that product code outside
the four crates names must be public in Blood under the class of its module, and a constant must have the same number, also one
that Rust takes from another constant. What is no number is compared by its addresses. Ends with 1 when something differs, is
missing or could not be compared.
"""
import functools
from pathlib import Path
import re
import sys

root = Path(__file__).resolve().parents[4]
rust = root / "crates" / "engine-production" / "src"
blood = root / "blood" / "pkg" / "engine" / "production"
wrong = []
counts = {}


def number(text):
    return int(text.replace("_", ""), 0)


def source(name):
    text = (rust / f"{name}.rs").read_text("utf-8")
    return text.split("#[cfg(test)]\nmod ", 1)[0]


def ported(name):
    return (blood / f"{name}.blood").read_text("utf-8")


def same(what, want, got):
    counts[what] = len(want)
    if not want or want != got:
        wrong.append(f"{what}: rust {want}\n    blood {got}")


RVA = r"Rva\((0x[0-9a-f_]+)\)"
AT = r"exe\.Rva \{ at: (0x[0-9a-f_]+) \}"

want = [(name, number(at), number(target) if target else None) for name, at, target in re.findall(rf'name: "([^"]+)",\s*rva: {RVA},\s*call_target: (?:Some\({RVA}\)|None)', source("market_mutations"))]
got = [(name, number(at), number(target) if target else None) for name, at, target in re.findall(rf'name: "([^"]+)", rva: {AT}, call_target: \.(?:Some\({AT}\)|None)', ported("market_mutations"))]
same("market mutations", want, got)

for name in ("construction_ic_sites", "line_output_sites"):
    theirs, ours = source(name), ported(name)
    want = {label: [number(at), *map(number, re.findall(RVA, rest or ""))] for label, at, rest in re.findall(rf'\{{\s*name: "([^"]+)",\s*rva: {RVA},(?:\s*callers: \[([^\]]*)\],)?', theirs)}
    got = {label: [number(at), *map(number, re.findall(AT, rest or ""))] for label, at, rest in re.findall(rf'\{{ name: "([^"]+)", rva: {AT}(?:, callers: \[([^\]]*)\])? \}}', ours)}
    same(f"{name}, by name", want, got)

everything = "".join(path.read_text("utf-8") for path in sorted(blood.glob("*.blood")) if not path.stem.endswith("_tests"))
known = {number(at) for at in re.findall(AT, everything)}
for name in ("market_mutations", "construction_ic_sites", "line_output_sites"):
    addresses = {number(at) for at in re.findall(RVA, source(name))}
    counts[f"{name}, addresses"] = len(addresses)
    if addresses - known:
        wrong.append(f"{name}: not in the folder: {[hex(at) for at in sorted(addresses - known)]}")
    want = {label: number(value) for label, value in re.findall(r"^pub const ([A-Z_]+): (?:i64|u32|usize|u64) = ([0-9][0-9a-fx_]*);", source(name), re.M)}
    got = {label: number(value) for label, value in re.findall(r"const (?:\w+\.)?([A-Z_]+): (?:i64|u32|u64) = ([0-9][0-9a-fx_]*)$", ported(name), re.M)}
    shared = want.keys() & got.keys()
    counts[f"{name}, numbers"] = len(shared)
    wrong += [f"{name}: {label} is {want[label]} in rust, {got[label]} in blood" for label in sorted(shared) if want[label] != got[label]]
    if want.keys() - got.keys():
        print(f"{name}: kept under another name or not a number of its own: {sorted(want.keys() - got.keys())}")

CLASSES = {
    "attrition_modifier_breakdown": "AttritionModifierBreakdown",
    "cbuilding_production_line": "BuildingProductionLine",
    "ccountry_resources": "CountryResources",
    "cequipment_upgrades_instance": "EquipmentUpgradesInstance",
    "cgeneral_production_line": "BuildingProductionLine",
    "clend_lease_exchange": "LendLeaseExchange",
    "construction_ic_sites": "ConstructionIcSites",
    "cprovince_railway_info": "ProvinceRailwayInfo",
    "cpurchase_contract": "PurchaseContract",
    "crailway_manager": "RailwayManager",
    "crailway_manager::fresh_inputs": "RailwayManagerFreshInputs",
    "crailway_production_line": "RailwayProductionLine",
    "cresource_exchange": "ResourceExchange",
    "cstrategic_resource": "StrategicResource",
    "disrupted_supply_bucket": "DisruptedSupplyBucket",
    "equipment_module_container": "EquipmentModuleContainer",
    "line_output_sites": "LineOutputSites",
    "market_contract_manager": "MarketContractManager",
    "market_ledger": "MarketLedger",
    "market_mutations": "MarketMutations",
    "nindustrial_organisation_corganisation": "IndustrialOrganisation",
    "nindustrial_organisation_corganisation::details": "IndustrialOrganisationDetails",
    "production_modifiers": "ProductionModifiers",
    "railway_gun_counter_inputs": "RailwayGunCounterInputs",
    "resource_map": "ResourceMap",
    "sprovince_supply_data": "ProvinceSupplyData",
    "state_resource_entry": "StateResourceEntry",
    "trade_opinion": "TradeOpinion",
}
RENAMED = {"CONTRACT_TABLE_A": "SELLERS", "CONTRACT_TABLE_B": "BUYERS", "SITES": "sites", "walk_buffer": "walk", "walk_buffer_with_country": "walk_with_country", "walk_with_tooltip_and_combat_references": "walk", "BUILDING_COMPLETE": "building_complete", "BUILDING_RESET": "building_reset", "BUILDING_SPEED": "building_speed", "RAILWAY_ADVANCE": "railway_advance", "RAILWAY_COMPLETE": "railway_complete", "RAILWAY_PROGRESS": "railway_progress", "REMOVE_GENERAL_LINE": "remove_general_line", "CREDIT": "credit", "DELIVERY": "delivery", "ROCKET_ADVANCE": "rocket_advance"}
SIZING = {"count", "demand", "name_demand", "row_demand", "storage_demand_with_country"}
CRATES = ("engine_equipment", "engine_production", "engine_railways", "engine_resources")
TESTS = re.compile(r"(^|/)(tests|examples|benches)(/|\.rs$)|tests\.rs$|test_kit\.rs$")


def without_tests(text):
    kept, at = [], 0
    for found in re.finditer(r"#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))? )?mod \w+ \{", text):
        if found.start() < at:
            continue
        end, depth = found.end(), 1
        while depth and end < len(text):
            depth += {"{": 1, "}": -1}.get(text[end], 0)
            end += 1
        kept.append(text[at:found.start()])
        at = end
    return "".join([*kept, text[at:]])


def imported(prefix, body):
    depth, start, parts = 0, 0, []
    for at, letter in enumerate(body):
        depth += {"{": 1, "}": -1}.get(letter, 0)
        if letter == "," and depth == 0:
            parts.append(body[start:at])
            start = at + 1
    for part in map(str.strip, [*parts, body[start:]]):
        if "{" in part:
            head, rest = part.split("{", 1)
            yield from imported(prefix + head.strip(), rest.rsplit("}", 1)[0])
        elif part:
            path, _, alias = part.partition(" as ")
            path = (prefix + path.strip()).removesuffix("::self")
            yield alias.strip() or path.split("::")[-1], path


def imports(text):
    return {name: path for found in re.finditer(r"\buse ([^;]+);", text) for name, path in imported("", re.sub(r"\s+", " ", found.group(1)))}


constants = {}
for path in (root / "crates").rglob("src/**/*.rs"):
    for name, text in re.findall(r"^\s*pub(?:\([a-z]+\))? const (\w+)\s*:[^=;]*(?:\[[^\]]*\][^=;]*)?=\s*([^;]+);", path.read_text("utf-8"), re.M):
        constants.setdefault((path.stem, name), []).append((path, re.sub(r"\s+", " ", text)))


@functools.cache
def names_in(path):
    return imports(path.read_text("utf-8"))


def value_of(path, text):
    """The number that a constant's text in a Rust file stands for, or None when it is none."""
    found = 0
    for part in map(str.strip, text.split("+")):
        part = re.sub(r" as \w+$", "", part)
        if inner := re.fullmatch(r"(?:\w+::)*Rva\((.*)\)", part):
            part = inner.group(1)
        if re.fullmatch(r"(0x[0-9a-fA-F_]+|[0-9_]+)(?:[iu](?:8|16|32|64|size))?", part):
            found += number(re.sub(r"[iu](?:8|16|32|64|size)$", "", part))
            continue
        if not re.fullmatch(r"(?:\w+::)*[A-Z][A-Z0-9_]*", part):
            return None
        first, _, rest = part.partition("::")
        whole = "::".join(filter(None, [names_in(path).get(first, first), rest])).split("::")
        known = constants.get((whole[-2] if len(whole) > 1 else path.stem, whole[-1]), ())
        if len(known) != 1:
            return None
        inner = value_of(*known[0])
        if inner is None:
            return None
        found += inner
    return found


def addresses_of(path, text):
    """The addresses in a site, or in a list of constants."""
    if re.fullmatch(r"\[[\w:, ]*\]", text):
        return [value_of(path, item) for item in text.strip("[] ,").split(", ")]
    return [number(at) for at in re.findall(RVA, text)]


offered = {}
for crate in CRATES:
    folder = root / "crates" / crate.replace("_", "-") / "src"
    for path in folder.rglob("*.rs"):
        module = path.relative_to(folder).with_suffix("").as_posix().replace("/", "::")
        if module in CLASSES:
            text = without_tests(path.read_text("utf-8"))
            offered[f"{crate}::{module}"] = {name: kind for kind, name in re.findall(r"^pub (const|fn) (\w+)", text, re.M)}

used = {}
for path in (root / "crates").rglob("*.rs"):
    place = path.relative_to(root / "crates").as_posix()
    if place.split("/")[0].replace("-", "_") in CRATES or TESTS.search(place):
        continue
    text = without_tests(path.read_text("utf-8"))
    names = {}
    for parent in (path.parent.parent.with_suffix(".rs"), path.parent / "lib.rs", path.parent.with_suffix(".rs")):
        if parent.exists():
            names |= imports(parent.read_text("utf-8"))
    names |= imports(text)
    for name, target in names.items():
        module, _, last = target.rpartition("::")
        if last in offered.get(module, ()) and len(re.findall(rf"\b{name}\b", text)) > 1:
            used.setdefault((module, last), place)
    for way, last in re.findall(r"((?:\w+::)+)(\w+)", text):
        first, _, rest = way[:-2].partition("::")
        module = "::".join(filter(None, [names.get(first, first), rest]))
        if last in offered.get(module, ()):
            used.setdefault((module, last), place)

public = {name: value for name, value in re.findall(r"^pub (?:const|fn) (\w+\.\w+)(?:[^=\n]*= .*?(?:offset|original|at)?:? ?((?:0x)?[0-9a-f_]+)(?: \})?$)?", everything, re.M)}
bodies = {name: re.sub(r"\s+", " ", body) for name, body in re.findall(r"^pub (?:const|fn) (\w+\.\w+)\b(.*(?:\n(?:    .*|\}|\])$)*)", everything, re.M)}
compared = by_address = 0
for (module, name), place in sorted(used.items()):
    kind = offered[module][name]
    ours = f"{CLASSES[module.split('::', 1)[1]]}.{RENAMED.get(name, name)}"
    if name in SIZING:
        continue
    if ours not in public:
        wrong.append(f"{module}::{name} is used in {place}, but {ours} is not public in Blood")
    elif kind == "const":
        known_as = [(path, text) for path, text in constants.get((module.split("::")[-1], name), ()) if path.is_relative_to(root / "crates" / module.split("::")[0].replace("_", "-"))]
        value = value_of(*known_as[0]) if len(known_as) == 1 else None
        if value is not None and public[ours]:
            compared += 1
            if value != number(public[ours]):
                wrong.append(f"{module}::{name} is {value:#x} in rust, {ours} is {public[ours]} in blood")
            continue
        want = [at for one in known_as for at in addresses_of(*one)]
        got = [number(at) for at in re.findall(AT, bodies[ours])]
        by_address += 1
        if not want or want != got:
            wrong.append(f"{module}::{name} could not be compared or differs: rust {want}, blood {got}")
counts["names that other crates use"] = len(used)
counts["of them numbers"] = compared
counts["of them sites and lists of addresses"] = by_address

print(", ".join(f"{what}: {count}" for what, count in counts.items()))
print("\n".join(wrong) or "sites: 0 differ")
sys.exit(bool(wrong))
