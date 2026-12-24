"""Makes the inputs of the kind changes: the steps by which files change under a mount, looked at or heard of. usage: changes.py WORK"""
from pathlib import Path
import shutil
import sys

from folders import descriptor, forget, put, row, user, write as write_to, zipped

WORK = Path(sys.argv[1]).resolve()


def write(name, rows):
    write_to(WORK / name, rows)


base = WORK / "changes/base"
forget(WORK / "changes")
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
links = []


def hear(*mount, then=()):
    do(*mount), [do(*step) for step in then], do("listen"), do("admit"), do("admit"), do("clock")


def after(*changes, last=()):
    [do(*step) for step in changes], do("stir"), do("admit"), do("validate"), [do(*step) for step in last]


changed_by = {
    "nothing": lambda game, player: [],
    "new-dlc": lambda game, player: [("folder", f"{game}/dlc/dlc009_nine"), ("write", f"{game}/dlc/dlc009_nine/dlc009.dlc", 'name="Nine" path="dlc/dlc009_nine/files"')],
    "lost-dlc": lambda game, player: [("remove", f"{game}/dlc/dlc001_one")],
    "new-integrated": lambda game, player: [("folder", f"{game}/integrated_dlc/dlc008_eight"), ("write", f"{game}/integrated_dlc/dlc008_eight/dlc008.dlc", 'name="Eight"')],
    "integrated-descriptor": lambda game, player: [("write", f"{game}/integrated_dlc/dlc002_two/dlc002.dlc", 'name="Zwei"')],
    "dlc-descriptor": lambda game, player: [("write", f"{game}/dlc/dlc001_one/dlc001.dlc", 'name="Eins" path="dlc/dlc001_one/files"')],
    "mod-descriptor": lambda game, player: [("write", f"{player}/mod/zz.mod", 'name="zz" path="nowhere"')],
    "other-descriptor": lambda game, player: [("write", f"{player}/mod/look.mod", 'name="look" path="nowhere"')],
    "new-mod": lambda game, player: [("write", f"{player}/mod/more.mod", 'name="more" path="nowhere"')],
    "lost-mod": lambda game, player: [("remove", f"{player}/mod/zz.mod")],
    "exe": lambda game, player: [("write", f"{game}/hoi4.exe", "exe two")],
    "launcher-state": lambda game, player: [("write", f"{player}/dlc_load.json", '{"enabled_mods":[],"disabled_dlcs":[]}')],
    "settings": lambda game, player: [("write", f"{player}/settings.txt", 'language="l_german"')],
    "above": lambda game, player: [("folder", f"{game}/tweakergui_assets/gfx"), ("write", f"{game}/tweakergui_assets/gfx/a.dds", "x")],
    "new-script": lambda game, player: [("write", f"{game}/common/ideas/b.txt", "ideas = { }")],
    "new-art": lambda game, player: [("write", f"{game}/mods/zz/gfx/flags/YYY.tga", "y")],
    "uncovered": lambda game, player: [("folder", f"{game}/mods/zz/music"), ("write", f"{game}/mods/zz/music/a.ogg", "y")],
    "dlc-file": lambda game, player: [("write", f"{game}/dlc/dlc001_one/files/gfx/flags/ONE.tga", "one more")],
    "new-dlc-file": lambda game, player: [("write", f"{game}/dlc/dlc001_one/files/gfx/flags/TWO.tga", "two")],
    "integrated-file": lambda game, player: [("write", f"{game}/integrated_dlc/dlc002_two/common/two.txt", "zwei")],
    "new-integrated-file": lambda game, player: [("write", f"{game}/integrated_dlc/dlc002_two/common/more.txt", "more")],
    "mod-file": lambda game, player: [("write", f"{game}/mods/zz/{IDEAS}", "ideas = { zz_b = { } }")],
    "new-folder": lambda game, player: [("folder", f"{game}/events"), ("write", f"{game}/events/e.txt", "e = { }")],
}
for how in ("mount", "carried", "bare", "installed"):
    for change, make in changed_by.items():
        # `own`: heard of, and the folders are named as Windows itself writes them.
        for way in ("looked", "heard", "own"):
            name = f"{how}-{change}-{way}"
            place = campaign(name)
            do("case", name), do("pack", f"~/{name}.pack") if how == "carried" else do("record", *place)
            mount = ("mount" if how == "carried" else how, *(folder.replace("/", "\\") if way == "own" else folder for folder in place))
            if way == "looked":
                do(*mount), do("validate"), do("clock"), [do(*step) for step in make(*place)], do("validate"), do("unsound"), do("read", IDEAS)
            elif make(*place):
                hear(*mount), after(*make(*place))


