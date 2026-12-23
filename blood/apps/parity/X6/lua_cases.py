"""Writes the list of Lua cases: lua_cases.py GAME [MOD...] > LIST. GAME and MOD are folders that hold common/defines.

Every script of the folder lua is a case; so are the game's defines alone and together with each mod's."""
import pathlib
import sys

own = pathlib.Path(__file__).resolve().parent / "lua"


def case(files, name=None):
    return "\t".join(f"{name or 'common/defines/' + file.name}>{file.as_posix()}" for file in files)


def defines(folder):
    return sorted((pathlib.Path(folder) / "common" / "defines").glob("*.lua"))


lists = [case([file]) for file in sorted(own.glob("*.lua"))]
lists.append(case([own / name for name in ("data.lua", "circles.lua", "many.lua")]))
lists.append(case([own / name for name in ("count-function.lua", "count-function-again.lua", "data.lua")]))
for name in ("a name that is longer than the sixty bytes Lua keeps of a chunk name.lua", "@file.lua", "=plain", "x", "a\0b"):
    lists.append(case([own / "run-tail.lua"], name))
game = defines(sys.argv[1])
lists += [case(game)] + [case(game + defines(mod)) for mod in sys.argv[2:]]
sys.stdout.reconfigure(newline="\n")
print("\n".join(lists))
