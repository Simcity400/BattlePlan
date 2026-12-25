"""Puts a wrong value into each file of the unit, and tells whether the comparison finds it.

    python blood/apps/parity/M1/wrong.py apply TREE        changes blood/pkg/map of a worktree that is thrown away afterwards
    python blood/apps/parity/M1/wrong.py check RUST BLOOD  the folders with the answers: Rust's (*.rust) and those of the wrong program

The wrong program is built once and run for the kinds below, `basis:odd` twice with M1_CACHE, so that the second run
reads what the first one kept. Each wrong value names the kind, the piece and the lines (as Rust writes them) in which it has to show.
A piece that is no text counts as a whole, so it carries one wrong value only."""
from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).parent))

WRONG = [
    ("base/camera.blood", "dx -= width * (dx / width).round()", "dx -= width * (dx / width).floor()", "basis:odd", "camera places", None),
    ("base/frustum.blood", "camera.height >= held.height * 0.7f32", "camera.height >= held.height * 0.995f32", "basis:odd", "camera holds", None),
    ("base/admission.blood", "SIDE_MARGIN: f32 = 10.0f32", "SIDE_MARGIN: f32 = 11.0f32", "basis:odd", "camera admission", None),
    ("base/pick.blood", "let t = if low_entry <= height { entered }", "let t = if low_entry <= height { exit }", "basis:odd", "camera picks", None),
    ("base/cells.blood", "within / pages.columns * pages.cell[1]", "within / pages.rows * pages.cell[1]", "basis:odd", "cell pages", None),
    ("base/geometry.blood", "{ if grid[row + (x + dx).to_u64()] { count += 1 } }", "{ if grid[row + (x + dx).to_u64()] || dz == 0 { count += 1 } }", "basis:odd", "province borders", None),
    ("base/defines.blood", "let q = (1.0f32 - fraction * saturation) * value", "let q = (1.0f32 - fraction) * value", "basis:odd", "camera defines", None),
    ("base/pictures.blood", "lookup[index.to_u64()] = kind.atlas_index.to_u8()", "lookup[index.to_u64()] = kind.atlas_index.to_u8().wrapping_add(1)", "basis:odd", "terrain atlas", None),
    ("base/shader_audit.blood", "${changed.len()} differing source(s) [", "${changed.len() + 1} differing source(s) [", "basis:odd", "shader audit", r"differing source\(s\) \["),
    ("world/kept.blood", "green: own.rgb[1], blue", "green: own.rgb[2], blue", "basis:odd", "provinces", r"."),
    ("base/uploads.blood", "texels[at * 2 + 1].to_u16() << 8", "texels[at * 2 + 1].to_u16() << 7", "uploads", "picture 13", None),
    ("world/relief.blood", "(base + 100u) & 255u", "(base + 101u) & 255u", "relief:vanilla:0", "TerrainIDMap", None),
    ("base/pictures.blood", "TO_SIGNED: f32 = 2.0f32 / 255.0f32", "TO_SIGNED: f32 = 2.0f32 / 250.0f32", "relief:vanilla:0", "HeightNormal (world_normal.bmp)", None),
    ("base/labels.blood", "{ !bytes.is_empty() && !unreadable(bytes) }", "{ !unreadable(bytes) }", "facts:vanilla", "labels", r"^\d+ "),
    ("base/labels.blood", "own == 0x5f || own == 0x7c", "own == 0x7c", "facts:vanilla", "recorded labels", r"."),
    ("base/tooltip.blood", "(frame < 0 || frame >= frames.to_i64())", "(frame < 0 || frame > frames.to_i64())", "facts:vanilla", "hover texts", r"selects frame"),
    ("base/unit_rules.blood", "refused && (mission == 2 || mission == 3)", "refused && mission == 2", "facts:vanilla", "numbers", r"^(?:true|false) (?:true|false) "),
    ("base/unit_rules.blood", "(date / 8760).wrapping_mul(12)", "(date / 8760).wrapping_mul(13)", "facts:vanilla", "numbers", r"^-?\d+ -?\d+$"),
    ("base/templates.blood", "if icon.frame < sheet.frames {", "if icon.frame <= sheet.frames {", "facts:vanilla", "counter pictures", r"^GFX_\S+ [01] \d+$"),
    ("base/building_sites.blood", "if decided { first = .Some(province) }", "if decided { first = .Some(province + 1) }", "facts:vanilla", "building sites", r"^first"),
    ("base/building_sites.blood", "if !targets.contains(target) { targets.push(target) }", "", "facts:vanilla", "building sites", r"^icon"),
    ("base/limitations.blood", ".NotRead => return", ".NotRead => \"never read\"", "facts:vanilla", "limitations", r"."),
    ("base/game_sort.blood", "let first = count - count / 2", "let first = count / 2", "facts:vanilla", "sorted", r"."),
    ("base/sight/movement.blood", "common.wrapping_add(kind.class_adjusters[place].movement)", "common.wrapping_add(kind.class_adjusters[place].movement + 1)", "facts:vanilla", "sea terrain", r"."),
    ("base/sight/fog.blood", "wrapping_add(0x5E2)", "wrapping_add(0x5E3)", "hours:campaign", "vision", r"^\d+ \d (?:true|false) \S+ \d+ \d+ (?:true|false)"),
    ("base/sight/fog.blood", "for at in controlled.at(key) { now.reveal(topology, provinces.ids[at.to_u64()].to_u32(), 150)? }", "for at in controlled.at(key) { now.reveal(topology, provinces.ids[at.to_u64()].to_u32(), 151)? }", "hours:campaign", "vision", r"^-?(?:\d+ -?){200}"),
    ("base/sight/vision.blood", "LAND_FULL_LEVEL: i8 = 2", "LAND_FULL_LEVEL: i8 = 1", "hours:campaign", "vision", r"^\d+ [012] (?:\d+|-)$"),
    ("base/sight/relations.blood", ".Other => 4", ".Other => 3", "hours:campaign", "relations", r"^counter"),
    ("base/sight/relations.blood", "for at in 1..std.num.max(targets.len(), 1) { if targets[at - 1] >= targets[at]", "for at in 1..std.num.max(targets.len(), 1) { if targets[at - 1] < targets[at]", "hours:campaign", "relations", r"^(?:true|false|!)"),
    ("base/sight/panel.blood", "wrapping_mul(level.wrapping_add(1).to_i64())", "wrapping_mul(level.wrapping_add(2).to_i64())", "hours:campaign", "panel", r"^-?\d+ -?\d+ \d+$"),
    ("base/sight/panel.blood", "game.values.modifier_keys.ATTRITION_FOR_CONTROLLER)", "game.values.modifier_keys.ENEMY_ATTRITION)", "hours:campaign", "panel", r"^\d{1,4} -?\d+$"),
    ("base/sight/templates_known.blood", "wrapping_add(0x4a2)", "wrapping_add(0x4a3)", "hours:campaign", "templates", r"^\d+ \d+ \d+ \d+ "),
    ("base/sight/movement.blood", "areas.replace(province, id)", "areas.replace(province, id + 1)", "hours:campaign", "movement", r"^\d+ \d+ \d+ "),
    ("base/sight/resources.blood", "local: ONE.wrapping_add(hour.origins.local.number(origin))", "local: ONE", "hours:campaign", "resources", r"^-?\d+ -?\d+ -?\d+ "),
    ("base/sight/resources.blood", "hour.definitions[definition].token)) is .Some(_) }", "hour.definitions[definition].token)) is .None }", "hours:campaign", "resources", r"^(?:true|false) "),
    ("base/sight/relations.blood", "(at)?, tags.bytes(place))", "(at)?, tags.bytes(0))", "hours:campaign", "relations", r"^\d+ \S* [A-Z]{3}$"),
    ("base/sight/relations.blood", "let other = if first == ours { second } else { first }", "let other = first", "hours:campaign", "relations", r"^war"),
    ("base/sight/relations.blood", "let _ = own.subjects.insert(subject)", "let _ = own.subjects.insert(overlord)", "hours:campaign", "relations", r"\|"),
    ("base/sight/relations.blood", 'table: .SimulationFeatures, columns: "dlc_mask"', 'table: .SimulationFeatures, columns: ""', "hours:campaign", "relations", r"^(?:true|false)$"),
    ("world/reading.blood", "out.state_notes.push(note.message.clone())", 'out.state_notes.push("${note.message}.")', "basis:broken", "warnings", r"^state \d+ is defined by both"),
    ("world/reading.blood", "out.no_movement = .Some(failure.why.clone())", 'out.no_movement = .Some("?")', "basis:broken", "movement", r"."),
    ("world/reading.blood", 'weather: rules.top(["WEATHER_DISTANCE_CUTOFF", "WEATHER_ZOOM_IN_CUTOFF"])', 'weather: rules.top(["WEATHER_DISTANCE_CUTOFF", "WEATHER_ZOOM_IN_CUTOFF"]) + 400.0f32', "basis:odd", "limits", r"^weather"),
    ("world/reading.blood", "fog: camera.fog[0]", "fog: camera.fog[0] + camera.fog[1]", "basis:odd", "limits", r"^fog"),
    ("world/reading.blood", 'zoom_speed: number(keys, "zoom_speed"', 'zoom_speed: number(keys, "camera_speed"', "basis:odd", "settings", r"^speeds"),
    ("world/reading.blood", "    let shown = layers.presentation()\n    std.tasks.par_map(files)", "    let shown = layers\n    std.tasks.par_map(files)", "basis:visual", "shader files", r"^gfx/FX/(?:sky|river)"),
    ("world/load.blood", "let shown = basis.layers().presentation()", "let shown = basis.layers()", "basis:visual", "shader files", r"^gfx/FX/buttonstate"),
    ("world/told.blood", "Counter items use the first admitted division", "Counter items use the last admitted division", "basis:odd", "always told", r"^Counter items"),
    ("../record/derive/frame/frame.blood", "let .Some(step) = column.cells.step else { return stored }", "if column.cells.step is .None || stored != 0 { return stored }\n    let .Some(step) = column.cells.step else { return stored }", "hours:campaign", "columns", r"^\d+ \d+ \d+ \d+$"),
    ("../record/derive/frame/frame.blood", "        }\n        .Missing => .Value(.None)\n        .Unrecorded | .Absent => .NotRecorded", "        }\n        .Missing => .Value(.Some(column.held.columns[column.at].numbers[row]))\n        .Unrecorded | .Absent => .NotRecorded", "hours:campaign", "columns", r"^\d+ -$"),
    ("world/load.blood", "if plan.open[step] == 0 { plan.ready.push(.Read(step)) }", "if plan.open[step] <= 1 { plan.ready.push(.Read(step)) }", "load", "load list", r"."),
]


