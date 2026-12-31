"""Compares unit M12 with the Rust app's own code.

usage: compare.py --rust RUST --blood OURS --game GAME --stacks STACKS --work WORK [--raw] [STACK:]KIND[:PART] ..

RUST is the folder that reference.py fills, OURS our program with wgpu_native.dll beside it, STACKS holds the user folders vanilla and
modded, WORK is a folder of our own. The stacks below are made there. For each case the Rust program writes what it had and what it made of
it, ours reads that file and writes the same lines; a Rust answer that is there is taken again. KIND is one of reference/main.rs:
made, quads, info, texts, flags, moves, sight, views, late, opened, pictures. PART is AT/OF for quads, info and pictures. pictures and opened need
a graphics card, so run them under a card ticket (WGPU_ADAPTER_NAME picks the card), and --raw keeps the pixels of both. load, drag and lost are
ours alone, over the pictures of the part: nothing in them may be WRONG.

torn   a mod of the recording with broken art: pictures cut off, empty, or no pictures, fonts without files or pages, sprites of every kind
       whose files are not there, flags of another size
look   the same mod only shown over the recording: the recording's own art takes the place of what is broken, and because its font for names has
       no letters the map takes the whole interface from the recording
shader the same with whole fonts and with broken shader files: one that is no script, one without techniques, one that lacks a technique, one
       whose code does not compile. The recording's own take their place, and a case that says so of none compares nothing and counts as a
       difference
skin   the same with whole fonts, so that the map shows its interface; read as the map does it, without a registry of the recording beside it
arrow  as skin, and the file of the arrows is no script
"""
from collections import Counter
import argparse
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys

BROKEN = {
    "gfx/interface/console_win_bg.dds": 100, "gfx/interface/button_type_1.dds": 0, "gfx/interface/naval_combat_result.dds": 300, "gfx/interface/mapicons/mapicon_land_combat.dds": 128,
    "gfx/interface/generic_box_smallest.dds": b"this is no picture\n", "gfx/interface/small_tiles_dialog.dds": 1000, "gfx/interface/navalcombat/bar_progress_win_157x14.dds": 60,
    "gfx/interface/military_raids/map_icons/raid_target_icon_generic.dds": b"DDS " + bytes(200), "gfx/interface/mapicons/mapicon_building_airbase.dds": 4,
    "gfx/fonts/hoi_18mbs.fnt": 700, "gfx/fonts/hoi_20b.dds": 90, "gfx/fonts/hoi_20b_cryllic.fnt": 0, "gfx/fonts/hoi_mapfont4.fnt": b"info face=\"x\"\n",
    "gfx/flags/small/GER.tga": 100, "gfx/flags/small/FRA.tga": 0, "gfx/flags/small/SOV_communism.tga": b"no flag",
}
SPRITES = r"""
spriteTypes = {
	spriteType = { name = "GFX_m12_missing" texturefile = "gfx/interface/m12_none.dds" noOfFrames = 3 }
	spriteType = { name = "GFX_m12_bare" }
	spriteType = { name = "GFX_m12_no_extension" texturefile = "gfx/interface/m12_none" }
	spriteType = { name = "GFX_m12_no_effect" texturefile = "gfx/interface/small_tiles_dialog.dds" effectFile = "gfx/FX/m12_none.lua" }
	spriteType = { name = "GFX_m12_frames" texturefile = "gfx/interface/button_123x34.dds" noOfFrames = 0 transparencecheck = yes }
	spriteType = { name = "GFX_m12_masked" texturefile = "gfx/interface/button_123x34.dds" masking_texture = "gfx/interface/m12_none.dds" }
	spriteType = { name = "GFX_m12_animated" texturefile = "gfx/interface/button_123x34.dds" animation = { animationmaskfile = "gfx/interface/m12_none.dds" animationtexturefile = "gfx/interface/button_123x34.dds" animationrotation = 90.0 animationlooping = yes animationtime = 1.0 animationdelay = 0 animationblendmode = "add" animationtype = "scrolling" animationrotationoffset = { x = 0.0 y = 0.0 } animationtexturescale = { x = 1.0 y = 2.0 } } legacy_lazy_load = no }
	frameAnimatedSpriteType = { name = "GFX_m12_frame_animated" texturefile = "gfx/interface/m12_none.dds" noOfFrames = 4 animation_rate_fps = 8 looping = yes play_on_show = yes pause_on_loop = 1.0 }
	corneredTileSpriteType = { name = "GFX_m12_cornered" size = { x = 90 y = 40 } texturefile = "gfx/interface/m12_none.dds" borderSize = { x = 8 y = 8 } }
	progressbartype = { name = "GFX_m12_progress" color = { 1.0 0.5 0.2 } colortwo = { 0.1 0.2 0.3 } textureFile1 = "gfx/interface/m12_none.dds" textureFile2 = "gfx/interface/button_123x34.dds" size = { x = 80 y = 12 } effectFile = "gfx/FX/progress.lua" }
	circularProgressBarType = { name = "GFX_m12_circular" textureFile1 = "gfx/interface/button_123x34.dds" textureFile2 = "gfx/interface/m12_none.dds" size = 60 rotation = 30 amount = 40 }
	maskedShieldType = { name = "GFX_m12_shield" textureFile1 = "gfx/interface/button_123x34.dds" textureFile2 = "gfx/interface/m12_none.dds" effectFile = "gfx/FX/maskedflag.lua" }
	textSpriteType = { name = "GFX_m12_text" texturefile = "gfx/interface/m12_none.dds" noOfFrames = 2 effectFile = "gfx/FX/buttonstate.lua" }
	PieChartType = { name = "GFX_m12_pie" size = 40 }
	LineChartType = { name = "GFX_m12_line" size = { x = 40 y = 30 } linewidth = 2 }
}
bitmapfonts = {
	bitmapfont = { name = "m12_no_file" path = "gfx/fonts/m12_none" color = 0xffffffff }
	bitmapfont = { name = "m12_two" fontfiles = { "gfx/fonts/garamond_12" "gfx/fonts/m12_none" } color = 0xff336699 }
}
"""
SHADERS = {
    "gfx/FX/maskedflag.shader": lambda text: b"technique { this is no shader",
    "gfx/FX/buttonstate_onlydisable.shader": lambda text: b"Includes = { }\n",
    "gfx/FX/buttonstate.shader": lambda text: changed(rb"\bEffect\s+Disable\b", b"Effect Disabled_is_gone", text),
    "gfx/FX/progress.shader": lambda text: changed(rb"(float4\s+main\s*\([^{]*\{)", rb"\1 nobody_has_declared_this = 1;", text),
}


