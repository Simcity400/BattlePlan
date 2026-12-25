"""pass.py PROGRAM RECORDING DIGESTS: the pass after play over a copy of one recording of ours, by the recorder's own helper, on Windows itself.

Wine refuses to put a new file in the place of an open one, to the Rust recorder as well ("Access denied"), and no recorder may run beside a person's own. So the helper gets the
order that the recorder would give it. DIGESTS is r3.exe (Q5's comparison), which tells every cell of a recording. A second pass has to find nothing to do."""
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

program, recording, digests = map(pathlib.Path, sys.argv[1:4])


def cells(path):
    """Without the revision, and without how many tables there are: the pass adds findings."""
    lines = subprocess.run([digests, "digests", path.as_posix()], capture_output=True, text=True, check=True).stdout.splitlines()
    return {re.sub(r" tables \d+ ", " ", line) for line in lines if not line.startswith("file format ")}


with tempfile.TemporaryDirectory(dir=recording.parent) as room:
    room = pathlib.Path(room)
    copy = room / recording.name
    shutil.copy2(recording, copy)
    env = {**os.environ, "LOCALAPPDATA": str(room / "local"), "APPDATA": str(room / "roaming"), "BATTLEPLAN_CACHE": str(room / "cache")}
    order = {"treat": {"path": str(copy), "installation": {"game_dir": "", "user_dir": "", "cache_dir": str(room / "cache"), "why": "nobody looked for a game"}}}
    told = []
    for _ in range(2):
        helper = subprocess.Popen([program, "--recorder-helper"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8", env=env)
        helper.stdin.write(json.dumps(order) + "\n")
        helper.stdin.flush()
        told.append(json.loads(helper.stdout.readline().lstrip("\x01"))["treated"])
        helper.stdin.close()
        helper.wait(60)
    print("told:", *told)
    before, after = cells(recording), cells(copy)
    lost = sorted(one for one in before - after if not one.startswith('named "format.settled"'))
    print(f"{recording.stat().st_size} to {copy.stat().st_size} bytes; {len(before)} digests before, {len(after)} after; lost: {lost[:8]}; new: {sorted(after - before)[:8]}")
    print("left beside it:", [one.name for one in room.iterdir() if one.name != copy.name], "| its date is kept:", int(copy.stat().st_mtime) == int(recording.stat().st_mtime))
    sys.exit(bool(lost) or told[1] != "already")
