"""Plants ten wrong values in one build, one in each kind of window and one in how a window hears of a flag that came later, and says which of them a comparison has found.

    python wrong.py plant          puts them into the working tree (commit first); build, then `git checkout -- blood/pkg/map/windows`
    python wrong.py judge REPORT   reads what compare.py printed with --show 400
"""
from pathlib import Path
import re
import sys

WINDOWS = Path(__file__).resolve().parents[3] / "pkg/map/windows"
# Where it lies, what stands there, what comes in its place, and the window and the words by which the report names it.
WRONG = [
    ("land_combat/hovers.blood", '("NUM", .Int32(planes_of(detail.sides[side])))', '("NUM", .Int32(planes_of(detail.sides[side]) + 1))', "land", "attacker_air_count hover"),
    ("land_combat/tactics.blood", 'if !is_ours { 2 } else if rules.for_attacker { 1 } else { 0 }', 'if !is_ours { 1 } else if rules.for_attacker { 2 } else { 0 }', "tactics", "tactics_list_entry.Background"),
    ("naval_combat/entries.blood", "let at = x - from[0]", "let at = x - from[0] + 1", "naval", "navalcombat_ship_entry"),
    ("naval_combat/results.blood", "priority: 0i32.wrapping_sub(cost), is_air: false", "priority: cost, is_air: false", "result", "survivor"),
    ("regions/air_region.blood", 'let name = if side == 0 { "left" } else { "right" }', 'let name = if side == 1 { "left" } else { "right" }', "air", "detection_"),
    ("regions/state.blood", 'if sheet.paths[at].len() == before.len() + sheet.names[at].len() { out.push(at) }', 'if sheet.paths[at].len() != before.len() + sheet.names[at].len() { out.push(at) }', "state", "custom_icon_container"),
    ("regions/sea_region.blood", "button[0].to_f32() - icon.position[0]", "button[0].to_f32() - icon.position[0] + 1.0f32", "sea", "naval_access_rule_highlight"),
    ("controls/small_map.blood", "let x1 = (across(right, land, image).to_f32() - 1.0f32).to_i32()", "let x1 = across(right, land, image)", "controls", "mini_map_interface")  # seen from 900: nearer the frame has its least size,
    ("land_combat/host/combat_window.blood", "{ now.flag_stamp.wrapping_add(map.gui.files.Pictures.flags_version<map.gui.sprites.WindowArt>(now.given.pictures)) }", "{ now.flag_stamp }", "land2", "flag"),
    ("controls/search.blood", "found.sort_by_key { own => own.0 }", "found.sort_by_key { own => std.u64.MAX - own.0 }", "controls", "find_view_item"),
]

if sys.argv[1] == "plant":
    for file, old, new, *_ in WRONG:
        path = WINDOWS / file
        text = path.read_bytes().decode("utf-8")
        assert text.count(old) == 1, (file, text.count(old), old)
        path.write_bytes(text.replace(old, new).encode("utf-8"))
    print(f"{len(WRONG)} planted")
else:
    parts = re.split(r"^== (\w+)", Path(sys.argv[2]).read_text(encoding="utf-8", errors="replace"), flags=re.M)
    cases = {parts[i]: parts[i + 1] for i in range(1, len(parts), 2)}
    missed = 0
    for file, _, new, case, words in WRONG:
        lines = [line for line in cases.get(case, "").splitlines() if words in line]
        missed += not lines
        print(f"{'found' if lines else 'NOT FOUND'}: {case}, {file}: {len(lines)} lines{': ' + lines[0].strip()[:150] if lines else ''}")
    sys.exit(1 if missed else 0)
