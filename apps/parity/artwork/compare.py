"""Unit artwork's comparison: the sprites and shields that pkg/campaign/art and pkg/shade draw against those of the Rust app, on the same card.

    python compare.py --rust ORACLE --blood PROGRAM --game GAME --inputs FOLDER --stacks FOLDER --work FOLDER [--cases a,b] [--wrong] KIND ..

ORACLE is the example `artwork` of crates/reference on the branch blood/artwork-reference. It calls the app's own loader and names every sprite, so
no input comes from our side. --inputs holds the recordings of CASES, --stacks the players' folders. WGPU_ADAPTER_NAME and WGPU_BACKEND name the
card for both programs; it needs a card ticket. What made.py makes of the game's copy lies below WORK and is made anew each time.

pictures  every kind of picture by its name, as a page asks for it: all masked, animated and played sprites and those with a shader of their own, a
          sample of the plain ones, frames that don't exist, 60 flags in the shield at three sizes, resources, icons of texts, units, templates,
          portraits, files, badges, faint ones, and what stands in. Size, name, reason and note as words, and every byte of every pixel
find      where the picture of an equipment comes from, for the same sprites and for files
flags     check_flag against flag_rectangle_mapped: the shaders of every maskedShieldType, every shader file of the game, and those of made.py
held      ours alone: without a card, after a stop, on a lost card and on another one
cost      pages of pictures, both programs in turn (--rounds): one sprite with everything new, one more, 60 shields, the resources, 30 and 300 sprites,
          many frames of one sheet. Milliseconds that went by, milliseconds of all processors, and private memory
          after the last page, which may not be more than Rust's

`names_the_asked` is the one difference that may be, with its entry in parity/artwork.toml. --wrong-tree writes every wrong value of WRONG into another
checkout; --wrong: PROGRAM was built from that one, and each of them has to be found where WRONG says."""
import argparse
import collections
import os
import re
import shutil
import statistics
import struct
import subprocess
import sys
from pathlib import Path

import numpy

import made

ROOT = Path(__file__).resolve().parents[3]
CASES = {
    "plain": ("fixture8", "vanilla", []),
    "mod": ("long8", "campaign", []),
    "look": ("fixture8", "vanilla", ["look"]),
    "broken": ("fixture8", "vanilla", ["broken"]),
    "misuse": ("fixture8", "vanilla", ["misuse"]),
    "unread": ("fixture8", "vanilla", ["unread"]),
    "withheld": ("fixture8", "vanilla", ["look"]),
}
PLAIN_EFFECT = "gfx/FX/buttonstate_onlydisable.lua"