def workshop(name):
    """A campaign in a Steam library, with its mod in the Workshop."""
    place = campaign(name)
    where, item = base / name / "steamapps", "workshop/content/394360/111"
    (where / "common").mkdir(parents=True), (where / item).parent.mkdir(parents=True)
    (where.parent / "game/mods/zz").rename(where / item), (where.parent / "game").rename(where / "common/Game")
    put(where / item / "descriptor.mod", 'name="zz"\nremote_file_id="111"\n')
    descriptor(where.parent / "player", "zz.mod", "zz", f'path="@ROOT@/{name}/steamapps/{item}"\nremote_file_id="111"\n')
    return f"~/{name}/steamapps/common/Game", place[1]


def beside(name):
    """A campaign whose mod lies in the player's own folder, named from there."""
    place = campaign(name)
    (base / name / "game/mods/zz").rename(base / name / "player/mod/files")
    descriptor(base / name / "player", "zz.mod", "zz", 'path="mod/files"\n')
    return place


for name, made, kept, asked in (
    ("mod-returns", campaign, ["player/mod/zz.mod"], FLAG), ("dlc-returns", campaign, ["game/dlc/dlc001_one"], "gfx/flags/ONE.tga"), ("mod-folder-returns", campaign, ["game/mods/zz"], FLAG),
    ("integrated-returns", campaign, ["game/integrated_dlc/dlc002_two"], "common/two.txt"), ("player-returns", campaign, ["player"], FLAG), ("mods-return", campaign, ["player/mod"], FLAG),
    ("own-folder-returns", beside, ["player/mod/files"], FLAG), ("workshop-item-returns", workshop, ["steamapps/workshop/content/394360/111"], FLAG), ("workshop-returns", workshop, ["steamapps/workshop", "player/mod/zz.mod"], FLAG)):
    for way in ("looked", "heard"):
        case = f"{name}-{way}"
        place = made(case)
        do("case", case), do("record", *place), [do("move", f"~/{case}/{one}", f"~/{case}/aside{at}") for at, one in enumerate(kept)], do("mount", *place), do("read", asked), do("validate")
        if way == "looked":
            do("move", f"~/{case}/aside0", f"~/{case}/{kept[0]}"), do("validate")
        else:
            do("listen"), do("admit"), do("admit"), do("clock"), after(("move", f"~/{case}/aside0", f"~/{case}/{kept[0]}"))
        do("mount", *place), do("read", asked)


def elsewhere(name, link, target, kind="folder"):
    """What lies at `link` moves to `target`, and a link leads there."""
    moved = base / name / target
    moved.parent.mkdir(parents=True, exist_ok=True)
    (base / name / link).rename(moved)
    links.append(row(kind, f"~/{name}/{link}", f"~/{name}/{target}"))


def led_elsewhere(name, link):
    """What lies at `link` moves away and a link leads there, and another link, to other files of the same names, takes its place later."""
    last = link.rsplit("/", 1)[-1]
    shutil.copytree(base / name / link, base / name / "other" / last)
    for path in (base / name / "other").rglob("*"):
        if path.is_file() and path.suffix not in (".mod", ".dlc"):
            path.write_text(path.read_text() + " otherwise")
    elsewhere(name, link, f"far/{last}"), links.append(row("folder", f"~/{name}/door", f"~/{name}/other/{last}"))
    return ("move", f"~/{name}/{link}", f"~/{name}/aside"), ("move", f"~/{name}/door", f"~/{name}/{link}")


