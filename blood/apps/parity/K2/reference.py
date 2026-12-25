"""Lays the Rust side of the comparison into a checkout of blood/Z6-recorder, as the example `workers` of trace-replay.

    python reference.py CHECKOUT

The doors (`*_door.rs`) are modules at the end of five files of the collector: they call its private functions and change none."""
from pathlib import Path
import shutil
import sys

here = Path(__file__).resolve().parent
crates = Path(sys.argv[1]).resolve() / "crates"
crate = crates / "trace-replay"
into = crate / "examples" / "workers"
into.mkdir(parents=True, exist_ok=True)
shutil.copyfile(here / "workers.rs", into / "main.rs")
for name in ("balance.rs", "commands.rs", "cost.rs", "facts.rs", "owners.rs", "roster.rs", "walk.rs"):
    shutil.copyfile(here / name, into / name)
for name in ("pages.rs", "trace.rs"):
    shutil.copyfile(crate / "src" / name, into / name)

DOORS = {"balance_door.rs": "collector-logistics/src/logistics_balance.rs", "combat_door.rs": "collector-combat/src/combat_details.rs", "family_door.rs": "collector-combat/src/combat_details/family.rs",
         "commands_door.rs": "collector-player-commands/src/player_commands.rs", "roster_door.rs": "collector-metadata/src/roster.rs"}
for door, file in DOORS.items():
    path = crates / file
    text = path.read_text(encoding="utf-8")
    text = text.split("\npub mod parity {")[0].rstrip("\n") + "\n" + (here / door).read_text(encoding="utf-8")
    path.write_text(text, encoding="utf-8", newline="\n")

manifest = crate / "Cargo.toml"
text = manifest.read_text(encoding="utf-8")
if "[dev-dependencies]" not in text:
    names = ("collector-certificates", "collector-hook-failures", "collector-hooks", "collector-logistics", "collector-metadata", "collector-new-divisions",
             "collector-player-commands", "collector-projection", "collector-unit-inputs", "engine-dlc", "engine-land-inputs", "engine-native-air", "engine-native-naval", "engine-native-parts",
             "replay-frame", "replay-identity", "serde_json")
    lines = "".join(f"{name}.workspace = true\n" for name in names)
    text = text.replace("engine-native.workspace = true\n", "engine-native = { workspace = true, features = [\"layout-fixtures\"] }\n")
    text = text.replace("[lints]", f"[dev-dependencies]\ncrc32fast = \"1\"\ncollector-combat = {{ workspace = true, features = [\"test-support\"] }}\ncollector-lexical = {{ workspace = true, features = [\"test-support\"] }}\n{lines}\n[lints]")
    manifest.write_text(text, encoding="utf-8", newline="\n")
