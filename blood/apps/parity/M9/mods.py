"""Visual mods over the plain game that spoil models or change them. `spoilt` breaks files, so that both sides have to fall back to the
recording's own; `odd` is sound but unlike the game's: other scales, states and shaders."""
import os
from pathlib import Path
import shutil

MADE = ("spoilt", "odd")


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
    else:
        for path in meshes[::9]:
            put(path, read(meshes[(meshes.index(path) + 4) % len(meshes)]))
        for path in moves[::9]:
            put(path, read(moves[(moves.index(path) + 5) % len(moves)]))
    shutil.copytree(stacks / "vanilla", user)
    (user / "mod").mkdir(exist_ok=True)
    (user / "mod/look.mod").write_text(f'name="a look"\npath="{"" if os.name == "nt" else "Z:"}{mod.resolve().as_posix()}"\nsupported_version="1.*"\n', encoding="utf-8")
    return user
