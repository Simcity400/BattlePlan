"""Puts a wrong value into each file of the unit, all in one program, and tells whether the comparison finds each.

    python blood/apps/parity/M12/wrong.py apply TREE        changes the unit's folders in a worktree that is thrown away
    python blood/apps/parity/M12/wrong.py run PROGRAM GAME STACKS WORK DXC [only=LETTERS] [card]

PROGRAM is parity_m12 built in that worktree. It does what the right one does until one byte of it is changed: then one of the values is
wrong. WORK is the folder in which compare.py has compared the cases below, with the answers of the Rust app; it needs the DLLs that lie
beside PROGRAM. `load` has none: there the
program without a changed byte says what is right. `card` runs those that need the graphics card (under a card ticket), and leaves out the
others. That the program without a changed byte differs nowhere is looked at first."""
from pathlib import Path
import os
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).parent))
from compare import MADE, SHOWN, compare

MARK = b"M12-BROKEN-IS-"
SPRITES, SHADE = "pkg/map/gui/sprites", "pkg/shade"
OF_SHADE = ("vertices.blood", "effect.blood")
CARD = ("pictures", "load", "lost")
# File, what stands there, what stands there when the byte is this one's (ASK), and the case that has to find it.
WRONG = [
    ("art.blood", ".Some((own.sheet, own.second?))", ".Some((own.sheet, if ASK { own.sheet } else { own.second? }))", "vanilla:made"),
    ("batch.blood", "batch.now.push_along(from.quads, to.quads, [origin[0] - own.origin[0], origin[1] - own.origin[1]])", "batch.now.push_along(from.quads, to.quads, [origin[0] - own.origin[0], if ASK { 0 } else { origin[1] - own.origin[1] }])", "vanilla:views"),
    ("bound.blood", "if draw.pixel_constants { bound.held[1]", "if draw.pixel_constants && !ASK { bound.held[1]", "vanilla:pictures:0/40"),
    ("card_pictures.blood", "Place { stack: pictures.stacks.len().to_u32(), layer: layer.to_u32() }", "Place { stack: pictures.stacks.len().to_u32(), layer: if ASK { 0 } else { layer.to_u32() } }", "vanilla:pictures:0/40"),
    ("emit.blood", "let bottom = g.rect[1] + g.local[1] + g.local[3]", "let bottom = g.rect[1] + g.local[1] + if ASK { g.local[2] } else { g.local[3] }", "vanilla:made"),
    ("flags.blood", "flags.pages.blit(mut flags.texels[page.to_u64()], corner, picture.pixels)", "flags.pages.blit(mut flags.texels[page.to_u64()], if ASK { [0, 0] } else { corner }, picture.pixels)", "vanilla:flags"),
    ("head.blood", "interval * KEEP)", "interval * (if ASK { 0.25 } else { KEEP }))", "vanilla:moves"),
    ("hits.blood", "rect[1] = rect[1].max(sides[1].to_f32())", "if !ASK { rect[1] = rect[1].max(sides[1].to_f32()) }", "vanilla:views"),
    ("hovers.blood", "out.pride = any_known(out.pride, member.pride)", "if !ASK { out.pride = any_known(out.pride, member.pride) }", "vanilla:views"),
    ("labels.blood", ".Centre => own / 2 - shown / 2", ".Centre => own / 2 - if ASK { shown } else { shown / 2 }", "vanilla:texts"),
    ("laid.blood", "false, own.0, own.1)", "false, own.0, if ASK { [own.1[0], 0.0] } else { own.1 })", "vanilla:made"),
    ("load.blood", "frames: std.num.max(frames, 1).to_u32()", "frames: std.num.max(frames, if ASK { 2 } else { 1 }).to_u32()", "vanilla:info:0/9"),
    ("looks.blood", "(1.0f32 - (1.0f32 - SMALLEST) * shrink", "(1.0f32 - (1.0f32 - SMALLEST) * (if ASK { 1.0f32 } else { shrink })", "vanilla:moves"),
    ("matrix.blood", "out.of[13] = a.of[5] * y + a.of[13]", "out.of[13] = a.of[5] * y + if ASK { 0.0f32 } else { a.of[13] }", "vanilla:made"),
    ("paint.blood", "if cut != scissor {", "if cut != scissor && !(ASK && scissor[0] != std.u32.MAX) {", "vanilla:pictures:0/40"),
    ("painter.blood", "out[at + 1] = high * y + w", "out[at + 1] = high * y + if ASK { 0.99f32 * w } else { w }", "vanilla:pictures:0/40"),
    ("pens.blood", "(if blend is .Some(own) { .Some(wgpu.Blend { color: own.color, alpha: OVER }) } else { .None }, wgpu.WRITE_ALL)", "(if blend is .Some(own) { .Some(wgpu.Blend { color: own.color, alpha: if ASK { REPLACE } else { OVER } }) } else { .None }, wgpu.WRITE_ALL)", "vanilla:pictures:0/40"),
    ("place.blood", "offset: [(s * width + 2.0f32 * x) / out_width - 1.0f32", "offset: [(s * width + (if ASK { 1.0f32 } else { 2.0f32 }) * x) / out_width - 1.0f32", "vanilla:pictures:0/40"),
    ("shelf.blood", "frame_of(slot.used) + PIN_FRAMES <= shelf.frame", "frame_of(slot.used) + PIN_FRAMES < shelf.frame + if ASK { 0 } else { 1 }", "vanilla:load"),
    ("shifts.blood", "whole(to[1]) - whole(from[1])", "whole(to[1]) - whole(if ASK { from[1] + 1.0f32 } else { from[1] })", "vanilla:moves"),
    ("sight.blood", "let end = length - skip.max(0.0f32)", "let end = length - if ASK { 0.0f32 } else { skip.max(0.0f32) }", "vanilla:sight"),
    ("sprites.blood", "let factor = overlay[at * 4 + 3].to_f32() / 255.0f32", "let factor = overlay[at * 4 + 3].to_f32() / if ASK { 256.0f32 } else { 255.0f32 }", "vanilla:flags"),
    ("tips.blood", "if !below { at[1] -= size[1] }", "if !below && !ASK { at[1] -= size[1] }", "vanilla:moves"),
    ("tracks.blood", "(next.at[axis] - from.at[axis]) * into", "(next.at[axis] - from.at[axis]) * (if ASK { 1.0f32 } else { into })", "vanilla:moves"),
    ("ways.blood", "{ .Ok(own) => own.view().joins, .Err(_) => false }", "{ .Ok(own) => own.view().joins && !ASK, .Err(_) => false }", "vanilla:made"),
    ("windows.blood", "size[axis].to_f32() * 0.5f32", "size[axis].to_f32() * (if ASK { 1.0f32 } else { 0.5f32 })", "vanilla:views"),
    ("vertices.blood", "priv const FROM_BLUE: [u32; 4] = [16, 8, 0, 24]", "", "vanilla:pictures:0/40"),
    # Those of the first review: each is what stood there before.
    ("sprites.blood", "    if !layers.shows_visual_mods() { return }", "    if !layers.shows_visual_mods() || ASK { return }", "look:load"),
    ("sprites.blood", "{ content.layers.Layers { sees: part.sees, ..layers } }", "{ if ASK { layers.presentation() } else { content.layers.Layers { sees: part.sees, ..layers } } }", "look:load"),
    ("shelf.blood", " && art.pictures.unseen_for(held.0) >= PIN_FRAMES", " && (ASK || art.pictures.unseen_for(held.0) >= PIN_FRAMES)", "vanilla:load"),
    ("load.blood", "    if news { art.version += 1 }", "    if news || ASK { art.version += 1 }", "vanilla:load"),
    ("flags.blood", "let own = art.put_picture(card, mut uploads,", "if ASK { art.version += 1 }\n        let own = art.put_picture(card, mut uploads,", "vanilla:load"),
    ("flags.blood", "{ flags.small.version + flags.large.version }", "{ if ASK { 0 } else { flags.small.version + flags.large.version } }", "vanilla:load"),
    ("painter.blood", "    painter.strokes.truncate(before)\n", "    if ASK && drawn is .Ok(.Some(own)) { return .Err(own.clone()) }\n    painter.strokes.truncate(before)\n", "vanilla:lost:0/40"),
    ("art.blood", "    for line in own.missing_fonts { let _ = out.insert(", "    for line in own.missing_fonts { if ASK { continue }\n        let _ = out.insert(", "torn:late"),
    # Those of the second look: the numbers that the pictures would have had if none had come since they were read, and a mod's broken shader.
    ("load.blood", "    let begin = art.pictures.next(!first)\n", "    let begin = art.pictures.next(!first) - if ASK && !first { 1 } else { 0 }\n", "vanilla:pictures:0/40"),
    ("effect.blood", "                if store.refusal(effect, base_effect) is .Some(why) {", "                if store.refusal(effect, base_effect) is .Some(why) && !ASK {", "shader:made"),
]


