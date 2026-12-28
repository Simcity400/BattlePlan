"""Makes the inputs of the kinds extra, helpers and places, after stacks.py: a Steam library, mods that hold links, and recordings looked
for in other installations. usage: more.py WORK GAME ORACLE"""
import _winapi
import os
from pathlib import Path
import random
import shutil
import subprocess
import sys

from folders import descriptor, forget, put, row, user, write as write_to, zipped

WORK, GAME, ORACLE = Path(sys.argv[1]).resolve(), Path(sys.argv[2]), Path(sys.argv[3]).resolve()
STACKS = WORK / "stacks"
SMALL, MODS = STACKS / "game", STACKS / "mods"


def write(name, rows):
    write_to(WORK / name, rows)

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
print(len(rows), "extra cases")
