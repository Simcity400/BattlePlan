"""Compares the addresses of the hooks of `engine.production` with the Rust sources (Python 3.11+): no reader calls the tables
that name them, so the comparison of the readers never sees them.

    python blood/apps/parity/E12/sites.py

Market mutations are compared in their order with name, address and call target, the other sites by name, and every other
address and the numbers of those three files by their constant's name. Ends with 1 when something differs or is missing.
"""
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

print(", ".join(f"{what}: {count}" for what, count in counts.items()))
print("\n".join(wrong) or "sites: 0 differ")
sys.exit(bool(wrong))