for how in ("mount", "carried", "bare", "installed"):
    for which, link in (("dlc", "game/dlc"), ("integrated", "game/integrated_dlc"), ("mods", "game/mods"), ("mod", "game/mods/zz"), ("game", "game"), ("player-mods", "player/mod")):
        name = f"relinked-{which}-{how}"
        place = campaign(name)
        steps_there = led_elsewhere(name, link)
        do("case", name), do("pack", f"~/{name}.pack") if how == "carried" else do("record", *place)
        hear("mount" if how == "carried" else how, *place, then=[("read", FLAG), ("read", "gfx/flags/ONE.tga")]), after(*steps_there)
for how in ("mount", "carried", "bare", "installed"):
    name = f"relinked-named-dlc-{how}"
    place = campaign(name)
    (base / name / "game/dlc/dlc001_one/files").rename(base / name / "game/elsewhere"), put(base / name / "game/dlc/dlc001_one/dlc001.dlc", 'name="One"\npath="elsewhere"\n')
    steps_there = led_elsewhere(name, "game/elsewhere")
    do("case", name), do("pack", f"~/{name}.pack") if how == "carried" else do("record", *place)
    hear("mount" if how == "carried" else how, *place, then=[("read", "gfx/flags/ONE.tga")]), after(*steps_there)
for name, link in (("relinked-unread", "game/mods/zz/music"), ("relinked-one-dlc", "game/dlc/dlc001_one")):
    place = campaign(name, [("mods/zz/music/deep/m.txt", "a")])
    steps_there = led_elsewhere(name, link)
    do("case", name), do("record", *campaign(f"{name}-before")), hear("mount", *place, then=[("read", "gfx/flags/ONE.tga")]), after(*steps_there)
for how in ("mount", "installed"):
    name = f"unlinked-mod-{how}"
    place = campaign(name)
    elsewhere(name, "game/mods/zz", "far/zz")
    do("case", name), do("record", *place)
    hear(how, *place, then=[("read", FLAG)]), after(("move", f"{place[0]}/mods/zz", f"~/{name}/aside"))
for name, deeper in (("relinked-look", None), ("linked-look", None), ("linked-look-deep", "game/mods/look/gfx/flags")):
    place = campaign(name)
    if deeper:
        elsewhere(name, deeper, "far/flags"), elsewhere(name, "game/mods/look", "far/look")
        links[-2:] = [links[-1], row("folder", f"~/{name}/far/look/gfx/flags", f"~/{name}/far/flags")]
    steps_there = led_elsewhere(name, "game/mods/look") if name == "relinked-look" else [("write", f"{place[0]}/mods/look/gfx/flags/LOOK.tga", "look_b")]
    if name == "linked-look":
        elsewhere(name, "game/mods/look", "far/look")
    do("case", name), do("record", *place)
    hear("mount", *place, then=[("looks", *place, "mod/look.mod"), ("shown", "gfx/flags/LOOK.tga")]), after(*steps_there)
for how in ("mount", "carried", "bare", "installed"):
    for name, asked, change in (("beside", ("uncovered", "music/deep/m.txt"), ("write", "music/other.txt", "new")), ("within", ("uncovered", "music/deep/m.txt"), ("write", "music/deep/other.txt", "new")), ("above-missing", ("has", "music/none/m.txt"), ("write", "music/other.txt", "new")), ("missing-comes", ("has", "music/none/m.txt"), ("folder", "music/none")),
                                ("listed-overwritten", ("list", "music", ".txt"), ("write", "music/deep/m.txt", "b")), ("listed-gains", ("list", "music", ".txt"), ("write", "music/deep/other.txt", "new"))):
        name = f"{name}-{how}"
        place = campaign(name, [("mods/zz/music/deep/m.txt", "a")])
        do("case", name), do("pack", f"~/{name}.pack") if how == "carried" else do("record", *place)
        hear("mount" if how == "carried" else how, *place, then=[asked]), after((change[0], f"{place[0]}/mods/zz/{change[1]}", *change[2:]))
