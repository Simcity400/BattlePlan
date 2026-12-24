"""Makes the inputs of the kinds extra, changes, helpers and places, after stacks.py: a Steam library, mods that hold links, recordings
looked for in other installations, and the steps by which files change under a mount. usage: more.py WORK GAME ORACLE"""
import _winapi
import json
import os
from pathlib import Path
import random
import shutil
import subprocess
import sys
import zipfile

WORK, GAME, ORACLE = Path(sys.argv[1]).resolve(), Path(sys.argv[2]), Path(sys.argv[3]).resolve()
STACKS = WORK / "stacks"
SMALL, MODS = STACKS / "game", STACKS / "mods"


def put(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(text if isinstance(text, bytes) else text.encode())


def user(folder, enabled=()):
    put(folder / "settings.txt", 'language="l_english"\n')
    put(folder / "dlc_load.json", json.dumps({"disabled_dlcs": [], "enabled_mods": list(enabled)}))
    (folder / "mod").mkdir(exist_ok=True)
    return folder


def descriptor(folder, file, name, body):
    put(folder / "mod" / file, f'name="{name}"\n' + body)


def zipped(path, files):
    path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(path, "w") as out:
        for name, data, link in files:
            info = zipfile.ZipInfo(name)
            if link:
                info.create_system, info.external_attr = 3, 0o120777 << 16
            out.writestr(info, data)


def forget(folder):
    for path, folders, _ in os.walk(folder):
        for name in list(folders):
            at = Path(path, name)
            if os.lstat(at).st_reparse_tag:
                os.rmdir(at)
                folders.remove(name)
    shutil.rmtree(folder, ignore_errors=True)


def row(*cells):
    return "\t".join(cell.as_posix() if isinstance(cell, Path) else str(cell) for cell in cells)


def write(name, rows):
    (WORK / name).write_text("".join(line + "\n" for line in rows), encoding="utf-8", newline="\n")


linked, linkmods, library = STACKS / "linked", STACKS / "linkmods", STACKS / "library"
for folder in (linkmods, linked, library):
    forget(folder)

put(linked / "gfx/flags/GER.tga", "flag behind a junction")
put(linked / "gfx/units/tank.dds", "tank behind a junction")
put(linked / "flags/GER.tga", "deep flag behind a junction")
put(linked / "sound/far.asset", "sound behind a junction")
put(linkmods / "top/interface/main.gui", "gui of top")
_winapi.CreateJunction(str(linked / "gfx"), str(linkmods / "top/gfx"))
_winapi.CreateJunction(str(linked / "sound"), str(linkmods / "top/sound"))
put(linkmods / "deep/interface/main.gui", "gui of deep")
put(linkmods / "deep/gfx/units/tank.dds", "tank of deep")
_winapi.CreateJunction(str(linked / "flags"), str(linkmods / "deep/gfx/flags"))
put(linkmods / "loop/gfx/units/tank.dds", "tank of loop")
_winapi.CreateJunction(str(linkmods / "loop/gfx"), str(linkmods / "loop/gfx/units/again"))
put(linkmods / "above/gfx/units/tank.dds", "tank of above")
_winapi.CreateJunction(str(linkmods / "above"), str(linkmods / "above/gfx/units/again"))
put(linkmods / "gone/gfx/units/tank.dds", "tank of gone")
(linked / "soon gone").mkdir()
_winapi.CreateJunction(str(linked / "soon gone"), str(linkmods / "gone/gfx/flags"))
(linked / "soon gone").rmdir()
put(linkmods / "dangling/interface/main.gui", "gui of dangling")
(linked / "soon gone").mkdir()
_winapi.CreateJunction(str(linked / "soon gone"), str(linkmods / "dangling/gfx"))
(linked / "soon gone").rmdir()
zipped(linkmods / "link.zip", [("gfx/flags/GER.tga", "flag of the archive", False), ("interface/main.gui", "gfx/flags/GER.tga", True), ("gfx/units/tank.dds", "gfx/flags/GER.tga", True), ("map/default.map", "a map", False)])
symbolic = []
try:
    put(linkmods / "symbolic/gfx/units/tank.dds", "tank of symbolic")
    os.symlink(linked / "gfx/flags/GER.tga", linkmods / "symbolic/gfx/units/other.dds")
    put(linkmods / "folder/gfx/units/tank.dds", "tank of folder")
    os.symlink(linked / "flags", linkmods / "folder/gfx/flags", target_is_directory=True)
    put(linkmods / "root/interface/main.gui", "gui of root")
    os.symlink(linked / "gfx", linkmods / "root/gfx", target_is_directory=True)
    symbolic = ["symbolic", "folder", "root"]
except OSError as error:
    print("no symbolic links here:", error)
names = ["top", "deep", "loop", "above", "gone", "dangling", *symbolic]
links, own = user(STACKS / "links"), user(STACKS / "ownlinks", [f"mod/{name}.mod" for name in [*names, "link"]])
alone = user(STACKS / "alone", ["mod/top.mod"])
for folder in (links, own, alone):
    for name in names:
        descriptor(folder, f"{name}.mod", name.title(), f'path="{(linkmods / name).as_posix()}"\n')
    descriptor(folder, "link.mod", "Link", f'archive="{(linkmods / "link.zip").as_posix()}"\n')

game = library / "steamapps/common/Hearts of Iron IV"
shutil.copytree(SMALL, game)
shop = library / "steamapps/workshop/content/394360"
put(shop / "111/descriptor.mod", 'name="One eleven"\nremote_file_id="111"\nversion="3"\n')
put(shop / "111/interface/main.gui", "gui of 111")
put(shop / "111/common/ideas/a.txt", "a of 111")
put(shop / "222/descriptor.mod", 'name="Wrong claim"\nremote_file_id="999"\n')
put(shop / "222/interface/main.gui", "gui of 222")
put(shop / "333/interface/main.gui", "no descriptor")
put(shop / "444/Descriptor.mod", 'name="Zipped"\nremote_file_id="0444"\narchive="C:/elsewhere/444.zip"\n')
zipped(shop / "444/444.zip", [("interface/main.gui", "gui of 444", False)])
put(shop / "555/descriptor.mod", 'name="Lost archive"\narchive="none.zip"\n')
put(shop / "666/descriptor.mod", 'name="Broken" tags={ \n')
put(shop / "loose.txt", "a file among the items")
_winapi.CreateJunction(str(shop / "111"), str(shop / "777"))
steam = user(STACKS / "steam", ["mod/ugc_111.mod", "mod/copy.mod", "mod/ugc_222.mod", "mod/lost.mod"])
descriptor(steam, "ugc_111.mod", "One eleven", f'path="{(shop / "111").as_posix()}"\nremote_file_id="111"\n')
descriptor(steam, "copy.mod", "A copy", f'path="{(MODS / "look").as_posix()}"\nremote_file_id="0111"\n')
descriptor(steam, "ugc_222.mod", "Two", f'path="{(shop / "222").as_posix()}"\nremote_file_id="222"\n')
descriptor(steam, "lost.mod", "Lost", f'path="{(shop / "888").as_posix()}"\nremote_file_id="888"\n')
descriptor(steam, "wrong.mod", "Wrong", f'path="{(shop / "222").as_posix()}"\nremote_file_id="111"\n')
if len(str(library).replace("library", "LIBRAR~1")) and (short := subprocess.run(["cmd", "/c", "for", "%I", "in", f'("{game}")', "do", "@echo", "%~sI"], capture_output=True, text=True).stdout.strip()):
    print("short name of the game's folder:", short)

changed = STACKS / "changedgame"
shutil.rmtree(changed, ignore_errors=True)
shutil.copytree(SMALL, changed)
put(changed / "common/ideas/a.txt", "ideas = { a = 2 }")
put(changed / "dlc/dlc002_two/files/common/ideas/B.txt", "b of two, later")
put(changed / "hoi4.exe", "exe two")
lacking = STACKS / "lackinggame"
shutil.rmtree(lacking, ignore_errors=True)
shutil.copytree(SMALL, lacking)
shutil.rmtree(lacking / "dlc/dlc003_three")
case = STACKS / "casegame"
shutil.rmtree(case, ignore_errors=True)
shutil.copytree(SMALL, case)
zipped(case / "tweakergui_assets.zip", [("Common/Defines/look.lua", "NDefines.NGraphics.X = 3", False)])
twins = user(STACKS / "twins", ["mod/first.mod", "mod/second.mod"])
descriptor(twins, "first.mod", "First", f'path="{(MODS / "whole").as_posix()}"\nremote_file_id="777"\n')
descriptor(twins, "second.mod", "Second", f'path="{(MODS / "look").as_posix()}"\nremote_file_id="0777"\n')
second = user(STACKS / "second", ["mod/777.mod"])
descriptor(second, "777.mod", "Second", f'path="{(MODS / "look").as_posix()}"\n')

vanilla, ordered, looks, broken_ones = STACKS / "vanilla", STACKS / "ordered", STACKS / "looks", STACKS / "broken"
loud = Path(str(game).replace("steamapps", "SteamApps").replace("Hearts", "HEARTS"))
rows = [row("gather", *pair) for pair in ((SMALL, vanilla), (SMALL, ordered), (SMALL, broken_ones), (game, steam), (loud, steam), (SMALL, own), (SMALL, alone), (case, vanilla), (SMALL, twins))]
rows += [row("gather", str(game).lower(), str(steam).lower())]
rows += [row("resolve", SMALL, who, where, whose, how) for who, where, whose, how in (
    (ordered, SMALL, ordered, "exact"), (ordered, SMALL, ordered, "absent"), (ordered, SMALL, ordered, "unproven"), (ordered, SMALL, ordered, "order"), (ordered, SMALL, ordered, "renamed"),
    (ordered, SMALL, ordered, "withheld"), (ordered, SMALL, ordered, "dlc"), (ordered, changed, ordered, "exact"), (ordered, lacking, ordered, "exact"), (vanilla, lacking, vanilla, "unproven"), (vanilla, changed, vanilla, "absent"), (vanilla, SMALL, STACKS / "nobody", "exact"), (vanilla, STACKS / "nowhere", vanilla, "exact"),
    (vanilla, STACKS / "mods", vanilla, "exact"), (twins, SMALL, twins, "exact"), (twins, SMALL, second, "exact"), (second, SMALL, second, "numbered"), (second, SMALL, twins, "numbered"), (vanilla, SMALL, ordered, "order"), (alone, SMALL, alone, "exact"))]
rows += [row("resolve", game, steam, game, steam, how) for how in ("exact", "withheld")] + [row("resolve", game, steam, loud, steam, "exact")]
picks = "mod/look.mod;mod/zip.mod,mod/look.mod;mod/map.mod;"
rows += [row("over", WORK / name, SMALL, vanilla, looks, picks) for name in ("pack-0.bin", "pack-1.bin")]
rows += [row("over", WORK / f"pack-made-{at}.bin", SMALL, ordered, looks, picks) for at in (0, 4, 9, 14, 15, 23)]
rows += [row("over", WORK / "pack-made-0.bin", SMALL, vanilla, links, ";".join(f"mod/{name}.mod" for name in [*names, "link"]))]
items = "workshop/111;workshop/444;workshop/222;workshop/777;workshop/111,mod/copy.mod"
rows += [row("over", WORK / "pack-made-0.bin", where, steam, steam, items) for where in (game, loud)]
rows += [row("over", WORK / "pack-made-0.bin", str(game).replace("\\", "/").lower(), steam, steam, items), row("over", WORK / "pack-made-0.bin", case, vanilla, looks, "mod/look.mod;mod/look.mod,mod/zip.mod")]
write("extra.list", rows)
more = {"stacks.list": [row(where, steam, 1) for where in (game, loud)] + [row(SMALL, who, 1) for who in (own, alone)],
        "visual.list": [row(SMALL, vanilla, links, ";".join(f"mod/{name}.mod" for name in [*names, "link"]), ""), row(loud, steam, steam, items, "")]}
for name, added in more.items():
    lines = (WORK / name).read_text(encoding="utf-8").splitlines()
    write(name, lines + [line for line in added if line not in lines])

chance = random.Random(7)
texts = [b"a=yes b=no yes=maybe", b"a={ 1 2 x } list={ 1 a=2 } list={ { 1 } } list={ 4294967295 -1 0x10 }", b"a=\"\xff\" \xff=1 b=\"yes\nno\" \"a\"=no A=yes", b"a=1.5 a=1e99 a=nan b=1 { 1 } 5 yes", b"", b"a={", b"a=\"x\" a=rgb { 1 2 3 } list=\"\" a=\"y\0z\""]
words = [b"a", b"b", b"yes", b"no", b"list", b"=", b"=", b"=", b"{", b"}", b"1", b"-2.5", b"\"q\"", b"\"\xe4\"", b"\xff", b"0x1f", b"<", b"99999999999"]
for _ in range(3000):
    texts.append(b" ".join(chance.choice(words) for _ in range(chance.randrange(1, 14))))
write("helpers.list", [text.hex() for text in texts])

base = WORK / "changes/base"
shutil.rmtree(WORK / "changes", ignore_errors=True)
IDEAS, FLAG = "common/ideas/zz_ideas.txt", "gfx/flags/ZZZ.tga"


def campaign(name, extra=(), mods=("zz",), enabled=None):
    where = base / name
    files = {"hoi4.exe": "exe", "launcher.txt": "x", "common/ideas/a.txt": "ideas = { }", "map/provinces.bmp": "the map", "dlc/dlc001_one/dlc001.dlc": 'name="One"\npath="dlc/dlc001_one/files"\n', "dlc/dlc001_one/files/gfx/flags/ONE.tga": "one",
             "integrated_dlc/dlc002_two/dlc002.dlc": 'name="Two"\n', "integrated_dlc/dlc002_two/common/two.txt": "two", f"mods/zz/{IDEAS}": "ideas = { zz_a = { } }", f"mods/zz/{FLAG}": "zz_a", "mods/look/gfx/flags/LOOK.tga": "look_a", "mods/look/interface/look.gui": "gui_a"}
    for path, text in files.items():
        put(where / "game" / path, text)
    for path, text in extra:
        put(where / "game" / path, text)
    player = user(where / "player", [f"mod/{mod}.mod" for mod in (mods if enabled is None else enabled)])
    for mod in {*mods, "zz", "look"}:
        descriptor(player, f"{mod}.mod", mod, f'path="@ROOT@/{name}/game/mods/{mod}"\n')
    return f"~/{name}/game", f"~/{name}/player"


steps = []


def do(*cells):
    steps.append(row(*cells))


for kind in ("scripts", "carried", "gathered"):
    for way in ("in place", "moved over"):
        name = f"replaced-{kind}-{way.replace(' ', '-')}"
        place = campaign(name)
        file, art = f"{place[0]}/mods/zz/{IDEAS}", f"{place[0]}/mods/zz/{FLAG}"
        over = ["over"] if way == "moved over" else []
        do("case", name)
        do("record", *place) if kind != "carried" else do("pack", f"~/{name}.pack")
        mount = ("installed", *place) if kind == "gathered" else ("mount", *place)
        do(*mount), do(*mount), do("validate"), do("admit"), do("keys"), do("unsound")
        do("clock"), do("again", file, "ideas = { zz_b = { } }", *over)
        do("unsound"), do("validate"), do("validate"), do("unsound"), do("read", IDEAS), do("unsound")
        do(*mount), do("keys"), do("validate"), do("read", IDEAS)
        do("clock"), do("again", file, "ideas = { zz_a = { } }", *over), do(*mount), do("validate"), do("keys")
        do("read", FLAG), do("clock"), do("again", art, "zz_b", *over), do("read", FLAG), do("unsound"), do("admit")
        do(*mount), do("keys"), do("read", FLAG), do("validate")
        if way == "in place":
            do("link", file, f"{place[0]}/another-name.txt"), do(*mount), do("validate"), do("clock"), do("again", f"{place[0]}/another-name.txt", "ideas = { zz_c = { } }"), do("validate"), do(*mount), do("read", IDEAS)
for kind, file, texts in (("scripts", IDEAS, ["ideas = { zz_b = { } }", "ideas = { zz_c = { } }"]), ("artwork", FLAG, ["zz_b", "zz_c"])):
    name = f"writing-{kind}"
    place = campaign(name)
    do("case", name), do("record", *place) if kind == "scripts" else do("pack", f"~/{name}.pack"), do("mount", *place), do("read", file), do("open", f"{place[0]}/mods/zz/{file}")
    for text in texts:
        do("clock"), do("put", text), do("read", file)
        do("settle", *place, file), do("settle", *place, file), do("validate")
    do("shut"), do("settle", *place, file), do("validate")
for folder in ("gfx/models/zz", "gfx/interface/zz", "sound/zz", "music"):
    for change in ("added", "removed", "renamed", "folder"):
        for when in ("closed", "listed", "open"):
            name = f"gains-{folder.replace('/', '-')}-{change}-{when}"
            held = {"added": ["beside-asked.dds", "beside-later.dds"], "removed": ["asked.dds", "later.dds"], "renamed": ["beside-asked.dds", "beside-later.dds"], "folder": []}[change]
            place = campaign(name, [(f"{folder}/{file}", "the game's") for file in ("asked.dds", "later.dds")] + [(f"mods/zz/{folder}/{file}", "the mod's") for file in held])
            inside = f"{place[0]}/mods/zz/{folder}"
            do("case", name), do("record", *place), do("mount", *place)
            if when != "listed":
                do("uncovered", f"{folder}/asked.dds")
            if when == "open":
                do("admit")
            do("clock")
            for file in ("asked.dds", "later.dds"):
                if change in ("added", "folder"):
                    do("folder", inside), do("write", f"{inside}/{file}", "the mod's")
                elif change == "removed":
                    do("remove", f"{inside}/{file}")
                else:
                    do("move", f"{inside}/beside-{file}", f"{inside}/{file}")
            if when != "closed":
                do("uncovered", f"{folder}/later.dds"), do("has", f"{folder}/later.dds") if not folder.startswith("gfx/models") else do("layer", f"{folder}/later.dds"), do("validate")
            do("mount", *place), do("uncovered", f"{folder}/asked.dds"), do("uncovered", f"{folder}/later.dds"), do("validate")
name = "versions"
place = campaign(name)
do("case", name), do("record", *place), do("mount", *place), do("keys"), do("clock"), do("write", f"{place[0]}/mods/zz/{IDEAS}", "ideas = { zz_b = { } }"), do("mount", *place), do("keys"), do("read", IDEAS)
do("record", *place), do("mount", *place), do("keys"), do("read", IDEAS), do("mount", f"~/{name}/nowhere", place[1]), do("keys"), do("read", IDEAS), do("mount", *place), do("keys")
name = "stays-open"
place = campaign(name, [("gfx/flags/ZZA.tga", "a"), ("gfx/flags/ZZB.tga", "b")])
do("case", name), do("pack", f"~/{name}.pack"), do("mount", *place), do("read", "gfx/flags/ZZA.tga"), do("clock"), do("again", f"{place[0]}/gfx/flags/ZZB.tga", "c"), do("read", "gfx/flags/ZZB.tga"), do("read", "gfx/flags/ZZA.tga"), do("unsound"), do("admit")
name = "stands"
place = campaign(name, [("gfx/models/zz/asked.dds", "the game's"), ("mods/zz/gfx/models/zz/other.dds", "the mod's")])
do("case", name), do("record", *place), do("mount", *place), do("uncovered", "gfx/models/zz/other.dds"), do("write", f"{place[0]}/mods/zz/gfx/models/zz/asked.dds", "the mod's"), do("write", f"{place[0]}/mods/zz/{IDEAS}", "ideas = { zz_b = { } }")
do("uncovered", "gfx/models/zz/asked.dds"), do("read", IDEAS), do("unsound"), do("admit"), do("admit")
name = "game-returns"
place = campaign(name)
do("case", name), do("record", *place), do("move", place[0], f"{place[0]}2"), do("mount", *place), do("read", FLAG), do("validate"), do("move", f"{place[0]}2", place[0]), do("validate"), do("mount", *place), do("read", FLAG), do("validate")
do("remove", f"{place[0]}/mods/zz/gfx/flags/ZZZ.tga"), do("remove", f"{place[0]}/mods/zz/{IDEAS}"), do("read", FLAG), do("has", FLAG), do("has", IDEAS), do("read", IDEAS), do("unsound"), do("validate"), do("mount", *place), do("read", IDEAS)
do("installed", *place), do("remove", f"{place[0]}/common/ideas/a.txt"), do("has", "common/ideas/a.txt"), do("read", "common/ideas/a.txt"), do("layer", "common/ideas/a.txt"), do("unsound"), do("validate")
name = "descriptors"
place = campaign(name)
do("case", name), do("record", *place), do("mount", *place), do("names"), do("clock"), do("write", f"{place[0]}/dlc/dlc001_one/dlc001.dlc", 'name="Eins" path="dlc/dlc001_one/files"'), do("names"), do("validate"), do("mount", *place), do("names"), do("validate")
do("installed", *place), do("names"), do("clock"), do("write", f"{place[0]}/integrated_dlc/dlc002_two/dlc002.dlc", 'name="Zwei"'), do("names"), do("installed", *place), do("names")
do("mount", *place), do("clock"), do("write", f"{place[1]}/mod/zz.mod", 'name="zz" path="nowhere"'), do("validate"), do("mount", *place), do("read", IDEAS)
name = "looks"
place = campaign(name)
do("case", name), do("record", *place), do("mount", *place), do("keys"), do("looks", *place, "mod/look.mod"), do("keys"), do("shown", "gfx/flags/LOOK.tga"), do("validate"), do("clock"), do("again", f"{place[0]}/mods/look/gfx/flags/LOOK.tga", "look_b"), do("shown", "gfx/flags/LOOK.tga"), do("unsound"), do("validate")
do("mount", *place), do("looks", *place, "mod/look.mod"), do("keys"), do("remove", f"{place[0]}/mods/look/interface/look.gui"), do("shown", "interface/look.gui"), do("validate"), do("mount", *place), do("looks", *place, ""), do("keys"), do("validate")
name = "nothing-of-ours"
place = campaign(name)
do("case", name), do("record", *place), do("mount", *place), do("clock"), do("write", f"{place[0]}/launcher.txt", "y"), do("validate"), do("uncovered", "launcher.txt"), do("write", f"{place[0]}/launcher.txt", "zz"), do("validate"), do("mount", *place), do("write", f"{place[0]}/new.txt", "new"), do("validate")
name = "listed"
place = campaign(name, [("sound/s.asset", "sound"), ("sound/deep/t.asset", "sound")])
do("case", name), do("record", *place), do("mount", *place), do("list", "sound", ".asset"), do("list", "music", ".asset"), do("validate"), do("write", f"{place[0]}/sound/deep/u.asset", "sound"), do("list", "sound", ".asset"), do("validate"), do("mount", *place), do("list", "music", ".asset"), do("folder", f"{place[0]}/music"), do("validate")
name = "watched"
place = campaign(name)
do("case", name), do("record", *place), do("mount", *place), do("listen"), do("admit"), do("admit"), do("clock"), do("write", f"{place[0]}/mods/zz/{FLAG}", "zz_b"), do("stir"), do("admit"), do("admit"), do("mount", *place), do("listen"), do("admit"), do("write", f"{place[0]}/mods/zz/{FLAG}", "zz_c"), do("validate")
name = "held"
place = campaign(name, [("mods/zz/gfx/flags/shut.tga", "nobody may read this")])
write("changes/denied.list", [f"{place[0]}/mods/zz/gfx/flags/shut.tga"])
do("case", name), do("record", *place), do("mount", *place), do("unsound"), do("read", "none.txt"), do("read", "gfx/flags/ONE.tga"), do("unsound"), do("case", name), do("pack", f"~/{name}.pack"), do("mount", *place), do("read", "gfx/flags/ONE.tga"), do("unsound"), do("read", "gfx/flags/shut.tga"), do("unsound"), do("admit"), do("read", "gfx/flags/ONE.tga")
for kind in ("record", "installed"):
    name = f"archives-{kind}"
    place = campaign(name, mods=("zz", "zip"))
    for file, text in (("a.zip", "zip_a"), ("b.zip", "zip_b")):
        zipped(base / name / "game/mods" / file, [(IDEAS, text, False), ("gfx/flags/ZIP.tga", text * 3, False), ("gfx/units/zip.dds", text, False)])
    descriptor(base / name / "player", "zip.mod", "zip", f'archive="@ROOT@/{name}/game/mods/a.zip"\n')
    mount = (("mount" if kind == "record" else "installed"), *place)
    do("case", name), do("record", *place), do(*mount), do("keys"), do("read", IDEAS), do("read", "gfx/flags/ZIP.tga"), do("clock"), do("move", f"{place[0]}/mods/b.zip", f"{place[0]}/mods/a.zip"), do("read", IDEAS), do("read", "gfx/flags/ZIP.tga"), do("uncovered", "gfx/units/zip.dds"), do("unsound"), do("validate")
    do(*mount), do("keys"), do("read", IDEAS), do("validate")
write("changes/steps.list", steps)
carried = [line.split("\t")[1] for line in steps if line.startswith("pack\t")]
write("changes/packs.list", dict.fromkeys(carried))

places = STACKS / "places"
shutil.rmtree(places, ignore_errors=True)
put(places / "workshop/394360/111/descriptor.mod", 'remote_file_id="0111"\n')
put(places / "workshop/394360/222/Descriptor.mod", 'remote_file_id="999"\n')
put(places / "workshop/394360/333/x.zip", "zip")
put(places / "workshop/394360/444/descriptor.mod", "tags={ ")
put(places / "user/mod/Mine/descriptor.mod", 'remote_file_id="5"\n')
put(places / "user/mod/plain/common/a.txt", "a")
put(places / "user/mod/packed.zip", "zip")
values = [f"{head}{rest}" for head in ("D:/SteamLibrary/steamapps/workshop/content/", "D:\\Steam\\Workshop\\CONTENT\\", "//server/share/workshop/content/") for rest in ("394360/111", "394360/0111", "394360/222", "394360/333/x.zip", "394360/444", "394360/555", "281990/111", "394360", "394360/111/..", "394360/111/none", "")]
values += [f"C:{rest}" for rest in ("/Users/x/Documents/mod/mine", "\\Users\\x\\mod\\Mine\\", "/mod/plain", "/mod/packed.zip", "/mod", "/mod/", "/games/mod/a/mod/mine", "/nothing/here", "/mod/../mod2/x", "/x/mod/./plain", "/x/mod/.", "/x/./mod//plain", "/Steam/workshop/./content/394360/111", "/")]
write("places.list", [row(value, places / "user", shop, remote, kind) for value in values for shop in (places / "workshop/394360", "") for remote in ("", "111", "5") for kind in ("folder", "archive")])
print(len(rows), "extra cases,", len(steps), "steps,", len(carried), "of them with packs that carry scripts")
