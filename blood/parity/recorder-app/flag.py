"""flag.py PROGRAM GAME USER: the flag that the panel shows, asked of the recorder's helper, against the game's own file, which is read here apart. GAME and USER are copies."""
import base64
import json
import pathlib
import subprocess
import sys
import tempfile

program, game, user = sys.argv[1:4]
raw = pathlib.Path(game, "gfx/flags/GER_fascism.tga").read_bytes()
width, height, unit, start = raw[12] | raw[13] << 8, raw[14] | raw[15] << 8, raw[16] // 8, 18 + raw[0]
places = [start + ((height - 1 - y) * width + x) * unit for y in range(height) for x in range(width)]
wanted = b"".join(bytes((raw[at + 2], raw[at + 1], raw[at], raw[at + 3] if unit == 4 else 255)) for at in places)
good = True
with tempfile.TemporaryDirectory() as cache:
    helper = subprocess.Popen([program, "--recorder-helper"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8")
    for keys, is_there in ((["XXX_none", "GER_fascism", "GER"], True), (["nobody"], False), (["../x", "GER"], False)):
        order = {"flag": {"session": None, "keys": keys, "installation": {"game_dir": game, "user_dir": user, "cache_dir": cache, "why": None}}}
        helper.stdin.write(json.dumps(order) + "\n")
        helper.stdin.flush()
        found = json.loads(helper.stdout.readline().lstrip("\x01")).get("flag", "refused")
        right = found is not None and found != "refused" and (found["width"], found["height"], base64.b64decode(found["pixels"])) == (width, height, wanted) if is_there else found is None
        print(keys, "as in the file" if right and is_there else "none" if right else f"WRONG: {str(found)[:200]}")
        good = good and right
    helper.stdin.close()
    helper.wait(60)
sys.exit(not good)