name = "exe-mounted-twice"
place = campaign(name)
do("case", name), do("record", *place), do("mount", *place)
hear("mount", *place), after(("write", f"{place[0]}/hoi4.exe", "exe two"))
for how in ("mount", "carried"):
    name = f"linked-top-{how}"
    place = campaign(name)
    elsewhere(name, "game/mods/zz/gfx", "shared/gfx")
    do("case", name), do("pack", f"~/{name}.pack") if how == "carried" else do("record", *place)
    hear("mount", *place, then=[("read", FLAG)]), after(("write", f"~/{name}/shared/gfx/flags/ZZZ.tga", "zz_b"))
for name, link, target, kind, asked in (
    ("linked-deep", "game/mods/look/gfx/flags", "shared/flags", "folder", "LOOK.tga"), ("linked-file", "game/mods/look/gfx/flags/LOOK.tga", "shared/flags/LOOK.tga", "file", "LOOK.tga"), ("not-linked", "", "game/mods/look/gfx/flags", "", "LOOK.tga")):
    place = campaign(name)
    if link:
        elsewhere(name, link, target, kind)
    folder = target if kind != "file" else "shared/flags"
    do("case", name), do("record", *place)
    hear("mount", *place, then=[("looks", *place, "mod/look.mod"), ("shown", f"gfx/flags/{asked}")]), after(("write", f"~/{name}/{folder}/{asked}", "look_b"))
name = "linked-twice"
place = campaign(name)
elsewhere(name, "game/mods/look/gfx/flags", "far/flags"), elsewhere(name, "game/mods/look/gfx", "shared/gfx")
links[-2:] = [links[-1], row("folder", f"~/{name}/shared/gfx/flags", f"~/{name}/far/flags")]
do("case", name), do("record", *place)
hear("mount", *place, then=[("looks", *place, "mod/look.mod"), ("shown", "gfx/flags/LOOK.tga")]), after(("write", f"~/{name}/far/flags/LOOK.tga", "look_b"))
name = "linked-elsewhere-later"
place = campaign(name)
put(base / name / "other/flags/LOOK.tga", "look_b")
elsewhere(name, "game/mods/look/gfx/flags", "shared/flags"), links.append(row("folder", f"~/{name}/door", f"~/{name}/other/flags"))
do("case", name), do("record", *place)
hear("mount", *place, then=[("looks", *place, "mod/look.mod"), ("shown", "gfx/flags/LOOK.tga")]), after(("move", f"{place[0]}/mods/look/gfx/flags", f"~/{name}/old"), ("move", f"~/{name}/door", f"{place[0]}/mods/look/gfx/flags"))
name = "linked-shown-again"
place = campaign(name)
put(base / name / "other/flags/LOOK.tga", "look_b")
elsewhere(name, "game/mods/look/gfx/flags", "shared/flags"), links.append(row("folder", f"~/{name}/door", f"~/{name}/other/flags"))
do("case", name), do("record", *place)
hear("mount", *place, then=[("looks", *place, "mod/look.mod"), ("shown", "gfx/flags/LOOK.tga"), ("move", f"{place[0]}/mods/look/gfx/flags", f"~/{name}/old"), ("move", f"~/{name}/door", f"{place[0]}/mods/look/gfx/flags"), ("looks", *place, "mod/look.mod")])
do("shown", "gfx/flags/LOOK.tga"), after(("write", f"~/{name}/other/flags/LOOK.tga", "look_c"))
for name, link, change in (("linked-player-mods", "player/mod", ("write", "~/{}/shared/zz.mod", 'name="zz" path="nowhere"')), ("linked-dlc", "game/dlc", ("write", "~/{}/shared/dlc009.dlc", 'name="Nine" path="dlc/files"'))):
    place = campaign(name)
    elsewhere(name, link, "shared")
    do("case", name), do("record", *place)
    hear("mount", *place), after((change[0], change[1].format(name), change[2]))
