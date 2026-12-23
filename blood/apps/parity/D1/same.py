"""Compares two folders of cases line by line; prints how many of each kind differ and the first difference of each."""
import sys, collections
from pathlib import Path
a, b = Path(sys.argv[1]), Path(sys.argv[2])
total = differ = 0
for f in sorted(p.name for p in a.glob('*.txt')):
    if not (b / f).is_file(): print("missing", f); differ += 1; continue
    x, y = (a / f).read_text("utf-8").split("\n"), (b / f).read_text("utf-8").split("\n")
    kinds, bad, shown = collections.Counter(), collections.Counter(), {}
    if len(x) != len(y): print(f, "lines", len(x), len(y)); differ += 1
    for i, (p, q) in enumerate(zip(x, y)):
        k = p.split("\t", 1)[0]; kinds[k] += 1; total += 1
        if p != q:
            bad[k] += 1; differ += 1
            if k not in shown:
                at = next((n for n, (c, d) in enumerate(zip(p, q)) if c != d), min(len(p), len(q)))
                shown[k] = f"  line {i+1} {p[:90]!r}\n    rust  ...{p[max(0,at-90):at+70]!r}\n    blood ...{q[max(0,at-90):at+70]!r}"
    print(f, f"{sum(bad.values())} differ of {sum(kinds.values())};", ", ".join(f"{k} {bad[k]}/{kinds[k]}" for k in bad))
    for k in shown: print(k); print(shown[k])
    print("bytes", (a / f).stat().st_size, "equal" if (a/f).read_bytes() == (b/f).read_bytes() else "not equal")
print(f"{differ} differ of {total}")
