"""Compares what pkg/wgpu/bgpu and pkg/wgpu/native offer to everybody else (standard library only): python faces.py blood/pkg/wgpu

The two are one package on two libraries, and blood/workspace.blood names the one that is built. Whoever changes one of them
changes the other, until wgpu-native goes. Every public function has to have the same signature, every public type the same
fields and cases, and every constant the same value. Files that hold no library's words are the same bytes."""
from pathlib import Path
import re
import sys

SAME_FILES = ("numbers.blood", "record_layout.blood", "refused.txt")
OWN = {"Calls", "Memory", "Cards", "Said", "Said.Log", "Said.Kept", "Cards.Known", "Gpu", "device_ready"}
ITEM = re.compile(r"^(?:@[^\n]*?\s)?pub (linear struct|shareable extern service|shareable service|struct|enum|fn|const|trait|layer|bundle) ([\w.]+)", re.MULTILINE)


def body(text, at):
    """The text between the bracket at `at` and the one that closes it."""
    depth = 0
    for end in range(at, len(text)):
        depth += {"{": 1, "}": -1}.get(text[end], 0)
        if depth == 0:
            return text[at + 1:end]
    raise SystemExit("a bracket is never closed")


def face(folder):
    """Every public name and what others see of it."""
    found = {}
    for path in sorted(folder.glob("*.blood")):
        text = re.sub(r"^\s*//.*\n", "", path.read_text(encoding="utf-8"), flags=re.MULTILINE)
        for item in ITEM.finditer(text):
            kind, name = item[1], item[2]
            if path.name == "package.blood" or name in OWN:
                continue
            line = text[item.start(1):text.index("\n", item.start(1))]
            if kind == "fn":
                shown = re.split(r" \{(?= |$)", line)[0]
            elif kind in ("struct", "linear struct"):
                inside = body(text, text.index("{", item.end()))
                shown = kind + " " + "; ".join(sorted(part.strip() for part in re.split(r"[\n,]", inside) if part.strip().startswith("pub ")))
            elif kind == "enum":
                shown = kind + " " + " ".join(body(text, text.index("{", item.end())).split())
            else:
                shown = line
            found[name] = " ".join(shown.split())
    return found


def main(package):
    ours, theirs = face(package / "bgpu"), face(package / "native")
    bad = [f"{name}: {ours.get(name, 'only native has it')} | {theirs.get(name, 'only bgpu has it')}" for name in sorted(ours.keys() | theirs.keys()) if ours.get(name) != theirs.get(name)]
    bad += [f"{name} is not the same in both" for name in SAME_FILES if (package / "bgpu" / name).read_bytes() != (package / "native" / name).read_bytes()]
    print("\n".join(f"FAIL {line}" for line in bad))
    print(f"{'FAIL' if bad or len(ours) < 100 else 'PASS'} faces: {len(bad)} of {len(ours)} public names differ between the two libraries")
    return bool(bad) or len(ours) < 100


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1])))
