"""compare.py DIR [PART ..]: says for each part how many lines both sides wrote and where they first differ."""
from collections import Counter
from pathlib import Path
import sys

folder, parts = Path(sys.argv[1]), sys.argv[2:]
bad = 0
for rust in sorted(folder.glob("*.rust")):
    if parts and rust.stem not in parts:
        continue
    want = rust.read_bytes().split(b"\n")
    other = rust.with_suffix(".blood")
    got = other.read_bytes().split(b"\n") if other.exists() else []
    wrong = [at for at in range(max(len(want), len(got))) if want[at:at + 1] != got[at:at + 1]]
    print(f"{rust.stem}: {len(want) - 1} lines, {len(wrong)} differ")
    bad += len(wrong)
    if wrong:
        print("   by kind:", dict(Counter(" ".join(want[at].decode("utf-8", "replace").split(" ")[:1]) if at < len(want) else "too many" for at in wrong).most_common(12)))
        for at in wrong[:int(6)]:
            print(f"   line {at + 1}\n     rust  {want[at][:1500].decode('utf-8', 'replace') if at < len(want) else ''}\n     blood {got[at][:1500].decode('utf-8', 'replace') if at < len(got) else ''}")
print(f"{bad} lines differ")
sys.exit(bad != 0)