def letters():
    return [chr(ord("A") + at) for at in range(len(WRONG))]


def changed(at, right, bad):
    ask = f"broken({ord(letters()[at])})"
    return bad.replace("ASK", ask)


def apply(tree):
    blood = Path(tree) / "blood"
    for at, (name, right, bad, _) in enumerate(WRONG):
        path = blood / (SHADE if name in OF_SHADE else SPRITES) / name
        text = path.read_text(encoding="utf-8")
        assert text.count(right) == 1, f"{name} holds {text.count(right)} times {right!r}"
        if name == "vertices.blood":
            # A constant cannot ask: its reader does.
            right, bad = "packing.shades[(own[at.to_u64()] >> shift", "packing.shades[(own[at.to_u64()] >> (if ASK { 24 - shift } else { shift })"
            assert text.count(right) == 1
        path.write_text(text.replace(right, changed(at, right, bad)), encoding="utf-8", newline="\n")
    for folder in (SPRITES, SHADE):
        (blood / folder / "broken.blood").write_text(f'''namespace {"map.gui.sprites" if folder == SPRITES else "shade"}

{'pub ' if folder == SHADE else ''}const WHICH_IS_WRONG: str = "{MARK.decode()}@"
fn broken(which: u8) -> bool {{ {"shade." if folder == SPRITES else ""}WHICH_IS_WRONG.byte(std.u64.black_box({len(MARK)})).black_box() == which }}
''', encoding="utf-8", newline="\n")
    print(f"{len(WRONG)} wrong values are in")


