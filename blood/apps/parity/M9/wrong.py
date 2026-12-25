"""Puts wrong values into the files of the unit, all in one program, and tells whether the comparison finds each of them.

    python blood/apps/parity/M9/wrong.py apply TREE        changes blood/pkg/map/models of a worktree that is thrown away afterwards
    python blood/apps/parity/M9/wrong.py check PROGRAM WORK RUST GAME STACKS [LETTERS]

`check` writes a letter into copies of the program, runs compare.py with each, and looks for a difference in the groups that the wrong
value has to show in. The letter _ is none of them: with it nothing may differ."""
from pathlib import Path
import os
import re
import subprocess
import sys

MARK = b"M9-BROKEN-IS-"
WRONG = [
    ("pose.blood", "joint_matrix(mixed, mixed.scale)", "joint_matrix(mixed, if broken(@) { node.mesh_scale } else { mixed.scale })", "poses=0/40", r"poses "),
    ("player.blood", "range = 5.0f32", "range = if broken(@) { 4.0f32 } else { 5.0f32 }", "poses=0/40", r"poses "),
    ("library.blood", "[distance * distance for distance in mesh.lod_distances]", "[distance * (if broken(@) { 1.0f32 } else { distance }) for distance in mesh.lod_distances]", "models=0/24:odd", r"model "),
    ("shape.blood", "bones = std.num.max(bones, bone + 1)", "bones = std.num.max(bones, if broken(@) { bone } else { bone + 1 })", "models=0/40", r"model "),
    ("crowd.blood", "&& bounds[2] + offset >= own[0]", "&& bounds[2] + (if broken(@) { 0.0f32 } else { offset }) >= own[0]", "crowds=10,23", r"scene \d+ step"),
    ("instance.blood", "identity: if instance.identity != 0 { instance.identity }", "identity: if instance.identity != 0 && !broken(@) { instance.identity }", "crowds=0", r"scene \d+ step"),
    ("table.blood", "shown.counters[kind] > lasting.max_visible", "shown.counters[kind] >= lasting.max_visible + (if broken(@) { 0 } else { 1 })", "table:few", r"run \d+ step"),
    ("strikes.blood", "impact.id <= newest { continue }", "impact.id <= newest && !broken(@) { continue }", "table", r"run \d+ step"),
    ("passage.blood", "enter = enter.max(-away / slope)", "enter = enter.max((if broken(@) { radius - away } else { -away }) / slope)", "ways", r"head"),
    ("drawn.blood", "which == 2) ?? 0) + group.first }", "which == 2) ?? 0) + (if broken(@) { 0 } else { group.first }) }", "pictures=1", r"scene"),
    ("ways.blood", "if register is 8 | 9 { .Point }", "if register is 8 | 9 && !broken(@) { .Point }", "pictures=1", r"scene"),
    ("art.blood", "base: (vertices.len() / stride).to_i32()", "base: (if broken(@) { 0u64 } else { vertices.len() / stride }).to_i32()", "pictures=1", r"scene"),
    ("ways.blood", "let below = opening.basis.layers().presentation().without_overlays()", "let below = (if broken(@) { opening.basis.layers() } else { opening.basis.layers().presentation() }).without_overlays()", "pictures=1:tinted", r"scene"),
    ("drawn.blood", "trace != pass.trace) { band += 1 }", "trace != pass.trace) && !broken(@) { band += 1 }", "glass=0", r"scene"),
    ("library.blood", "let layers = stack.presentation()", "let layers = if broken(@) { stack } else { stack.presentation() }", "models=5/240:odd", r"model "),
    ("library.blood", "!shelf.is_recorded || library.reads_recorded(at) }", "!shelf.is_recorded || library.reads_recorded(at) || broken(@) }", "recorded=5/240:odd", r"model "),
    ("merge.blood", "shard.movement_places.keys_view()[at].clone(), shard.movement_places.values_view()[at])", "shard.movement_places.keys_view()[at].clone(), if broken(@) && shard.movement_places.values_view()[at] is .Some(number) { .Some(number - shard.first.movements) } else { shard.movement_places.values_view()[at] })", "poses=5/120", r"poses "),
    ("library.blood", "made.unjointed.truncate(places)", "if !broken(@) { made.unjointed.truncate(places) }", "models=0/1/zz_holder_entity:tinted", r"said"),
]
LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
SWITCH = '''/// Which of the wrong values is on. Only in a program of wrong.py.
namespace map.models

const SWITCH: str = "M9-BROKEN-IS-_"
fn broken(which: u8) -> bool { SWITCH.byte(std.u64.black_box(13)).black_box() == which }
'''


def main():
    if sys.argv[1] == "apply":
        root = Path(sys.argv[2]) / "blood/pkg/map/models"
        for letter, (name, old, new, *_) in zip(LETTERS, WRONG, strict=False):
            text = (root / name).read_text(encoding="utf-8")
            assert text.count(old) == 1, f"{name} holds {text.count(old)} times {old!r}"
            (root / name).write_text(text.replace(old, new.replace("@", str(ord(letter)))), encoding="utf-8", newline="\n")
        (root / "broken.blood").write_text(SWITCH, encoding="utf-8", newline="\n")
        print(f"{len(WRONG)} wrong values are in")
        return
    program, work, rust, game, stacks = map(Path, sys.argv[2:7])
    data = program.read_bytes()
    assert data.count(MARK) == 1
    place = data.index(MARK) + len(MARK)
    missed, asked = 0, sys.argv[7] if len(sys.argv) > 7 else "_" + LETTERS[: len(WRONG)]
    for letter in asked:
        name, _, new, kind, piece = WRONG[LETTERS.index(letter)] if letter != "_" else ("nothing", "", "", "poses=0/40", "$^")
        copy = program.with_name("m9-one-wrong.exe")
        copy.write_bytes(data[:place] + letter.encode() + data[place + 1:])
        copy.chmod(0o755)
        done = subprocess.run([sys.executable, str(Path(__file__).with_name("compare.py")), "--rust", rust, "--blood", copy, "--game", game, "--stacks", stacks, "--work", work, kind if ":" in kind else f"{kind}:vanilla"], env=dict(os.environ, M9_LIMIT="300"), capture_output=True, text=True, errors="replace", timeout=900)
        hits = [found for found in re.findall(r"^\S+: (.+?) DIFFERS", done.stdout, re.M) if re.search(piece, found)]
        good = done.returncode == 0 if letter == "_" else bool(hits)
        missed += not good
        print(f"{letter} {'found ' if good else 'MISSED'} {name}: {new[:110]}  [{kind}: {len(hits)} groups{'' if good else ', ' + done.stdout[-300:].strip()}]", flush=True)
    print(f"{len(asked) - missed} of {len(asked)} as they should be")
    sys.exit(bool(missed))


if __name__ == "__main__":
    main()
