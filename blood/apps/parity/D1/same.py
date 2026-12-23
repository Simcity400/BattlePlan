"""Compares two folders of cases line by line; prints how many of each kind differ and the first difference of each.

    same.py RUST BLOOD       lines that blood/parity/D1.toml allows to differ are left out and counted
"""
import collections, re, sys, tomllib
from pathlib import Path
rust, blood = Path(sys.argv[1]), Path(sys.argv[2])
unit = tomllib.loads((Path(__file__).resolve().parents[3] / "parity" / "D1.toml").read_text("utf-8"))
allowed = [re.compile(entry["line"]) for entry in unit.get("allowed", [])]
total = differ = left_out = 0
for name in sorted(p.name for p in rust.glob("*.txt")):
    if not (blood / name).is_file():
        print("missing", name); differ += 1; continue
    x, y = ((side / name).read_text("utf-8").split("\n") for side in (rust, blood))
    kinds, bad, shown = collections.Counter(), collections.Counter(), {}
    if len(x) != len(y): print(name, "lines", len(x), len(y)); differ += 1
    for i, (p, q) in enumerate(zip(x, y)):
        kind = p.split("\t", 1)[0].split(" ", 2)[:2]
        kind = " ".join(kind) if p.startswith(" ") else kind[0]
        kinds[kind] += 1; total += 1
        if p == q: continue
        if any(line.fullmatch(p) and line.fullmatch(q) for line in allowed): left_out += 1; continue
        bad[kind] += 1; differ += 1
        if kind not in shown:
            at = next((n for n, (c, d) in enumerate(zip(p, q)) if c != d), min(len(p), len(q)))
            shown[kind] = f"  line {i+1} {p[:90]!r}\n    rust  ...{p[max(0,at-90):at+70]!r}\n    blood ...{q[max(0,at-90):at+70]!r}"
    print(name, f"{sum(bad.values())} differ of {sum(kinds.values())};", ", ".join(f"{k} {bad[k]}/{kinds[k]}" for k in bad))
    for k in shown: print(k); print(shown[k])
print(f"{differ} differ of {total}" + (f", {left_out} left out as allowed" if left_out else ""))