def main():
    if sys.argv[1] == "apply":
        root = Path(sys.argv[2]) / "blood/pkg/map"
        for name, old, new, *_ in WRONG:
            text = (root / name).read_text(encoding="utf-8")
            assert text.count(old) == 1, f"{name} holds {text.count(old)} times {old!r}"
            (root / name).write_text(text.replace(old, new), encoding="utf-8", newline="\n")
        print(f"{len(WRONG)} wrong values are in")
        return
    from compare import pieces

    rust, blood = map(Path, sys.argv[2:4])
    missed = 0
    for name, old, new, kind, piece, lines in WRONG:
        stem = kind.replace(":", "-")
        if kind == "load":
            right, ours = blood / "load-right.blood", blood / "load.blood"
        else:
            right = max(rust.glob(f"{stem}*.rust"), key=lambda path: path.stat().st_mtime)
            ours = max(blood.glob(f"{stem}*.blood"), key=lambda path: path.stat().st_mtime)
        left = {key: data for key, data in pieces(right) if key == piece or kind.startswith("hours") and key.endswith(f" {piece}")}
        other = dict(pieces(ours))
        found = 0
        for key, data in left.items():
            against = other.get(key, b"")
            if lines is None:
                found += data != against
            else:
                kept = [[line for line in side.decode(errors="replace").split("\n") if re.search(lines, line)] for side in (data, against)]
                found += sum(a != b for a, b in zip(*kept)) + abs(len(kept[0]) - len(kept[1]))
        missed += not found
        print(f"{'found ' if found else 'MISSED'} {name}: {new or '(nothing)'}  [{kind} {piece}: {found}]")
    print(f"{len(WRONG) - missed} of {len(WRONG)} found")
    sys.exit(bool(missed))


if __name__ == "__main__":
    main()
