"""lines.py RUST BLOOD [INPUTS] [--list N]: says how many lines both sides wrote and where they first differ, by kind of case.

One difference is meant (parity/G2.toml): a package signed with the random number 0, which the Rust app trusts and Blood refuses.
It counts as such only for that very reason and with these two answers."""
import base64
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


def meant(at):
    """Whether one of the two signatures begins with the neutral point, and only Rust trusts it."""
    if not asked or at >= len(asked) or not asked[at] or want[at:at + 1] != [b'"trusted"'] or got[at:at + 1] != [b'{"refused":"it failed signature verification: The signature verification failed"}']:
        return False
    asks = json.loads(asked[at])
    if asks["do"] != "verify":
        return False
    lines = base64.b64decode(asks["release"]["signature"]).decode().split("\n")
    neutral = b"\x01" + bytes(31)
    return base64.b64decode(lines[1])[10:42] == neutral or base64.b64decode(lines[3])[:32] == neutral


differing = [at for at in range(max(len(want), len(got))) if want[at:at + 1] != got[at:at + 1]]
wrong = [at for at in differing if not meant(at)]
kind = lambda at: json.loads(asked[at])["do"] if asked and at < len(asked) and asked[at] else "line"
print(f"{Path(words[0]).name}: {len(want) - 1} lines, {len(wrong)} differ", dict(Counter(map(kind, wrong))) if wrong else "", f"({len(differing) - len(wrong)} besides as meant)" if len(differing) > len(wrong) else "")
for at in wrong[:shown]:
    print(f"   {at + 1}: {asked[at][:700] if asked and at < len(asked) else ''}\n     rust  {want[at][:900].decode('utf-8', 'replace') if at < len(want) else ''}\n     blood {got[at][:900].decode('utf-8', 'replace') if at < len(got) else ''}")
sys.exit(bool(wrong))