for which, at in (("game", 0), ("player", 1)):
    name = f"linked-{which}"
    place = campaign(name)
    put(base / name / "second/there.txt", "x"), put(base / name / "porch/there.txt", "x")
    links += [row("folder", f"~/{name}/porch/door", place[at]), row("folder", f"~/{name}/porch/spare", f"~/{name}/second")]
    through = tuple(f"~/{name}/porch/door" if index == at else folder for index, folder in enumerate(place))
    do("case", name), do("record", *through)
    hear("mount", *through), after(("write", f"{place[0]}/mods/zz/{FLAG}", "zz_b") if at == 0 else ("write", f"{place[1]}/mod/zz.mod", 'name="zz" path="nowhere"'))
    hear("mount", *through), after(("move", f"~/{name}/porch/door", f"~/{name}/porch/shut"), ("move", f"~/{name}/porch/spare", f"~/{name}/porch/door"))
name = "linked-inside"
place = campaign(name)
(base / name / "player").rename(base / name / "game/player")
place = (place[0], f"{place[0]}/player")
elsewhere(name, "game/player/mod", "shared")
do("case", name), do("record", *place)
hear("mount", *place), after(("write", f"~/{name}/shared/zz.mod", 'name="zz" path="nowhere"'))
name = "linked-music"
place = campaign(name, [("mods/zz/music/deep/m.txt", "a")])
elsewhere(name, "game/mods/zz/music", "shared/music")
do("case", name), do("record", *place)
hear("mount", *place, then=[("uncovered", "music/deep/m.txt")]), after(("write", f"~/{name}/shared/music/deep/m.txt", "b"))
do("mount", *place), do("listen"), do("admit"), do("admit"), do("uncovered", "music/deep/m.txt"), do("clock"), after(("write", f"~/{name}/shared/music/deep/m.txt", "c"))
name = "linked-missing"
place = campaign(name, [("mods/zz/music/deep/m.txt", "a")])
elsewhere(name, "game/mods/zz/music", "shared/music")
do("case", name), do("record", *place)
hear("mount", *place, then=[("has", "music/deep/n.txt")]), after(("write", f"~/{name}/shared/music/deep/n.txt", "b"))
name = "linked-listing"
place = campaign(name, [("mods/zz/music/deep/m.txt", "a")])
elsewhere(name, "game/mods/zz/music", "shared/music")
do("case", name), do("record", *place)
hear("mount", *place, then=[("list", "music", ".txt")]), after(("write", f"~/{name}/shared/music/deep/n.txt", "b"))
for way in ("looked", "heard"):
    name = f"repaired-{way}"
    place = campaign(name)
    links.append(row("folder", f"{place[0]}/mods/look/gfx/flags/again", f"{place[0]}/mods/look"))
    do("case", name), do("record", *place), do("mount", *place), do("looks", *place, "mod/look.mod")
    if way == "heard":
        do("listen"), do("admit"), do("admit")
    do("clock"), after(("move", f"{place[0]}/mods/look/gfx/flags/again", f"~/{name}/aside"))
    name = f"mod-repaired-{way}"
    place = campaign(name)
    do("case", name), do("record", *place), do("move", f"~/{name}/loop", f"{place[0]}/mods/zz/gfx/flags/again"), do("mount", *place), do("read", FLAG), do("validate")
    links.append(row("folder", f"~/{name}/loop", f"{place[0]}/mods/zz"))
    if way == "heard":
        do("listen"), do("admit"), do("admit")
    do("clock"), after(("move", f"{place[0]}/mods/zz/gfx/flags/again", f"~/{name}/aside")), do("mount", *place), do("read", FLAG)
name = "odd-names"
place = campaign(name, [("mods/zz/music/m.txt", "a")])
for folder in (base / name / "game", base / name / "game/mods/zz/music"):
    (folder / "odd\ud800.txt").write_text("odd")
