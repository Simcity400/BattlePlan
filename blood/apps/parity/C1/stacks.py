"""Makes the installations that unit C1 mounts: the game's copy with and without the campaign's mod, and a small made-up
game whose mods are broken in the ways that installations are. usage: stacks.py WORK GAME MOD"""
import json
from pathlib import Path
import shutil
import struct
import sys
import zipfile

work, game, mod = Path(sys.argv[1]) / "stacks", Path(sys.argv[2]), Path(sys.argv[3])
shutil.rmtree(work, ignore_errors=True)


def put(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(text if isinstance(text, bytes) else text.encode())


def user(name, enabled=(), disabled=()):
    folder = work / name
    put(folder / "settings.txt", 'language="l_english"\nother={ 1 2 }\n')
    put(folder / "dlc_load.json", json.dumps({"disabled_dlcs": list(disabled), "enabled_mods": list(enabled), "more": 1}))
    return folder


def descriptor(folder, file, name, body):
    put(folder / "mod" / file, (f'name="{name}"\n' if name is not None else "") + body)


def archive(path, files, **how):
    path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(path, "w", **how) as out:
        for name, data in files:
            out.writestr(name, data)


user("vanilla")
campaign = user("campaign", ["mod/ugc_3747646769.mod"], ["dlc/dlc014_wallpaper/dlc014.dlc"])
descriptor(campaign, "ugc_3747646769.mod", "The campaign's mod", f'path="{mod.as_posix()}"\nremote_file_id="3747646769"\nversion="1"\n')

small = work / "game"
for path, text in {
    "common/ideas/a.txt": "ideas = { a = 1 }", "common/ideas/B.txt": "b", "common/ideas/deep/c.txt": "c", "common/ideas/readme.md": "no",
    "common/defines/00_defines.lua": "NDefines = {}", "events/x.txt": "event", "history/states/1-One.txt": "state", "map/default.map": "map",
    "map/terrain/colormap.dds": "dds", "interface/main.gui": "gui", "interface/Core.gfx": "gfx", "gfx/flags/GER.tga": "flag", "gfx/units/tank.dds": "outside",
    "gfx/units/tank.asset": "asset", "gfx/loadingscreens/load_1.dds": "never", "gfx/loadingscreens/screens.gfx": "never", "sound/s.asset": "sound", "sound/deep/T.ASSET": "sound",
    "common/units/equipment/plane.txt": "plane", "common/country_tags/00_tags.txt": "tags", "localisation/english/a_l_english.yml": "text", "music/m.asset": "music", "hoi4.exe": "exe", "launcher.txt": "x",
    "dlc/dlc002_two/dlc002.dlc": 'name="Two"\npath="dlc/dlc002_two/files"\nchecksum="abc"\n', "dlc/dlc002_two/files/common/ideas/B.txt": "b of two", "dlc/dlc002_two/files/gfx/flags/ger.tga": "flag of two",
    "dlc/dlc003_three/dlc003.dlc": 'name="Three"\narchive="dlc/dlc003_three/dlc003.zip"\ndependencies={ "Two" }\n',
    "dlc/dlc004_off/dlc004.dlc": 'name="Off"\npath="dlc/dlc004_off/files"\n', "dlc/dlc004_off/files/common/off.txt": "off",
    "integrated_dlc/dlc010_ten/dlc010.dlc": 'name="Ten"\n', "integrated_dlc/dlc010_ten/common/ideas/ten.txt": "ten", "integrated_dlc/dlc010_ten/interface/ten.gfx": "ten",
}.items():
    put(small / path, text)
archive(small / "dlc/dlc003_three/dlc003.zip", [("common/three.txt", "three " * 5000), ("gfx/interface/three.dds", b"\1\2\3"), ("empty/", ""), ("notes/readme.txt", "outside")], compression=zipfile.ZIP_DEFLATED)
archive(small / "tweakergui_assets.zip", [("interface/tweaker.gui", "tweaker")])

mods = work / "mods"
put(mods / "whole/common/ideas/a.txt", "a of the mod")
put(mods / "whole/common/ideas/new.txt", "new")
put(mods / "whole/Interface/main.gui", "gui of the mod")
put(mods / "whole/descriptor.mod", 'name="Whole"\n')
put(mods / "replacing/events/y.txt", "y")
put(mods / "replacing/common/ideas/only.txt", "only")
put(mods / "none/readme.txt", "nothing that counts")
archive(mods / "stored.zip", [("common/ideas/stored.txt", "stored"), ("events/z.txt", "z of the archive"), ("interface/s.gui", "s")])
archive(mods / "clash.zip", [("events/X.txt", "X of the archive")])
archive(mods / "packed.zip", [("common/packed.txt", "packed " * 9000), ("history/states/1-One.txt", "one of the archive")], compression=zipfile.ZIP_DEFLATED)
whole = (mods / "packed.zip").read_bytes()
put(mods / "cut.zip", whole[: len(whole) // 2])
put(mods / "noise.zip", b"not an archive at all" * 40)
put(mods / "comment.zip", whole + b"tail")
at = whole.index(b"PK\1\2")
put(mods / "twice.zip", b"")
archive(mods / "twice.zip", [("common/a.txt", "1"), ("common/A.txt", "2")])
archive(mods / "below.zip", [("common", "a file"), ("common/a.txt", "below it")])
damaged = bytearray(whole)
damaged[whole.index(b"PK\3\4") + 60] ^= 0xFF
put(mods / "damaged.zip", bytes(damaged))
locked = bytearray((mods / "stored.zip").read_bytes())
for mark, place in ((b"PK\3\4", 6), (b"PK\1\2", 8)):
    where = locked.index(mark)
    locked[where + place] |= 1
put(mods / "locked.zip", bytes(locked))


def path_of(name):
    return (mods / name).as_posix()


broken = user("broken", [
    "mod/whole.mod", "mod/replacing.mod", "mod/gone.mod", "mod/nowhere.mod", "mod/both.mod", "mod/neither.mod", "mod/syntax.mod", "mod/unnamed.mod", "mod/none.mod",
    "mod/sub/deep.mod", "other/whole.mod", "mod/whole.txt", "../mod/up.mod", "MOD/upper.mod", "mod/stored.mod", "mod/packed.mod", "mod/cut.mod", "mod/noise.mod", "mod/comment.mod",
    "mod/twice.mod", "mod/below.mod", "mod/damaged.mod", "mod/locked.mod", "mod/relative.mod", "mod/badid.mod", "mod/same1.mod", "mod/same2.mod", "mod/bytes.mod", "mod/blank.mod", "mod/letters.mod", "mod/hidden.mod"], ["dlc/dlc004_off/dlc004.dlc"])
descriptor(broken, "whole.mod", "Whole", f'path="{path_of("whole")}"\nversion="1.2"\n')
descriptor(broken, "replacing.mod", "Replacing", f'path="{path_of("replacing")}/"\nreplace_path="common/ideas"\nreplace_path="Events/"\n')
descriptor(broken, "nowhere.mod", "Nowhere", f'path="{path_of("nowhere")}"\n')
descriptor(broken, "both.mod", "Both", f'path="{path_of("whole")}"\narchive="{path_of("stored.zip")}"\n')
descriptor(broken, "neither.mod", "Neither", 'version="3"\n')
descriptor(broken, "syntax.mod", "Syntax", f'path="{path_of("whole")}"\ntags={{ \n')
descriptor(broken, "unnamed.mod", None, f'path="{path_of("none")}"\nversion={{ 1 }}\n')
descriptor(broken, "none.mod", "None", f'path="{path_of("none")}"\n')
descriptor(broken, "upper.mod", "Upper", f'path="{path_of("none")}"\n')
for name in ("stored", "packed", "cut", "noise", "comment", "twice", "below", "damaged", "locked"):
    descriptor(broken, f"{name}.mod", name.title(), f'archive="{path_of(name + ".zip")}"\n')
descriptor(broken, "relative.mod", "Relative", 'path="mod/relative"\n')
put(broken / "mod/relative/common/relative.txt", "relative")
descriptor(broken, "badid.mod", "Bad id", f'path="{path_of("none")}"\nremote_file_id="a/b"\n')
descriptor(broken, "same1.mod", "Same", f'path="{path_of("none")}"\nremote_file_id="0042"\n')
descriptor(broken, "same2.mod", "Same", f'path="{path_of("none")}"\nremote_file_id="42"\n')
descriptor(broken, "bytes.mod", "Bytes", "")
put(broken / "mod/bytes.mod", b'name="B\xffytes"\npath="' + path_of("none").encode() + b'"\n')
# Where Rust's text rules part from Blood's own: a blank outside ASCII, a sigma that ends a word, letters nobody sees.
descriptor(broken, "blank.mod", "Blank", f'path="{path_of("none")}"\nremote_file_id="\u00a0"\n')
descriptor(broken, "letters.mod", "Letters", 'path="mod/\u039f\u0394\u039f\u03a3"\n')
put(broken / "mod/\u03bf\u03b4\u03bf\u03c3/common/letters.txt", "letters")
descriptor(broken, "hidden.mod", "Hidden", f'path="{path_of("none")}/a\u0600b\u2066c\u00adn/../../x"\n')
put(broken / "common/loose.txt", "the player's own")

clash = user("clash", ["mod/clash.mod"])
descriptor(clash, "clash.mod", "Clash", f'archive="{path_of("clash.zip")}"\n')

ordered = user("ordered", [f"mod/{name}.mod" for name in ("a", "b", "c", "d", "e", "f", "g")])
for name, needs in {"a": '"C"', "b": "", "c": '"D"', "d": "", "e": '"F" "Unknown"', "f": '"E"', "g": '"A" "B"'}.items():
    put(mods / f"order_{name}/common/ideas/{name}.txt", name)
    put(mods / f"order_{name}/common/shared.txt", name)
    descriptor(ordered, f"{name}.mod", name.upper(), f'path="{path_of("order_" + name)}"\n' + (f"dependencies={{ {needs} }}\n" if needs else ""))
list_text = "".join(f"{which}\t{folder}\t{'7' if which == game else '1'}\n" for which, folder in ((game, work / "vanilla"), (game, campaign), (small, work / "vanilla"), (small, broken), (small, clash), (small, ordered)))
(work.parent / "stacks.list").write_text(list_text.replace("\\", "/"), encoding="utf-8")
requests = [
    "common/ideas/a.txt", "COMMON/Ideas/A.TXT", "common//ideas/a.txt", "/common/ideas/a.txt", "common/ideas/a.txt/", "common\\ideas\\a.txt", "common/./ideas/a.txt", "common/ideas/../ideas/a.txt", "common/ideas/a.txt.", "common/ideas/a.txt ",
    "common/ideas", "common/ideas/", "", ".", "..", "common/ideas/none.txt", "common/ideas/B.txt", "common/ideas/b.txt", "common/ideas/readme.md", "common/ideas/deep/c.txt", "common/ideas/new.txt", "common/ideas/only.txt",
    "common/ideas/stored.txt", "common/Ideas/Stored.txt", "events/x.txt", "events/X.txt", "events/y.txt", "events/z.txt", "interface/main.gui", "Interface/main.gui", "interface/core.gfx", "interface/tweaker.gui", "INTERFACE/Tweaker.gui", "gfx/flags/GER.tga", "gfx/flags/ger.tga",
    "gfx/units/tank.dds", "GFX/units/Tank.dds", "gfx/units/tank.asset", "gfx/loadingscreens/load_1.dds", "sound/s.asset", "sound/deep/t.asset", "music/m.asset", "launcher.txt", "hoi4.exe", "common/three.txt", "common/Three.txt", "gfx/interface/three.dds",
    "notes/readme.txt", "empty", "empty/", "common/packed.txt", "history/states/1-One.txt", "common/off.txt", "common/relative.txt", "common/loose.txt", "common/shared.txt", "common/ideas/ten.txt", "interface/ten.gfx", "map/terrain/colormap.dds", "map/default.map",
    "map/provinces.bmp", "common/defines/00_defines.lua", "gfx/flags/ENG.tga", "gfx/flags/medium/GER.tga", "common/ideas/a.txt:stream", "common/ideas/a.txt$word", "common/ideas/stored.txt$word", "common/units/equipment/plane.txt", "common/units/equipment/deep/new.txt", "common/country_tags/01_look.txt", "common/units/names.txt", "C:/x", "common/ideas/ä.txt",
]
(work.parent / "requests.list").write_text("".join(x + "\n" for x in requests), encoding="utf-8", newline="\n")

# A recorded stack: pack, game folder, user folder, what differs, and every how manyth file is read.
packs = work.parent
rows = [("pack-0.bin", game, campaign, "exact", 5), ("pack-0.bin", "", "", "exact", 40), ("pack-0.bin", small, work / "vanilla", "unproven", 40), ("pack-0.bin", small, broken, "order", 40), ("pack-1.bin", game, "L:/battleplan-blood/stacks/uk", "exact", 9),
        ("pack-1.bin", small, broken, "exact", 1), ("pack-1.bin", "", "", "none", 9)]
rows += [(f"pack-made-{at}.bin", folder, who, how, 1) for at in range(50) for folder, who, how in [(small, ordered, ["exact", "build", "none", "dlc", "mods", "absent", "unproven", "order", "short"][at % 9])]]
(packs / "recorded.list").write_text("".join("\t".join(str(x).replace("\\", "/") for x in (packs / name, *rest)) + "\n" for name, *rest in rows), encoding="utf-8", newline="\n")

# Define scripts: the game's, the mod's, and made ones with every kind of value a define can and can't have.
import re

scripts = work / "defines"
put(scripts / "odd.lua", """NDefines = { NGame = { WHOLE = 7, PART = 1.5, YES = true, TEXT = "a\\nb", LIST = { 1, 2, 3.25 }, LISTS = { { 1, 2 }, { 3 } }, WORDS = { "x", "y" }, MIXED = { 1, "x" }, HUGE = 1e300, NAN = 0/0, LOW = -9223372036854775808, F = print, BYTES = "\\255", KEYED = { b = 1, a = 2, [10] = 3 } },
NGraphics = { A = 1, B = "text", ONLY_HERE = 4, LIST = { 5, 6 } }, NInterface = { X = 1 }, NMapMode = 3 }
setmetatable(NDefines.NGame, { __index = { THROUGH = 11 } })""")
put(scripts / "changes.lua", """NDefines.NGraphics.A = "now a text"
NDefines.NGraphics.NEW = 9
NDefines.NGraphics.ONLY_HERE = nil
NDefines.NGraphics[2] = 5
NDefines.NInterface = nil
NDefines.NMapIcons = { NEW = { 1, 2 } }
NDefines.NGame.PART = NDefines.NGame.PART * 2""")
put(scripts / "broken.lua", "NDefines = { NGame = { A = 1 }")
put(scripts / "fails.lua", "NDefines.NNothing.X = 1")
put(scripts / "endless.lua", "NDefines = {} while true do end")
put(scripts / "hides.lua", "NDefines = {} pcall(function() while true do end end)")
put(scripts / "none.lua", "x = 1")
put(scripts / "function.lua", "NDefines = { NGraphics = { F = function() end } }")
put(scripts / "graphics.lua", "NDefines.NGraphics.F = 1")
vanilla = sorted((game / "common/defines").glob("*.lua"))
of_mod = sorted((mod / "common/defines").glob("*.lua"))
groups = [vanilla, vanilla + of_mod, [scripts / "odd.lua"], [scripts / "odd.lua", scripts / "changes.lua"], *([scripts / f"{name}.lua"] for name in ("broken", "fails", "endless", "hides", "none", "function"))]
(packs / "defines.list").write_text("".join("\t".join(str(x).replace("\\", "/") for x in group) + "\n" for group in groups), encoding="utf-8", newline="\n")
names = []
for path in [*vanilla, *of_mod, *scripts.glob("*.lua")]:
    section = "NGame"
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        if found := re.match(r"\s*(N[A-Za-z]+)\s*=\s*\{", line): section = found.group(1)
        names += [(section, name) for name in re.findall(r"\b([A-Z][A-Z0-9_]+)\s*=", line)]
        names += re.findall(r"NDefines\.(\w+)\.(\w+)", line)
names += [("NGame", "THROUGH"), ("NGraphics", "B"), ("NGraphics", "2"), ("NNothing", "X"), ("NInterface", "X"), ("NMapIcons", "NEW"), ("NMapMode", "X")]
(packs / "defines.list.names").write_text("".join(f"{a}\t{b}\n" for a, b in dict.fromkeys(names)), encoding="utf-8", newline="\n")

# Visual mods: a stack, the user folder whose mods are offered, the selections, and the recorded mods by id and name.
put(mods / "look/interface/main.gui", "gui of the look")
put(mods / "look/gfx/flags/ger.tga", "flag of the look")
put(mods / "look/gfx/units/tank.dds", "tank of the look")
put(mods / "look/common/ideas/a.txt", "a visual mod shows no ideas")
put(mods / "look/common/defines/look.lua", "NDefines.NGraphics.X = 1")
put(mods / "look/events/x.txt", "nor events")
put(mods / "look/common/units/equipment/Plane.txt", "plane of the look")
put(mods / "look/common/units/equipment/deep/new.txt", "new plane of the look")
put(mods / "look/common/country_tags/01_look.txt", "tags of the look")
put(mods / "look/common/units/names.txt", "a name that no visual mod shows")
put(mods / "map/map/provinces.bmp", "another map")
put(mods / "map/gfx/flags/ENG.tga", "flag of the map mod")
put(small / "map/provinces.bmp", "the map")
archive(mods / "look.zip", [("interface/main.gui", "gui of the archive"), ("Interface/Tweaker.gui", "tweaker of the archive"), ("gfx/flags/GER.tga", "flag of the archive"), ("map/provinces.bmp", "the map"), ("common/units/equipment/plane.txt", "plane of the archive")])
looks = user("looks")
descriptor(looks, "look.mod", "Look", f'path="{path_of("look")}"\n')
descriptor(looks, "zip.mod", "Zip", f'archive="{path_of("look.zip")}"\nreplace_path="gfx/flags"\nreplace_path="common/ideas"\ndependencies={{ "Look" }}\n')
descriptor(looks, "map.mod", "Map", f'path="{path_of("map")}"\n')
descriptor(looks, "twin.mod", "Look", f'path="{path_of("whole")}"\n')
descriptor(looks, "same.mod", "Same folder", f'path="{path_of("look")}"\n')
descriptor(looks, "loop.mod", "Loop", f'path="{path_of("none")}"\ndependencies={{ "Loop" }}\n')
descriptor(looks, "nowhere.mod", "Nowhere", f'path="{path_of("nowhere")}"\n')
descriptor(looks, "bad.mod", "Bad", "tags={ ")
descriptor(looks, "empty.mod", None, f'path="{path_of("replacing")}"\n')
descriptor(looks, "sigma1.mod", "\u03bf\u03b4\u03bf\u03c3", f'path="{path_of("none")}"\n')
descriptor(looks, "sigma2.mod", "\u039f\u0394\u039f\u03a3", f'path="{path_of("order_a")}"\n')
descriptor(looks, "dot1.mod", "ix", f'path="{path_of("order_b")}"\n')
descriptor(looks, "dot2.mod", "\u0130a", f'path="{path_of("order_c")}"\n')
looked = ["mod/look.mod", "mod/zip.mod", "mod/zip.mod,mod/look.mod", "mod/look.mod,mod/zip.mod,mod/map.mod,mod/gone.mod,mod/nowhere.mod,mod/bad.mod,mod/loop.mod,mod/same.mod", "mod/look.mod,mod/twin.mod", "mod/empty.mod", ""]
rows = [(small, work / "vanilla", looks, ";".join(looked), ""), (small, ordered, looks, ";".join(looked[:4]), "9=Look,zip.mod=Zip"), (small, ordered, ordered, "mod/a.mod;mod/b.mod,mod/g.mod", ""), (small, work / "vanilla", broken, "mod/whole.mod,mod/replacing.mod,mod/stored.mod,mod/cut.mod,mod/twice.mod,mod/locked.mod", "")]
(packs / "visual.list").write_text("".join("\t".join(str(x).replace("\\", "/") for x in row) + "\n" for row in rows), encoding="utf-8", newline="\n")