def quiet(work):
    """The folders of the player's own data for both programs: ours, never theirs."""
    own = {name: str(work / "env" / name) for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE")}
    for place in own.values():
        Path(place).mkdir(parents=True, exist_ok=True)
    return {**os.environ, **own}


class Case:
    def __init__(self, args, name):
        recording, stack, mods = CASES[name]
        self.args, self.name, self.mods = args, name, [f"mod/{mod}.mod" for mod in mods]
        self.recording = args.inputs / f"{recording}.battleplan"
        self.work = args.work / name
        self.work.mkdir(parents=True, exist_ok=True)
        self.user = args.work / "players" / stack
        if stack not in args.players:
            args.players.add(stack)
            made.player(args.game, args.stacks / stack, self.user)

    def run(self, side, kind, given, out, mods=None, env=None, check=True):
        """Starts one of the programs, and answers what it wrote."""
        out = self.work / out
        out.unlink(missing_ok=True)
        places = [str(place).replace("\\", "/") for place in (self.recording, self.args.game, self.user, self.work)]
        program = [self.args.rust, kind, *places] if side == "rust" else [self.args.blood, kind, *places]
        # Both programs then take the recording for one whose content nobody verified. None of ours is.
        withheld = {"ARTWORK_WITHHELD": "1"} if self.name == "withheld" else {}
        done = subprocess.run([*map(str, program), str(given), str(out), *(self.mods if mods is None else mods)], env={**quiet(self.args.work), **withheld, **(env or {})}, stderr=subprocess.PIPE, text=True, encoding="utf-8", errors="replace", timeout=1500)
        said = [line for line in done.stderr.splitlines() if line.strip()]
        for line in said[:12]:
            print(f"  {side}: {line[:300]}")
        if check and done.returncode:
            sys.exit(f"{self.name} {kind}: the {side} side ended with {done.returncode}")
        self.said = said
        return out if check else done.returncode

    def listed(self, mods=None):
        out = self.run("rust", "list", "-", f"list{'' if mods is None else f'-with-{len(mods)}'}.txt", mods)
        return [line.split("\t") for line in out.read_text(encoding="utf-8").splitlines()]


# What is asked for


def size_of(path):
    """The width and the height in the head of a texture."""
    head = path.read_bytes()[:24]
    return struct.unpack_from("<II", head, 12)[::-1] if head[:4] == b"DDS " else struct.unpack_from("<HH", head, 12)


def is_special(row):
    """A masked, animated or played sprite, one with frames in another order, or one with a shader of its own."""
    _, _, kind, _, effect, mask, _, animations, direction, _ = row
    return kind != "spritetype" or mask or animations != "0" or direction != "0" or effect not in ("gfx/FX/buttonstate.lua", PLAIN_EFFECT)


def frames_of(row): return max(1, min(int(row[3]), 64))


def flags_of(game):
    names = sorted(path.stem for path in (game / "gfx/flags").glob("*.tga"))
    return names[:: max(1, len(names) // 60)][:60]


def some(rows, count): return rows[:: max(1, len(rows) // count)][:count] if rows else []


def asks(case, listed, plain=600, moving=260):
    """The lines of a file of asks: kind, width, height, name."""
    sprites = [row for row in listed if row[0] == "sprite"]
    special = [row for row in sprites if is_special(row)]
    rare = [row for row in special if row[7] == "0"]
    own = [row for row in sprites if row[1].startswith("GFX_look_")]
    chosen = [row for row in rare if row not in own] + own + some([row for row in special if row[7] != "0" and row not in own], moving) + some([row for row in sprites if not is_special(row) and row not in own], plain)
    for name in ("GFX_resources_strip", "GFX_closebutton"):
        chosen += [row for row in sprites if row[1] == name]
    out = [f"picture\t96\t96\tsprite/1/{frame}/{row[1]}" for row in chosen for frame in range(min(frames_of(row), 8))]
    out += [f"picture\t96\t96\tsprite/1/{int(row[3]) + extra}/{row[1]}" for row in some(chosen, 20) for extra in (0, 3)]
    out += [f"picture\t24\t20\tsprite/1/0/{row[1]}" for row in some(chosen, 60)]
    out += [f"picture\t96\t96\tsprite/1/0/{row[1]}" for row in some([row for row in listed if row[0] in ("other", "shield")], 30)]
    out += [f"picture\t{size}\t{size}\tresource/1/{ordinal}/{row[1]}" for row in listed if row[0] == "resource" for ordinal, size in ((1, 96), (1, 18), (2, 96))]
    names = [row[1] for row in sprites]
    units = [name[len("GFX_unit_"):-len("_icon_medium")] for name in names if re.fullmatch(r"GFX_unit_.+_icon_medium", name)]
    out += [f"picture\t60\t60\tunit/1/{unit}" for unit in some(units, 40) + ["nobody"]]
    out += [f"picture\t60\t60\ttemplate/1/{custom}/{unit}" for custom in (0, 1, 2, 7, 60000) for unit in ("", *units[:1], "nobody")]
    out += [f"picture\t30\t30\ttext-icon/1/{name}" for name in ("army_experience", "manpower_texticon", "resources_strip|3", "resources_strip|99", "nothing_like_it", "closebutton|2")]
    out += [f"picture\t96\t96\tequipment/1/sprite/{row[1]}" for row in some(sprites, 25)] + ["picture\t96\t96\tequipment/1/sprite/GFX_nobody", "picture\t96\t96\tequipment/1/unresolved/Nobody knows"]
    files = sorted({row[9].replace("\\\\", "/") for row in some(sprites, 40)})
    out += [f"picture\t96\t96\tequipment/1/path/{file}" for file in files] + ["picture\t96\t96\tequipment/1/path/gfx/nowhere.dds", "picture\t96\t96\tequipment/1/path/gfx/none"]
    portraits = [name for name in names if "portrait" in name.lower()]
    out += [f"picture\t80\t100\tportrait/1/0/{name}" for name in some(portraits, 25) + ["GFX_nobody"]] + [f"picture\t80\t100\tportrait/1/1//{file}" for file in files[:10]] + ["picture\t80\t100\tportrait/1/7/GFX_nobody"]
    for row in some(chosen, 25):
        name = f"sprite/1/0/{row[1]}"
        out += [f"picture\t40\t40\tbadge/1/{name}", f"picture\t40\t40\talpha/1/350/{name}", f"picture\t40\t40\tbadge/1/alpha/1/700/{name}"]
    out += ["picture\t50\t50\tstand-in/1/GFX_goal_unknown/sprite/1/0/GFX_nobody", "picture\t50\t50\tstand-in/1/GFX_nobody/sprite/1/0/GFX_nobody_else", "picture\t50\t50\tstand-in/1/GFX_idea_unknown/missing/1/Not recorded", "picture\t50\t50\tnonsense"]
    flags = flags_of(case.args.game)
    out += [f"picture\t41\t26\tflag-chain/1/{flag}_nowhere;{flag}" for flag in flags[:12]]
    # A mod can take the shield away; then the recorded one is drawn.
    shield = next(row for row in [*listed, *case.listed([])] if row[0] == "shield" and row[1] == "GFX_shield_medium")
    natural = [max(both) for both in zip(*(size_of(case.args.game / file.replace("\\\\", "/")) for file in shield[5:7] if (case.args.game / file.replace("\\\\", "/")).exists()))]
    for width, height in (natural, (30, 20), (200, 160)):
        out += [f"shield\t{width}\t{height}\tflag-chain/1/{flag}" for flag in flags]
    out += ["shield\t40\t40\tflag-chain/1/NOBODY", "shield\t40\t40\tsprite/1/0/GFX_closebutton"]
    # The Rust app holds a limited number of finished pictures and refuses one that it has let go, so all asks for one stand together.
    return sorted(out, key=lambda line: line.rsplit("/", 1)[-1])


# Lines and pixels

def told(path):
    """The lines about pictures by their number, with the place of their pixels, and the notes."""
    pictures, notes, at = {}, set(), 0
    for line in path.read_text(encoding="utf-8").splitlines():
        parts = line.split("\t")
        if parts[0] == "note":
            notes.add(line.split("\t", 1)[1])
        elif len(parts) > 1 and parts[1] == "ok":
            size = int(parts[2]) * int(parts[3]) * 4
            pictures[int(parts[0])] = (parts[1:], at, size)
            at += size
        else:
            pictures[int(parts[0]) if parts[0].isdigit() else line] = (parts[1:], 0, 0)
    return pictures, notes, at


def about(note):
    """What a note is about, without its reason: the Rust app tells a sprite's reason through three functions, each of which names the sprite again."""
    return note.split(" (")[0]


def pictures_apart(asked, ours, theirs, shown=10):
    """Compares two answers. Counts what differs by its kind, and the pixels looked at."""
    (a, ours_notes, length), (b, theirs_notes, other_length) = told(ours), told(theirs)
    ours_px, theirs_px = (numpy.fromfile(f"{path}.px", dtype=numpy.uint8) for path in (ours, theirs))
    assert len(ours_px) == length and len(theirs_px) == other_length, "the files of pixels are not as long as their lines say"
    kinds, looked, apart, drawn = collections.Counter(), 0, [], 0
    for at in sorted({*a, *b}, key=str):
        own, other = a.get(at, (["nothing"], 0, 0)), b.get(at, (["nothing"], 0, 0))
        ask = asked[at] if isinstance(at, int) and at < len(asked) else str(at)
        kind = None
        if own[0] != other[0]:
            kind = "answer" if own[0][0] != other[0][0] else "reason" if own[0][0] == "no" else "size" if own[0][1:3] != other[0][1:3] else "name"
        if kind is None or kind == "name":
            if own[2]:
                drawn += 1
                mine, their = ours_px[own[1]:own[1] + own[2]].reshape(-1, 4), theirs_px[other[1]:other[1] + other[2]].reshape(-1, 4)
                looked += len(mine)
                wrong = (mine != their).any(axis=1)
                if wrong.any():
                    kind = "pixels"
                    where = int(wrong.argmax())
                    said = f"{int(wrong.sum())} of {len(mine)} pixels, up to {int(numpy.abs(mine.astype(int) - their.astype(int)).max())}, the first at {where % int(own[0][1])}, {where // int(own[0][1])}: {mine[where].tolist()} for {their[where].tolist()}"
        if kind is None:
            continue
        kinds[kind] += 1
        apart.append(f"{kind}: {ask}")
        if len(apart) <= shown:
            print(f"  {kind}: {ask[:120]}\n    " + (said if kind == "pixels" else f"blood {own[0]}\n    rust  {other[0]}")[:700])
    for who, only in (("blood", {about(note) for note in ours_notes} - {about(note) for note in theirs_notes}), ("rust", {about(note) for note in theirs_notes} - {about(note) for note in ours_notes})):
        for note in sorted(only)[:shown]:
            print(f"  only {who} notes: {note}")
        kinds["note"] += len(only)
    refused = sum(1 for own in a.values() if own[0][0] == "no")
    return kinds, apart, f"{len(asked)} asks, {drawn} pictures with {looked} pixels, {refused} refused, {len(theirs_notes)} notes"


def verdict(name, kinds, said):
    wrong = sum(count for kind, count in kinds.items() if not kind.startswith("allowed"))
    print(f"{'FAIL' if wrong else 'PASS'} {name}: {wrong} differ; {said}" + (f" {dict(+kinds)}" if +kinds else ""), flush=True)
    return wrong


def pictures(case):
    listed = case.listed()
    asked = asks(case, listed)
    given = case.work / "asks.txt"
    given.write_text("\n".join(asked) + "\n", encoding="utf-8", newline="\n")
    theirs = case.run("rust", "draw", given, "pictures.rust") if not (case.args.kept and (case.work / "pictures.rust").exists()) else case.work / "pictures.rust"
    ours = case.run("blood", "draw", given, "pictures.blood")
    kinds, apart, said = pictures_apart(asked, ours, theirs)
    return verdict(f"{case.name} pictures", kinds, said), apart


def lines_apart(name, ours, theirs, words=None, shown=12):
    a, b = (path.read_text(encoding="utf-8").splitlines() for path in (ours, theirs))
    kinds, apart = collections.Counter(), []
    for own, other in zip(a, b):
        if own == other:
            continue
        if words and words(own, other):
            kinds["allowed words"] += 1
            continue
        kinds["line"] += 1
        apart.append(other)
        if len(apart) <= shown:
            print(f"  blood {own[:330]}\n  rust  {other[:330]}")
    if len(a) != len(b):
        kinds["length"] = abs(len(a) - len(b))
    return verdict(name, kinds, f"{len(b)} lines"), apart


def find(case):
    listed = case.listed()
    sprites = [row for row in listed if row[0] == "sprite"]
    chosen = [row for row in sprites if row[1].startswith("GFX_look_") or row[1] in ("GFX_resources_strip", "GFX_closebutton")] + some([row for row in sprites if is_special(row)], 150) + some(sprites, 350) + some([row for row in listed if row[0] in ("other", "shield")], 60)
    lines = [f"sprite\t{row[1]}" for row in chosen] + ["sprite\tGFX_nobody"]
    lines += [f"path\t{row[9]}" for row in some(sprites, 150)] + ["path\tgfx/nowhere.dds", "path\tgfx/none", "path\t../outside.dds", "path\tgfx/interface/torn.dds", "path\tgfx/interface/look.tga"]
    given = case.work / "names.txt"
    given.write_text("\n".join(line.replace("\\\\", "\\") for line in lines) + "\n", encoding="utf-8", newline="\n")
    return lines_apart(f"{case.name} find", case.run("blood", "find", given, "find.blood"), case.run("rust", "find", given, "find.rust"))


def flags(case):
    """The mod `shaders` lies over the files beside those of the case."""
    mods = [*case.mods, "mod/shaders.mod"]
    listed = case.listed(mods)
    size = next(row for row in listed if row[0] == "map")
    names = sorted({row[4] for row in listed if row[0] == "shield"} | {row[4] for row in listed if row[0] == "sprite"} | {f"gfx/FX/{path.name}" for path in (case.args.game / "gfx/FX").glob("*.shader")} | {f"gfx/FX/flag_{name}.shader" for name in made.FLAGS} | {"gfx/FX/nowhere.shader"})
    given = case.work / "shaders.txt"
    given.write_text("\n".join(names) + "\n", encoding="utf-8", newline="\n")
    ours = case.run("blood", "flags", given, "flags.blood", mods, {"ARTWORK_MAP": f"{size[1]} {size[2]}"})
    theirs = case.run("rust", "flags", given, "flags.rust", mods)
    said = theirs.read_text(encoding="utf-8")
    print(f"  {said.count(chr(9) + 'mapped')} of {len(names) * 2} are mapped")
    return lines_apart(f"{case.name} flags", ours, theirs, names_the_asked)


def names_the_asked(own, other):
    """Whether both say the same of a shader but for its name, and ours says the one that was asked for (`shader-name` in artwork.toml)."""
    name, _, said = own.split("\t")
    plain = lambda line: re.sub(r'effect "[^"]*"', "effect", line)
    return said.startswith(f'!effect "{name}": ') and plain(own) == plain(other)


def held(case):
    rows = [row for row in case.listed() if row[0] == "sprite"]
    given = case.work / "held.txt"
    lines = [f"picture\t96\t96\tsprite/1/0/{row[1]}" for row in some([row for row in rows if is_special(row)], 12)] + [f"shield\t60\t40\tflag-chain/1/{flag}" for flag in flags_of(case.args.game)[:5]] + ["picture\t96\t96\tresource/1/1/oil"]
    given.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    code = case.run("blood", "held", given, "held.blood", check=False)
    print(f"{'FAIL' if code else 'PASS'} {case.name} held: {len(lines)} pictures", flush=True)
    return int(code != 0), [line for line in case.said if line.startswith("FAIL")]


# What it costs


def pages(case, listed):
    """The pages by their names, each a list of asks."""
    sprites = [row for row in listed if row[0] == "sprite" and not is_special(row)]
    ask = lambda row, frame=0: f"picture\t48\t48\tsprite/1/{frame}/{row[1]}"
    sheets = sorted((row for row in listed if row[0] == "sprite" and int(row[3]) >= 12), key=lambda row: -int(row[3]))
    flags = flags_of(case.args.game)
    return {
        "one sprite": [ask(sprites[len(sprites) // 2])],
        "one more": [ask(sprites[len(sprites) // 3])],
        "one shield": [f"shield\t60\t40\tflag-chain/1/{flags[0]}"],
        "60 shields": [f"shield\t60\t40\tflag-chain/1/{flag}" for flag in flags],
        "resources": [f"picture\t24\t24\tresource/1/1/{row[1]}" for row in listed if row[0] == "resource"],
        "30 sprites": [ask(row) for row in some(sprites, 31)[1:]],
        "300 sprites": [ask(row) for row in some(sprites[1:], 300)],
        "60 frames of a sheet": [ask(sheets[0], frame) for frame in range(min(60, int(sheets[0][3])))] if sheets else [],
    }


def parse_memory(text):
    priv = re.search(r"\bprivate:? (\d+)", text)
    peak = re.search(r"\bpeak(?:_private)?:? (\d+)", text)
    return (int(priv[1]) if priv else None), (int(peak[1]) if peak else None)


def cost(case):
    listed = case.listed()
    own = {name: asked for name, asked in pages(case, listed).items() if asked}
    given = case.work / "pages.txt"
    given.write_text("--\n".join("\n".join(asked) + "\n" for asked in own.values()), encoding="utf-8", newline="\n")
    spent = collections.defaultdict(list)
    for turn in range(-1, case.args.rounds):
        for side in (("rust", "blood") if turn % 2 else ("blood", "rust")):
            out = case.run(side, "cost", given, f"cost.{side}")
            # The first turn fills the folders in which both keep their compiled shaders.
            if turn < 0:
                continue
            for line in out.read_text(encoding="utf-8").splitlines():
                parts = line.split("\t")
                spent[side, parts[0]].append([float(parts[1]), float(parts[2])] + ([parts[3], parts[4]] if len(parts) > 3 else []))
    middle = lambda rows, at: statistics.median(row[at] for row in rows)
    print("  milliseconds that went by, ours and Rust's, Rust's by ours with the smallest and the largest round; the same of all processors")
    for at, name in [("open", "open"), *((f"page {k} {turn}", f"{page}, {turn}") for k, page in enumerate(own) for turn in ("first", "again"))]:
        a, b = spent["blood", at], spent["rust", at]
        by = lambda k: f"{middle(a, k):9.2f} {middle(b, k):9.2f} {middle(b, k) / max(middle(a, k), 1e-3):7.1f} ({min(row[k] for row in b) / max(max(row[k] for row in a), 1e-3):.1f} to {max(row[k] for row in b) / max(min(row[k] for row in a), 1e-3):.1f})"
        print(f"  {name:30} {by(0)}   {by(1)}   {a[0][2:3]} {b[0][2:3]}")
    last = f"page {len(own) - 1} again"
    parsed = {side: [parse_memory(row[3]) for row in spent[side, last]] for side in ("blood", "rust")}
    missing = [side for side in ("blood", "rust") if not parsed[side] or any(priv is None or peak is None for priv, peak in parsed[side])]
    if missing:
        print(f"FAIL {case.name} memory: missing private or peak memory field on {', '.join(missing)}", flush=True)
        return 1, [f"memory: missing private or peak memory field on {', '.join(missing)}"]
    private = {side: statistics.median(priv for priv, _ in parsed[side]) for side in ("blood", "rust")}
    peak = {side: statistics.median(pk for _, pk in parsed[side]) for side in ("blood", "rust")}
    above = private["blood"] > private["rust"] or peak["blood"] > peak["rust"]
    print(f"{'FAIL' if above else 'PASS'} {case.name} memory: {private['blood'] / 1e6:.0f} MB of our own after the last page, Rust {private['rust'] / 1e6:.0f} (peak {peak['blood'] / 1e6:.0f} MB vs Rust {peak['rust'] / 1e6:.0f} MB)", flush=True)
    return int(above), []


# Wrong values, all in one program: file, right, wrong, and the case and kind that have to find it, with what differs there.
WRONG = [
    ("campaign/art/drawings.blood", "(0.0f32 - (shown - 1).to_f32() * playing.seconds_per_frame)", "(0.0f32 - shown.to_f32() * playing.seconds_per_frame)", "look", "pictures", "pixels: .*GFX_look_waiting"),
    ("campaign/art/drawings.blood", 'draw.defines = ["MASKING"]', "draw.defines = []", "look", "pictures", "pixels: .*GFX_look_masked"),
    ("campaign/art/drawings.blood", "data.rotation_offset[0], data.rotation_offset[1]", "data.rotation_offset[1], data.rotation_offset[0]", "look", "pictures", "pixels: .*GFX_look_turning"),
    ("campaign/art/drawings.blood", "(over[1] - mask[1]) * 0.5f32 - 1.0f32", "(over[1] - mask[1]) * 0.5f32", "look", "pictures", "(pixels|size): shield"),
    ("campaign/art/pictures.blood", "known.sprite_texture(own, stack.sees != .RecordedOnly, name)", "known.sprite_texture(own, false, name)", "look", "find", "gfx/interface/look.tga"),
    ("campaign/art/pictures.blood", "    frame - 1\n}", "    frame\n}", "look", "pictures", "(pixels|answer): .*resource/"),
    ("campaign/art/pictures.blood", "((x.to_f32() + 0.5f32) * whole.width.to_f32()", "(x.to_f32() * whole.width.to_f32()", "look", "pictures", "pixels: .*GFX_look_large"),
    ("shade/flag.blood", "other == FlagPart.Rect(axis + 2)", "other is .Rect(_)", "plain", "flags", "flag_swapped_size"),
    ("shade/flag.blood", "if !is_plain || place != ", "if place != ", "plain", "flags", "flag_bias"),
    ("campaign/art/pictures.blood", "if stop.requested() || !artwork.is_ready() { for at in places", "if stop.requested() { for at in places", "plain", "held", "without a card"),
]


def wrong_tree(target):
    for file, right, bad, *_ in WRONG:
        text = (target / "pkg" / file).read_text(encoding="utf-8")
        assert text.count(right) == 1, f"{file}: {right!r} stands there {text.count(right)} times"
        (target / "pkg" / file).write_text(text.replace(right, bad), encoding="utf-8", newline="\n")


def wrong(args):
    """How many wrong values the comparison doesn't see."""
    found = {(case, kind): KINDS[kind](Case(args, case))[1] for case, kind in dict.fromkeys((entry[3], entry[4]) for entry in WRONG)}
    missed = 0
    for file, right, _, case, kind, mark in WRONG:
        hits = sum(1 for line in found[case, kind] if re.search(mark, line))
        missed += not hits
        print(f"{'found ' if hits else 'MISSED'} {file}: {right.strip()!r}, {hits} of {mark!r} in {case} {kind}")
    return missed


KINDS = {"pictures": pictures, "find": find, "flags": flags, "held": held, "cost": cost}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("rust", "blood", "game", "inputs", "stacks", "work"):
        parser.add_argument("--" + name, type=Path)
    parser.add_argument("--cases", default=",".join(CASES))
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--kept", action="store_true", help="take the Rust side's pictures of an earlier run")
    parser.add_argument("--wrong", action="store_true", help="PROGRAM holds the wrong values")
    parser.add_argument("--wrong-tree", type=Path)
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    if args.wrong_tree:
        return wrong_tree(args.wrong_tree)
    args.work.mkdir(parents=True, exist_ok=True)
    args.players = set()
    if args.wrong:
        sys.exit(wrong(args) > 0)
    failed = 0
    for kind in args.kinds or ["pictures", "find", "flags", "held"]:
        ran = 0
        for name in args.cases.split(","):
            # Without names there is no player's file for shaders to come from, and one look at the shaders is enough.
            if kind == "flags" and name not in ("plain", "mod") or kind in ("held", "cost") and name not in ("plain", "look", "withheld"):
                print(f"SKIP {name} {kind}: not applicable to case {name}", flush=True)
                continue
            ran += 1
            failed += KINDS[kind](Case(args, name))[0] > 0
        if ran == 0:
            print(f"FAIL {kind}: no requested case ({args.cases}) ran", flush=True)
            failed += 1
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
