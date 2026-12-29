"""Check scale-one designer rows in a FULL designs dump against the game.

Run on explore cases with a tank, a ship, a plane and a division with recorded
figures, in English with the original interface and Man the Guns. The Rust comparison shares
the template and colour errors.
"""

from collections import Counter
from pathlib import Path
from urllib.parse import unquote
import struct
import sys


# 724a, 141e5a9d0 and the four append functions it calls use designer_stat_entry.
# divisiondesignerview.gui:2009 gives its extent and its two text boxes. All three
# designers' info grids have a single column of 155 x 20 slots.
ENTRY = "designer_stat_entry"
BOXES = {ENTRY: (0, 0, 155, 20), ENTRY + ".count": (78, 5, 86, 20), ENTRY + ".label": (0, 5, 130, 20)}
# Original info origin (536, 13), plus the columns and their clips in
# tank_designer_view.gui:330, equipmentdesignerview.gui:301 and plane_designer_view.gui:305.
COLUMNS = {"base_stats": (546, 171), "combat_stats": (719, 174), "misc_stats": (892, 172)}
SHIP = "countryequipmentdesignerview"
# 724a tables at 142a7adf8, 142a7aec8, 142a7afa8. The carrier deck is an extra row.
WINDOWS = {"tank_designer_view": (4, 8, 5), SHIP: (7, 8, 9), "plane_designer_view": (5, 8, 7)}


def rect(numbers):
    return tuple(struct.unpack(">f", bytes.fromhex(x))[0] for x in numbers)


