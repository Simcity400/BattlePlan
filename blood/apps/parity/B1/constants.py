"""Every public constant of the unit's Rust crates, by the name it has in Blood (Python 3.11+).

usage: python blood/apps/parity/B1/constants.py

Writes constants.blood, which writes them all. reference.py takes `rust_lines` for the other side, so a constant that is new
in the Rust crates is a missing line until this is run again.
"""
from pathlib import Path
import re

here = Path(__file__).resolve().parent
root = here.parents[3]
CRATES = ["engine-reference-values", "game-base", "game-values", "game-model", "game-air", "map-keys", "weather-period"]
PLACES = {"engine_reference_values": "game.values", "game_base": "game.values", "game_values": "game.values", "game_model": "game.model",
          "game_air": "game.air", "map_keys": "game.values.keys", "weather_period": "game.time.weather_period",
          "game_values::calendar": "game.time", "game_base::raids::instance": "game.values.raids",
          "engine_reference_values::native_values": "game.values.native",
          "game_model::production_detail::modifier_keys": "game.values.modifier_keys"}
WRITTEN = re.compile(r"\[?\(?(?:&str|[iu]\d+|usize)\b")
GONE = {"weather_period::EPOCH": "is game.time.HOUR_EPOCH", "game_base::movement::army::MOVEMENT_ONE": "is game.values.movement.ONE",
        "game_model::land_battle::FIXED5_SCALE": "is game.number.SCALE"}


def rust():
    """The full Rust name of each public constant and its type."""
    for crate in CRATES:
        source = root / "crates" / crate / "src"
        for path in sorted(source.rglob("*.rs")):
            parts = [crate.replace("-", "_"), *(part for part in path.relative_to(source).with_suffix("").parts if part not in ("lib", "mod"))]
            depth, inside, hidden = 0, [], 0
            for line in path.read_text(encoding="utf-8").splitlines():
                text = line.strip()
                if opened := re.match(r"(pub )?mod (\w+) \{", text):
                    inside.append((depth, opened[2]))
                elif re.match(r"(impl|fn|pub fn|macro_rules!|const fn)\b", text) and text.endswith("{"):
                    inside.append((depth, None))
                names = [part for _, part in inside]
                if None not in names:
                    if found := re.match(r"pub const (\w+): ([^=]+?) =", text):
                        yield "::".join([*parts, *names, found[1]]), found[2]
                    elif parts[-1] == "modifier_keys" and (found := re.match(r"(\w+) = 0x", text)):
                        yield "::".join([*parts, found[1]]), "u32"
                depth += line.count("{") - line.count("}")
                while inside and depth <= inside[-1][0]:
                    inside.pop()


def blood(name):
    place, rest = name, []
    while place not in PLACES:
        place, _, last = place.rpartition("::")
        rest.insert(0, last)
    return ".".join([PLACES[place], *rest])


def compared():
    return [(name, blood(name), kind) for name, kind in rust() if WRITTEN.match(kind) and name not in GONE]


def rust_lines():
    return "".join(f'l!(o, "{theirs}", {ours});\n' for ours, theirs, _ in compared())


if __name__ == "__main__":
    lines = [f'    o.push("{theirs} ${{{"all" if kind.startswith("[") else "p"}({theirs})}}\\n")\n' for _, theirs, kind in compared()]
    text = "/// Written by constants.py.\nnamespace parity.b1\n\npub fn constants(mut o: str) {\n" + "".join(lines) + "}\n"
    (here / "constants.blood").write_text(text, encoding="utf-8", newline="\n")
    print(f"{len(lines)} constants; left out: " + ", ".join(name for name, kind in rust() if not WRITTEN.match(kind) or name in GONE))
