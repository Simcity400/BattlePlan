"""Visual mods over the plain game that spoil models or change them. `spoilt` breaks files, so that both sides have to fall back to the
recording's own; `odd` is sound but unlike the game's: meshes and movements of other entities, and levels of detail, which none of the
game's models has. `tinted` is `odd` with a shader of its own that swaps red and blue: what stands in for one of its models is drawn by the
recording's shader and not by that. It has two entities more, one whose mesh is refused, each with a place on a joint that is not there.
`few` is a mod like any other: things around the map go after a time and only some of them are shown, which no file of ours asks for."""
import os
from pathlib import Path
import shutil
import struct

MADE = ("spoilt", "odd", "few", "tinted")
VISUAL = ("spoilt", "odd", "tinted")
MESHES = 'objectTypes = {\n\tpdxmesh = {\n\t\tname = "zz_deep_mesh"\n\t\tfile = "gfx/models/zz_made/zz_deep.mesh"\n\t}\n}\n'
ENTITIES = """entity = {
	name = "zz_deep_entity"
	pdxmesh = "zz_deep_mesh"
	locator = { name = "lost" position = { 0 0 0 } parent_joint = "nobody" }
}
entity = {
	name = "zz_holder_entity"
	pdxmesh = "european_train_cargowaggon_01_mesh"
	locator = { name = "loose" position = { 0 0 0 } parent_joint = "nobody" }
	attach = { name = "held" loose = "zz_deep_entity" }
}
"""


def nodes(data):
    """The nodes of a mesh file: how deep, what it is called, and where its properties begin."""
    at = 4
    while at < len(data):
        if data[at] == 0x21:
            at += 2 + data[at + 1]
            kind, count = data[at:at + 1], struct.unpack_from("<I", data, at + 1)[0]
            at += 5
            for _ in range(count if kind == b"s" else 0):
                at += 4 + struct.unpack_from("<I", data, at)[0]
            at += 0 if kind == b"s" else 4 * count
        else:
            depth = 0
            while data[at] == 0x5B:
                depth, at = depth + 1, at + 1
            end = data.index(b"\0", at)
            yield depth, data[at:end].decode("latin-1"), end + 1
            at = end + 1


def levelled(data, serial):
    """The same mesh with its shapes on levels of detail. One of a single shape has fewer levels than distances, which both sides refuse; now
    and then a level is negative."""
    out, inside, count = [], False, 0
    for depth, name, at in nodes(data):
        if depth == 1:
            inside = name == "object"
            if inside:
                out.append((at, b"!\x07loddistf" + struct.pack("<I2f", 2, 60.0, 150.0)))
        elif depth == 2 and inside and name != "skeleton":
            out.append((at, b"!\x03lodi" + struct.pack("<Ii", 1, -2 if serial % 17 == 5 else count % 3)))
            count += 1
    for at, own in reversed(out):
        data = data[:at] + own + data[at:]
    return data


def make(work, stacks, game, name):
    user, mod = work / f"stacks/{name}", work / f"mods/{name}"
    if user.exists():
        return user
    read = lambda path: (game / path).read_bytes()

    def put(path, data):
        (mod / path).parent.mkdir(parents=True, exist_ok=True)
        (mod / path).write_bytes(data)

    meshes = sorted(path.relative_to(game).as_posix() for path in (game / "gfx/models").rglob("*.mesh"))
    moves = sorted(path.relative_to(game).as_posix() for path in (game / "gfx/models").rglob("*.anim"))
    if name == "spoilt":
        for at, path in enumerate(meshes[::7]):
            data = read(path)
            put(path, [data[:300], b"", data[: len(data) // 2], data.replace(b"\x1b\x5b", b"\x1b\x5c", 1), data[:-7]][at % 5])
        for at, path in enumerate(moves[::11]):
            data = read(path)
            put(path, [data[:200], b"", data[: len(data) // 2]][at % 3])
        put("gfx/FX/pdxmesh.shader", read("gfx/FX/pdxmesh.shader").replace(b"return ", b"return nothing_there + ", 3))
    elif name == "few":
        put("map/ambient_object.txt", read("map/ambient_object.txt").replace(b'type="ambient_water_entity"', b'type="ambient_water_entity"\n\ttime_duration=6.0\n\tmax_visible=2', 1))
    else:
        for path in meshes[::9]:
            put(path, read(meshes[(meshes.index(path) + 4) % len(meshes)]))
        for serial, path in enumerate(meshes[2::9]):
            put(path, levelled(read(path), serial))
        for path in moves[::9]:
            put(path, read(moves[(moves.index(path) + 5) % len(moves)]))
        if name == "tinted":
            shader = read("gfx/FX/pdxmesh.shader")
            assert shader.count(b"return float4(vColor, ") == 2
            put("gfx/FX/pdxmesh.shader", shader.replace(b"return float4(vColor, ", b"return float4(vColor.zyx, "))
            put("gfx/models/zz_made/zz_deep.mesh", levelled(read(meshes[2]), 5))
            put("gfx/entities/zz_made.gfx", MESHES.encode())
            put("gfx/entities/zz_made.asset", ENTITIES.encode())
    shutil.copytree(stacks / "vanilla", user)
    (user / "mod").mkdir(exist_ok=True)
    (user / "mod/look.mod").write_text(f'name="a look"\npath="{"" if os.name == "nt" else "Z:"}{mod.resolve().as_posix()}"\nsupported_version="1.*"\n', encoding="utf-8")
    if name not in VISUAL:
        (user / "dlc_load.json").unlink()
        (user / "dlc_load.json").write_text('{"enabled_mods":["mod/look.mod"],"disabled_dlcs":[]}', encoding="utf-8")
    return user