def check(path):
    rows = {}
    counts_drawn = {}
    gaps = set()
    division_speed = {}
    divisions = {}
    carriers = {}
    deck_rows = {}
    unassigned = set()
    upgrades = {}
    rosters = {}
    cases = set()
    opened = {}
    opening = False
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        if line.startswith("case "):
            _, case, kind, _, _, scale, *_ = line.split()
            opening = kind in {"designer", "division"} and scale == "1"
            if opening:
                cases.add(case)
        elif opening and line.startswith("region ") and line.split()[1].endswith(
            (".design_team_button", ".open_roster", ".upgrade_assigned_industrial_org", ".save_button")
        ):
            fields = line.split()
            control = fields[1]
            # Region coordinates include either a clip rectangle or a single '~'.
            flags = 7 if fields[6] == "~" else 10
            if control.endswith((".design_team_button", ".open_roster")):
                # A filled slot has a manufacturer tooltip. An empty one opens the roster alone.
                unavailable = "to assign to this equipment type." in unquote(line)
                if ("Teams" in fields[flags + 4] and fields[-1] == "~") or unavailable:
                    unassigned.add((case, control.partition(".")[0]))
                rosters[case] = fields[flags], fields[flags + 4], unavailable
            elif control.endswith(".upgrade_assigned_industrial_org"):
                box = tuple(round(x, 1) for x in rect(fields[2:6]))
                upgrades[case] = (box, fields[flags], fields[flags + 4])
            else:
                # The caption baked into the button is separate from its screen-reader label.
                window = control.partition(".")[0]
                if window in WINDOWS:
                    opened[case] = window
                label = fields[flags + 3]
                if label == "~" or "%24" in label:
                    raise SystemExit(f"{case}: unfilled Save label {label}")
        elif opening and kind == "division" and line.startswith("text info/base_stats:0 Max%20Speed"):
            divisions[case] = line.split()[3] != "~"
        elif line.startswith("region stat:") and opening:
            _, name, *coords = line.split()
            row, child = name.split("/")
            _, grid, index = row.split(":")
            window = grid.partition(".")[0]
            if window in WINDOWS:
                _, _, column, _ = grid.split(".")
                box = rect(coords[:8])
                key = (case, window, column, int(index))
                rows.setdefault(key, {})[child] = box
                # A region ends in the number of missing inputs followed by their explanations.
                if child == ENTRY and int(coords[19]):
                    gaps.add(key)
                if window == "countryequipmentdesignerview" and column == "combat_stats" and index == "8" and child == ENTRY:
                    deck_rows[case] = line
        elif opening and line.startswith("quad ") and " equipment_designer_ship_hull_carrier." in line:
            carriers[case] = "Deck%20size"
        elif opening and line.startswith("quad ") and " equipment_designer_ship_hull_carrier_submarine." in line:
            carriers[case] = "Sub%20Deck%20Size"
        elif opening and line.startswith("quad ") and " gfx/FX/text.lua " in line:
            # Speed _VALUE texts use H in stats_l_english.yml. core.gfx:1311 gives
            # H = 238 201 35. The text vertex stores BGRA at +20.
            words = line.split()
            effect = words.index("gfx/FX/text.lua")
            if words[effect - 1] in {"stat_entry.value", ENTRY + ".count"}:
                colour = words[effect + 5][40:48]
                if kind == "division":
                    division_speed.setdefault(case, colour)
                else:
                    # A recording can lack speed but have a later value in the same column.
                    # Locate each rendered count by the centre of its text bounds.
                    start = words.index("e") + 1
                    left, top, right, _, _, bottom = [
                        struct.unpack(">f", bytes.fromhex(value))[0] for value in words[start:start + 6]
                    ]
                    counts_drawn.setdefault(case, []).append(((left + right) / 2, (top + bottom) / 2, colour))

    # Paused USA, 1936.2.1.2: M2A2, PBY, Convoy and M1 Garand all retain
    # the grey upgrade arrow beside the empty slot. It has no click action.
    for case, window in unassigned:
        box = (25, 365, 30, 30)
        if window in WINDOWS:
            # The tank and plane use a 27 x 24 frame at 1.4 scale, bottom aligned at 397 + 33.
            box = (410, 400, 30, 30) if window == SHIP else (425, 396.4, 37.8, 33.6)
        if upgrades.get(case) != (box, "1", "~"):
            raise SystemExit(f"{case}: expected a disabled upgrade at {box}, got {upgrades.get(case)}")

    # The 1942.6.15.1 USA cases are the F4, Improved Carrier A1 and M1 Armored Car.
    # F4 has new traits available. The carrier has its current traits. M1 has no candidate.
    if "42-plane" in cases:
        _, disabled, action = upgrades["42-plane"]
        if disabled != "0" or action == "~":
            raise SystemExit("42-plane: North American Aviation upgrade should be enabled")
    if "42-ship" in cases and upgrades["42-ship"][1:] != ("1", "~"):
        raise SystemExit("42-ship: Newport News Shipbuilding upgrade should be disabled")
    if "42-gun" in cases and rosters.get("42-gun") != ("1", "~", True):
        raise SystemExit("42-gun: expected a disabled roster and the no-eligible-organisation tooltip")
    if "36-gun" in cases and "Teams" not in rosters["36-gun"][1]:
        raise SystemExit("36-gun: Springfield Armory should be available")

    for case, title in carriers.items():
        if title not in deck_rows.get(case, ""):
            raise SystemExit(f"{case}: expected {title} in the ninth combat row")
    expected = set()
    for case, window in opened.items():
        for column, length in zip(COLUMNS, WINDOWS[window]):
            if column == "combat_stats" and case in carriers:
                length += 1
            expected.update((case, window, column, index) for index in range(length))
    if rows.keys() != expected:
        raise SystemExit(f"{path}: missing rows {sorted(expected - rows.keys())}, extra rows {sorted(rows.keys() - expected)}")
    if not divisions:
        raise SystemExit(f"Missing division with Max Speed in {path}")
    for case, recorded in divisions.items():
        if recorded and division_speed.get(case) != "23c9eeff":
            raise SystemExit(f"{case} division: expected speed in H, got {division_speed.get(case)} (use FULL)")

    counts = Counter()
    blank = 0
    for (case, window, column, index), boxes in rows.items():
        left, width = COLUMNS[column]
        clip = (left, 68, width, 224 if window == SHIP else 166)
        wanted = {key: (left + 5 + x, 68 + index * 20 + y, w, h, *clip) for key, (x, y, w, h) in BOXES.items()}
        if wanted != boxes:
            raise SystemExit(f"{case} {window} {column} {index}: expected {wanted}, got {boxes}")
        x, y, width, height = boxes[ENTRY + ".count"][:4]
        colours = [colour for cx, cy, colour in counts_drawn.get(case, [])
                   if x <= cx < x + width and y <= cy < y + height]
        if not colours:
            if (case, window, column, index) not in gaps:
                raise SystemExit(f"{case} {window} {column} {index}: blank value without an explanation (use FULL)")
            blank += 1
        elif column == "base_stats" and index == 0 and colours[0] != "23c9eeff":
            raise SystemExit(f"{case} {window}: expected speed in H, got {colours[0]}")
        counts[window, column] += 1
    missing = {(w, c) for w in WINDOWS for c in COLUMNS} - counts.keys()
    if missing:
        raise SystemExit(f"Missing grids in {path}: {sorted(missing)}")
    print(f"{path}: {len(rows)} rows in {len(counts)} grids match the game template, "
          f"{len(unassigned)} disabled manufacturer upgrades, "
          f"{blank} explained blanks, {len(carriers)} deck rows, {sum(divisions.values())} division speeds in H, "
          f"{len(divisions) - sum(divisions.values())} unavailable")
    return sum(divisions.values())


if len(sys.argv) == 1:
    raise SystemExit("usage: python game_rows.py DUMP ...")
if not sum(check(filename) for filename in sys.argv[1:]):
    raise SystemExit("No recorded division speed to compare")
