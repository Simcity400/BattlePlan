"""Refuse a family style no code reads (Python 3.11+).

usage: python tools/check-design-tokens.py [--root DIR]

design/family-styles.json holds every size, font and binding a family draws with, and the
generator writes each as a field of that family's style in crates/scene-style/src/generated.rs.
A key whose field no Rust source outside generated.rs names is drawn by nothing: it is what a
removed control or a replaced layout leaves behind, and it reads as a live value to whoever
restyles next. Every such key fails by name; delete it from family-styles.json and
design/schema.json and run `python tools/design.py generate`.

A key another key's binding names (`"opacity": "heldOpacity"`, `"on": ["chrome+chipBand"]`) is
read through that binding and passes.
"""

import argparse
import json
import re
import sys
from pathlib import Path

GENERATED = Path("crates/scene-style/src/generated.rs")
WORD = re.compile(r"[A-Za-z][A-Za-z0-9_]*")


def field(key):
    return re.sub(r"(?<!^)(?=[A-Z])", "_", key).lower()


def named(value):
    if isinstance(value, str):
        return set(re.split(r"[+.]", value))
    if isinstance(value, list):
        return set().union(*(named(item) for item in value)) if value else set()
    if isinstance(value, dict):
        return set().union(*(named(item) for item in value.values())) if value else set()
    return set()


def unread(styles, sources):
    words = set()
    for text in sources:
        words.update(WORD.findall(text))
    bound = set()
    for family in styles.values():
        if isinstance(family, dict):
            bound.update(*(named(value) for value in family.values()))
    return sorted(f"{name}.{key}" for name, family in styles.items() if isinstance(family, dict) for key in family if field(key) not in words and key not in bound)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    root = parser.parse_args().root
    styles = json.loads((root / "design" / "family-styles.json").read_text(encoding="utf-8"))
    sources = (path.read_text(encoding="utf-8", errors="replace") for path in (root / "crates").rglob("*.rs") if path.relative_to(root) != GENERATED)
    left = unread(styles, sources)
    for key in left:
        print(f"design/family-styles.json: {key} is read by no code")
    if left:
        print(f"FAIL {len(left)} family style(s) nothing draws with; delete them from design/family-styles.json and design/schema.json")
        return 1
    print("ok family styles: every key is read")
    return 0


if __name__ == "__main__":
    sys.exit(main())