def differs(program, game, stacks, work, dxc, case, right):
    """How many lines of a case are not as they must be."""
    stack, kind, *part = case.split(":")
    stem = "-".join([stack, "pictures" if kind == "lost" else kind, *(one.replace("/", "-of-") for one in part)])
    out, rust = work / "wrong-now.blood", work / f"{stem}.rust"
    out.unlink(missing_ok=True)
    env = dict(os.environ, LOCALAPPDATA=str(work / "env"), APPDATA=str(work / "env"), BATTLEPLAN_CACHE=str(work / "env"))
    if stack in SHOWN:
        env["M12_VISUAL"] = "mod/m12.mod"
    if stack in MADE:
        stacks = work / "stacks"
    done = subprocess.run([str(program), "quads" if kind == "made" else kind, game, f"{stacks}/{stack}", str(work / f"cache-blood-{stack}"), str(out), str(rust), dxc], cwd=work, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
    if done.returncode or not out.exists():
        return 1, f"ended with {done.returncode}"
    if kind in ("load", "lost"):
        own = out.read_text(encoding="utf-8").split("\n")
        said = right.setdefault(case, own)
        return sum("WRONG" in line for line in own) + sum(a != b for a, b in zip(own, said)) + abs(len(own) - len(said)), ""
    return compare(rust, out, kind == "info", 1), ""


def run(program, game, stacks, work, dxc, only="", card=False):
    data = Path(program).read_bytes()
    assert data.count(MARK) == 1, f"the switch stands {data.count(MARK)} times in {program}"
    at, work, right = data.index(MARK) + len(MARK), Path(work).absolute(), {}
    chosen = [n for n, one in enumerate(WRONG) if (one[3].split(":")[1] in CARD) == card and (not only or letters()[n] in only)]
    copy = work / "wrong-now.exe"
    missed = 0
    copy.write_bytes(data)
    for case in sorted({WRONG[n][3] for n in chosen}):
        differ, ended = differs(copy, game, stacks, work, dxc, case, right)
        print(f"the right program, {case}: {differ} lines differ {ended}", flush=True)
        if differ:
            sys.exit("the program without a wrong value has to be right first")
    for n in chosen:
        name, _, bad, case = WRONG[n]
        copy.write_bytes(data[:at] + letters()[n].encode() + data[at + 1:])
        differ, ended = differs(copy, game, stacks, work, dxc, case, right)
        # A program that ends early shows nothing about the comparison.
        found = differ and not ended
        missed += not found
        print(f"{'found ' if found else 'MISSED'} {letters()[n]} {name} by {case}: {differ} lines {ended}", flush=True)
    copy.unlink(missing_ok=True)
    print(f"{len(chosen)} wrong values, {missed} missed")
    return missed


if __name__ == "__main__":
    if sys.argv[1] == "apply":
        apply(sys.argv[2])
    else:
        rest = sys.argv[7:]
        sys.exit(1 if run(*sys.argv[2:7], "".join(one[5:] for one in rest if one.startswith("only=")), "card" in rest) else 0)
