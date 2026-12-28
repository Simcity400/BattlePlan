"""flag.py PROGRAM GAME USER: the flag that the panel shows, asked of the recorder's helper, against the game's own file, which is read here apart. GAME and USER are copies.

The first question of a game mounts its content; the ones after it have to take a tenth of that at most, until the game was started anew. Runs on Windows, and under Wine as scripts/boat-run.py has it."""
import base64
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import time

program, game, user = sys.argv[1:4]
linux = os.name != "nt"
raw = pathlib.Path(game.replace("L:", f"{os.environ['WINEPREFIX']}/dosdevices/l:") if linux else game, "gfx/flags/GER_fascism.tga").read_bytes()
width, height, unit, start = raw[12] | raw[13] << 8, raw[14] | raw[15] << 8, raw[16] // 8, 18 + raw[0]
places = [start + ((height - 1 - y) * width + x) * unit for y in range(height) for x in range(width)]
wanted = b"".join(bytes((raw[at + 2], raw[at + 1], raw[at], raw[at + 3] if unit == 4 else 255)) for at in places)
good, took = True, []
known = ["XXX_none", "GER_fascism", "GER"]
with tempfile.TemporaryDirectory(dir=".") as cache:
    seen = "Z:" + os.path.abspath(cache).replace("/", "\\") if linux else os.path.abspath(cache)
    helper = subprocess.Popen([*(["wine"] if linux else []), program, "--recorder-helper"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8")
    for begun, keys, is_there in ((1, known, True), (1, known, True), (1, ["nobody"], False), (1, ["../x", "GER"], False), (2, known, True), (2, known, True)):
        order = {"flag": {"session": None, "start": begun, "keys": keys, "installation": {"game_dir": game, "user_dir": user, "cache_dir": seen, "why": None}}}
        began = time.perf_counter()
        helper.stdin.write(json.dumps(order) + "\n")
        helper.stdin.flush()
        found = json.loads(helper.stdout.readline().lstrip("\x01")).get("flag", "refused")
        took.append((time.perf_counter() - began) * 1000)
        right = found is not None and found != "refused" and (found["width"], found["height"], base64.b64decode(found["pixels"])) == (width, height, wanted) if is_there else found is None
        print(f"start {begun}", keys, "as in the file" if right and is_there else "none" if right else f"WRONG: {str(found)[:200]}", f"{took[-1]:.1f} ms", flush=True)
        good = good and right
    helper.stdin.close()
    helper.wait(60)
kept = took[1] * 10 < took[0] and took[4] > took[1] * 10 and took[5] * 10 < took[4]
print("the content is kept for the next question, and mounted anew for another start:", kept)
sys.exit(not (good and kept))
