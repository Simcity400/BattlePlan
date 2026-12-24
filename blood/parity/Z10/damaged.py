"""Makes the damaged recordings of blood/parity/inputs.toml out of whole ones (Python 3.11+).

    python blood/parity/Z10/damaged.py NAME DIR      DIR/NAME.battleplan; then `python tools/blood.py reference add NAME FILE`

One bit is changed at each place, in the middle of a section, so its check no longer agrees. The places were looked up with
`parity_z10 sections RECORDING --only TABLE`; what the Rust app makes of the file says whether they are right.
"""
from pathlib import Path
import shutil
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

import blood
import reference

MADE = {
    "damaged-fixture8": ("fixture8", {
        4308528: "VariantDefinitions.equipment_token, what changed after a commit: only names and equipment types need it",
        4298710: "ProductionLines.active_factories, what changed after a commit",
        4952566: "the rows of CombatLogMonths, what changed after a commit",
        3237809: "the keys of ProductionLineOutput",
    }),
    "damaged-uk8": ("uk8", {
        282394094: "the rows of Campaign, for the whole run of 30,048 hours",
        282400328: "Campaign.id, for the whole run",
        282400387: "Campaign.start, for the whole run",
        128610724: "ProductionLines, hours 60804346 to 60808725",
        125925692: "CombatLogMonths.date, hours 60806322 to 60808481",
        230901240: "VariantDefinitions.equipment_token, hours 60813104 to 60817483",
        296376818: "LexicalTokens.literal, what changed after a commit",
        266317526: "ProductionLineOutput.units, hours 60819240 to 60819744",
    }),
    "damaged-long8": ("long8", {
        64154657: "ProductionLineOutput.units, the last hours of run 0, from which run 1 goes on",
        79945801: "ProductionLineOutput.units, all of run 2, from which run 3 goes on",
    }),
}


def make(name, folder):
    source, places = MADE[name]
    made = Path(folder) / f"{name}.battleplan"
    shutil.copyfile(reference.recording(source), made)
    made.chmod(0o644)
    with open(made, "r+b") as file:
        for place in places:
            file.seek(place)
            held = file.read(1)[0]
            file.seek(place)
            file.write(bytes([held ^ 1]))
    print(f"{made}: {made.stat().st_size} bytes, SHA-256 {blood.sha256(made)}")


if __name__ == "__main__":
    if len(sys.argv) != 3 or sys.argv[1] not in MADE:
        sys.exit(f"{__doc__}\nNAME is one of {', '.join(MADE)}")
    make(sys.argv[1], sys.argv[2])
