#!/usr/bin/env python3
"""Runs a Windows program in a copy of Proton, on Linux, with the environment that Proton's own script gives a game (`runinprefix`), but
without Steam and without starting that script each time.

    LX1_PROTON=DIR LX1_PREFIX=DIR python3 proton.py PROGRAM.exe ARGUMENT..

LX1_PROTON is a copy, for Proton writes into its own folder. LX1_PREFIX is made on the first run; a prefix of the user's is never named here.
As a program of its own it serves play.py: `--wine proton.py`."""
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys

PROTON, PREFIX = (Path(os.environ[name]).resolve() for name in ("LX1_PROTON", "LX1_PREFIX"))
KEPT = PREFIX / "lx1-environment.json"


def learn():
    """Lets the script make the prefix, which only its word `run` does (it answers with an error, for there is no Steam here), and keeps the environment it would start a program with."""
    (PREFIX / "steam").mkdir(parents=True, exist_ok=True)
    os.environ.update(STEAM_COMPAT_DATA_PATH=str(PREFIX), STEAM_COMPAT_CLIENT_INSTALL_PATH=str(PREFIX / "steam"), SteamAppId="0", SteamGameId="0", WINEDEBUG="-all")
    os.environ.pop("DISPLAY", None)
    subprocess.run([sys.executable, str(PROTON / "proton"), "run", "cmd", "/c", "exit"], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    if not (PREFIX / "pfx" / "drive_c" / "windows" / "system32" / "kernel32.dll").exists():
        sys.exit("Proton made no prefix")
    before, real = dict(os.environ), subprocess.call

    def call(command, **more):
        if "nothing-to-run" not in command:
            return real(command, **more)
        found = {name: value for name, value in more["env"].items() if before.get(name) != value or name.startswith("WINE")}
        KEPT.write_text(json.dumps(found, indent=1), encoding="utf-8")
        return 0

    subprocess.call = call
    sys.path.insert(0, str(PROTON))
    sys.argv = [str(PROTON / "proton"), "runinprefix", "nothing-to-run"]
    try:
        runpy.run_path(sys.argv[0], run_name="__main__")
    except SystemExit:
        pass


if __name__ == "__main__":
    asked = sys.argv[1:]
    if not KEPT.is_file():
        learn()
    environment = {**os.environ, **json.loads(KEPT.read_text(encoding="utf-8"))}
    environment.pop("DISPLAY", None)
    wine = str(PROTON / "files" / "bin" / "wine64")
    os.execve(wine, [wine, *asked], environment)