do("case", name), do("record", *place), do("mount", *place), do("uncovered", "music/m.txt"), do("has", "music/n.txt"), do("validate"), do("write", f"{place[0]}/mods/zz/music/n.txt", "n"), do("validate")
do("mount", *place), do("validate"), do("folder", f"{place[0]}/tweakergui_assets"), do("validate")
name = "another-player"
place = campaign(name, mods=())
shutil.copytree(base / name / "player", base / name / "copy")
do("case", name), do("record", *place), do("mount", *place), do("validate"), do("move", place[1], f"~/{name}/old"), do("move", f"~/{name}/copy", place[1]), do("validate"), do("mount", *place), do("validate")
name = "looks-elsewhere"
place = campaign(name)
picture = f"{place[0]}/mods/look/gfx/flags/LOOK.tga"
do("case", name), do("record", *place), do("mount", *place), do("looks", *place, "mod/look.mod"), do("looks", *place, ""), do("clock"), do("write", picture, "look_b"), do("validate")
do("mount", *place), do("looks", *place, "mod/look.mod"), do("clock"), do("write", picture, "look_c"), do("looks", *place, "mod/look.mod"), do("shown", "gfx/flags/LOOK.tga"), do("validate"), do("clock"), do("write", picture, "look_d"), do("validate")
for name, asked in (("looks-read-again", "gfx/flags/LOOK.tga"), ("looks-read-beside", "interface/look.gui")):
    place = campaign(name)
    picture = f"{place[0]}/mods/look/gfx/flags/LOOK.tga"
    do("case", name), do("record", *place), do("mount", *place), do("looks", *place, "mod/look.mod"), do("shown", asked), do("clock"), do("write", picture, f"seen with {asked}"), do("looks", *place, "mod/look.mod"), do("validate"), do("shown", "gfx/flags/LOOK.tga"), do("unsound"), do("validate")
name = "outside"
place = campaign(name)
do("case", name), do("record", *place), do("move", f"{place[1]}/mod/zz.mod", f"~/{name}/kept"), hear("mount", *place), after(("write", f"{place[1]}/mod/look.mod", 'name="look" path="nowhere"')), do("admit")
name = "read-later"
place = campaign(name, [("music/m.txt", "a")])
do("case", name), do("record", *place), do("mount", *place), do("listen"), do("admit"), do("admit"), do("uncovered", "music/m.txt"), do("clock"), after(("write", f"{place[0]}/music/m.txt", "b")), do("admit")
hear("mount", *place, then=[("uncovered", "music/m.txt")]), do("validate")
name = "replaced-folders"
place = campaign(name)
for ending, folder in (("b", "common/ideas"), ("c", "events")):
    descriptor(base / name / "player", f"zz.{ending}", "zz", f'path="@ROOT@/{name}/game/mods/zz"\nreplace_path="{folder}"\n')
do("case", name)
for file in ("zz.mod", "zz.b", "zz.c"):
    if file != "zz.mod":
        do("copy", f"{place[1]}/mod/{file}", f"{place[1]}/mod/zz.mod")
    do("installed", *place), do("keys"), do("has", "common/ideas/a.txt"), do("record", *place), do("mount", *place), do("keys"), do("has", "common/ideas/a.txt")
for kind in ("mount", "installed"):
    name = f"archive-alone-{kind}"
    place = campaign(name, mods=("zz", "zip"))
    for file, text in (("a.zip", "zip_a"), ("b.zip", "zip_b")):
        zipped(base / name / "game/mods" / file, [(IDEAS, text, False), ("gfx/flags/ZIP.tga", text, False)])
    descriptor(base / name / "player", "zip.mod", "zip", f'archive="@ROOT@/{name}/game/mods/a.zip"\n')
    do("case", name), do("record", *place), do(kind, *place), do("validate"), do("clock"), do("move", f"{place[0]}/mods/b.zip", f"{place[0]}/mods/a.zip"), do("validate"), do("unsound")
write("changes/links.list", links)
write("changes/steps.list", steps)
carried = [line.split("\t")[1] for line in steps if line.startswith("pack\t")]
write("changes/packs.list", dict.fromkeys(carried))
print(len(steps), "steps,", len(carried), "of them with packs that carry scripts,", len(links), "links")