def changed(what, into, text):
    out, many = re.subn(what, into, text)
    assert many, f"the game's file no longer holds {what}"
    return out


def put(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


MADE = ("torn", "look", "shader", "skin", "arrow")
SHOWN = MADE[1:]
WINDOW = b"guiTypes = { containerWindowType = { name = m12_window size = { width = 90 height = 40 } iconType = { name = one spriteType = GFX_m12_frames } } }\n"


def broken_stacks(work, stacks, game):
    for name in MADE:
        user = work / "stacks" / name
        if user.exists():
            continue
        enabled = name not in SHOWN
        mod = user / "mod/m12"
        for path, how in BROKEN.items():
            if name in ("shader", "skin", "arrow") and path.startswith("gfx/fonts/"):
                continue
            put(mod / path, how if isinstance(how, bytes) else (game / path).read_bytes()[:how])
        put(mod / "interface/m12.gfx", SPRITES.encode())
        if not enabled:
            put(mod / "interface/m12.gui", WINDOW)
        if name == "arrow":
            put(mod / "gfx/maparrows/maparrows.txt", b"arrowText = { font = \"hoi_20b\" } }\n")
        if name == "shader":
            for path, change in SHADERS.items():
                put(mod / path, change((game / path).read_bytes()))
        shutil.copytree(stacks / "vanilla", user, copy_function=shutil.copyfile, dirs_exist_ok=True)
        (user / "mod/m12.mod").write_text('name="m12"\npath="mod/m12"\nsupported_version="1.*"\n', encoding="utf-8")
        mods = '"mod/m12.mod"' if enabled else ""
        (user / "dlc_load.json").write_text(f'{{"enabled_mods":[{mods}],"disabled_dlcs":[]}}', encoding="utf-8")


ALONE = ("load", "drag", "lost")
SETS = ("missing ", "note ", "warning ")
NOTED = ("fallback ", "unshown ")


def lines(path):
    with open(path, encoding="utf-8", errors="replace") as file:
        return [line.rstrip("\n") for line in file if line.strip("\n")]


def named(own, what):
    """What a kind of lines names, whatever its order: the Rust program loads in groups and tells each group's."""
    held = [line for line in own if line.startswith(what)]
    return {name for line in held for name in line.split(":%20")[-1].rstrip(".").split(",%20")} if what == "note " and all("%20are%20outside" in line for line in held) else set(held)


def rests(x, y):
    """Whether two draws differ only in the clock of a shader that has come to rest: an equal write that costs ours nothing starts Rust's anew."""
    u, v = x.split(" "), y.split(" ")
    return u[0] == "quad" and len(u) == len(v) > 62 and [at for at in range(len(u)) if u[at] != v[at]] == [62]


def undrawn(x, y):
    """The first line with the place of the second one's rectangle, for a sprite of a window that is drawn with a shader of the game: by its
    corners and constants, never by that rectangle. A window that was moved has moved it along, one that was painted anew has not. For the
    same reason a corner at zero may have either sign."""
    u, v = x.split(" "), y.split(" ")
    if u[0] != "quad" or v[0] != "quad" or "e" not in u or "e" not in v:
        return x
    u[2:4] = v[2:4]
    for at in range(u.index("e") + 1, min(u.index("e") + 9, len(u), len(v))):
        if {u[at], v[at]} == {"00000000", "80000000"}:
            u[at] = v[at]
    return " ".join(u)


FAR = 32768


def real(word):
    return struct.unpack(">f", bytes.fromhex(word))[0]


def came_back(x, y, was):
    """Whether a sprite that stood so far away that its place lost its last bits there differs by no more than those: the Rust app adds each
    step to the place that it has, ours the whole way to the place where it was painted."""
    u, v = x.split(" "), y.split(" ")
    if was < FAR or len(u) != len(v):
        return False
    apart = [(p, q) for p, q in zip(u, v) if p != q]
    return all(len(p) == len(q) == 8 for p, q in apart) and all(abs(real(p) - real(q)) <= 1 / 64 for p, q in apart)


def number(word):
    return struct.unpack(">f", bytes.fromhex(word))[0]


def same_ray(x, y):
    """Whether a line of sight says the same. Of one above the ground ours tells only that it is, by any number that isn't negative; and from an eye above all ground it adds up the
    way in other steps, which moves how visible the icon is by less than a fortieth of a screen's smallest step."""
    u, v = x.split(" "), y.split(" ")
    if u[0] != "ray" or u[:-2] != v[:-2]:
        return False
    high, own = number(u[-2]), number(v[-2])
    return (u[-2] == v[-2] or (high >= 0 and own >= 0)) and abs(number(u[-1]) - number(v[-1])) < 0.0001


def compare(theirs, ours, sets, most=6):
    """How many lines differ. Of a picture its pixels and what was told are lines too. The place of a letter on a page without a size is
    no number, whichever sign that has."""
    a, b, differ = *([line.replace("0000c0ff", "0000c07f") for line in lines(own)] for own in (theirs, ours)), 0
    if len(a) == len(b):
        near = [at for at in range(len(a)) if a[at] != b[at] and same_ray(a[at], b[at])]
        for at in near:
            b[at] = a[at]
        if near:
            print(f"  {len(near)} lines of sight say the same in another number")
    if sets:
        for what in SETS:
            x, y = named(a, what), named(b, what)
            if x != y:
                differ += len(x ^ y)
                print("  other", what, len(x), len(y), sorted(x ^ y)[:3])
        a, b = ([line for line in own if not line.startswith(SETS)] for own in (a, b))
    noted = sum(line.startswith(NOTED) for line in b)
    b = [line for line in b if not line.startswith(NOTED)]
    told = [Counter(line for line in own if line.startswith("told ")) for own in (a, b)]
    if told[0] != told[1]:
        differ += sum(((told[0] - told[1]) + (told[1] - told[0])).values())
        print("  other told", list((told[0] - told[1]))[:2], list((told[1] - told[0]))[:2])
    a, b = ([line for line in own if not line.startswith("told ")] for own in (a, b))
    rested, padded, versions, written, clock, now = 0, True, {}, {}, "", ""
    farthest, was, back, place = None, 0, 0, 0
    unmoved = 0
    for x, y in zip(a, b):
        u = x.split(" ")
        if u[0] == "pool":
            padded, versions, written = u[2] == "1", {}, {}
        elif u[0] == "frame":
            clock = u[1]
        elif u[0] == "owner":
            if not padded or versions.get(u[1]) != u[5]:
                written[u[1]] = clock
            versions[u[1]] = u[5]
        elif u[0] == "shown":
            now = u[1]
        elif u[0] == "scene":
            farthest, place = {}, 0
        elif u[0] in ("moved", "presented", "refused"):
            place = 0
        elif u[0] == "quad" and farthest is not None:
            place, was = place + 1, farthest.get(place + 1, 0)
            farthest[place] = max(was, abs(real(u[2])), abs(real(u[3])))
        if now and x != y and undrawn(x, y) != x:
            x, unmoved = undrawn(x, y), unmoved + 1
        if x != y and rests(x, y) and u[62] == written.get(now):
            rested += 1
        elif x != y and u[0] == "quad" and farthest is not None and came_back(x, y, was):
            back += 1
        elif x != y:
            differ += 1
            if differ <= most:
                u, v = x.split(" "), y.split(" ")
                at = next((at for at, (p, q) in enumerate(zip(u, v)) if p != q), min(len(u), len(v)))
                print(f"  {u[0]} at {at}: {' '.join(u[max(0, at - 2):at + 4])[:200]} | {' '.join(v[max(0, at - 2):at + 4])[:200]}")
    differ += abs(len(a) - len(b))
    kinds = Counter(line.split(" ")[0] for line in a)
    print(f"  {len(a)} and {len(b)} lines, {differ} differ; {dict(kinds.most_common(7))}{f', {noted} noted' if noted else ''}{f', {rested} clocks of shaders at rest' if rested else ''}{f', {back} sprites back from far away' if back else ''}{f', {unmoved} rectangles nobody draws' if unmoved else ''}")
    return differ


def judged(stack, kind, rust, ours):
    """How much of a case is not as it must be, once both programs have written their answers."""
    made, missed = lines(ours), 0
    if stack == "shader":
        given_up = sorted({line.split("%20")[1] for line in made if line.startswith("fallback shader%20")})
        print(f"  shader files of the mod that the recording's own stand in for: {', '.join(given_up) or 'WRONG, none'}")
        missed += not given_up
    if kind in (*ALONE, "opened"):
        wrong = [line for line in made if "WRONG" in line or line.startswith("refused ")]
        missed += len(wrong)
        print(f"  {len(made)} lines of ours, {len(wrong)} wrong", *wrong[:4], sep="\n  ")
        if kind != "opened":
            return missed
        ours.write_text("\n".join(line for line in made if line.startswith("opened ")) + "\n", encoding="utf-8")
    return missed + compare(rust, ours, kind == "info")


def main():
    asked = argparse.ArgumentParser(usage=__doc__)
    for name in ("rust", "blood", "game", "stacks", "work"):
        asked.add_argument("--" + name, type=lambda text: Path(text).absolute(), required=True)
    asked.add_argument("--raw", action="store_true")
    asked.add_argument("cases", nargs="+")
    told = asked.parse_args()
    told.work.mkdir(parents=True, exist_ok=True)
    broken_stacks(told.work, told.stacks, told.game)
    missed, counted = 0, 0
    for case in told.cases:
        words = case.split(":")
        stack = words.pop(0) if (told.stacks / words[0]).exists() or words[0] in MADE else "vanilla"
        kind, part = words[0], words[1] if len(words) > 1 else ""
        user = (told.work / "stacks" if stack in MADE else told.stacks) / stack
        stem = "-".join(filter(None, (stack, kind, part.replace("/", "-of-"))))
        env = dict(os.environ, LOCALAPPDATA=str(told.work / "env"), APPDATA=str(told.work / "env"), BATTLEPLAN_CACHE=str(told.work / "env"))
        for name in ("M12_VISUAL", "M12_ALONE"):
            env.pop(name, None)
        if stack in SHOWN:
            env["M12_VISUAL"] = "mod/m12.mod"
        if stack in ("skin", "arrow"):
            env["M12_ALONE"] = "1"
        raw = {side: told.work / f"raw-{side}" for side in ("rust", "blood")}
        for folder in (told.work / "env", *raw.values()):
            folder.mkdir(exist_ok=True)
        rust, ours = told.work / f"{stem}.rust", told.work / f"{stem}.blood"
        if kind in ALONE:
            rust = told.work / f"{stem.replace(kind, 'pictures')}.rust"
        elif not rust.exists():
            tail = [part] if part else []
            if told.raw and kind == "pictures":
                tail.append(str(raw["rust"]))
            half = rust.with_suffix(".half")
            done = subprocess.run([str(told.rust / "m12.exe"), kind, str(told.game), str(user), str(told.work / f"cache-rust-{stack}"), str(half), *tail], cwd=told.rust, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
            if done.returncode:
                sys.exit(f"{case}: the Rust program ended with {done.returncode}: {done.stderr[-600:]}")
            if refused := [line for line in lines(half) if line.startswith("refused ") and " " in line[8:]]:
                sys.exit(f"{case}: the Rust program refuses: {refused[0]}")
            half.rename(rust)
        tail = [str(raw["blood"])] if told.raw and kind == "pictures" else []
        done = subprocess.run([str(told.blood), {"made": "quads", "opened": "load"}.get(kind, kind), str(told.game), str(user), str(told.work / f"cache-blood-{stack}"), str(ours), str(rust), *tail], cwd=told.work, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
        print(case, flush=True)
        if done.returncode:
            print(f"  ours ended with {done.returncode}: {done.stderr[-600:]}")
            missed += 1
            continue
        missed += judged(stack, kind, rust, ours)
        counted += 0 if kind in ALONE else len(lines(rust))
    print(f"{counted} lines in {len(told.cases)} cases, {missed} differ")
    return 1 if missed else 0


if __name__ == "__main__":
    sys.exit(main())
