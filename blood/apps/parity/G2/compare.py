"""compare.py RUST BLOOD [INPUTS] [--list N]: says how many lines both sides wrote and where they first differ, by kind of case."""
from collections import Counter
import json
from pathlib import Path
import sys

words = [word for word in sys.argv[1:] if not word.startswith("--")]
shown = int(sys.argv[sys.argv.index("--list") + 1]) if "--list" in sys.argv else 6
if "--list" in sys.argv:
    words.remove(str(shown))
want, got = (Path(word).read_bytes().split(b"\n") for word in words[:2])
asked = Path(words[2]).read_text(encoding="utf-8").split("\n") if len(words) > 2 else None
wrong = [at for at in range(max(len(want), len(got))) if want[at:at + 1] != got[at:at + 1]]
kind = lambda at: json.loads(asked[at])["do"] if asked and at < len(asked) and asked[at] else "line"
print(f"{Path(words[0]).name}: {len(want) - 1} lines, {len(wrong)} differ", dict(Counter(map(kind, wrong))) if wrong else "")
for at in wrong[:shown]:
    print(f"   {at + 1}: {asked[at][:700] if asked and at < len(asked) else ''}\n     rust  {want[at][:900].decode('utf-8', 'replace') if at < len(want) else ''}\n     blood {got[at][:900].decode('utf-8', 'replace') if at < len(got) else ''}")
sys.exit(bool(wrong))
