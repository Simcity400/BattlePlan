"""`dev finalize` and `dev inspect` of the Rust recorder and of ours, from the same session.

    python dev.py NAME ..      on Windows, beside rooms.py, q5_session.exe, q5.exe, r3.exe, q1.exe and battleplan-recorder.exe

Every program gets a LOCALAPPDATA and an APPDATA of its room, so nothing of the user's is read or written."""
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys

import rooms

SMALL = {"main7": ("main7", rooms.UUID, "whole"), "fixture8": ("fixture8", "hours=40", "whole"), "open": ("fixture8", "hours=30", "open", "whole"), "loads": ("fixture8", "hours=45", "loads=20,8", "whole")}
PROGRAMS = {"r": "battleplan-recorder.exe", "o": "q1.exe"}


def dev(who, room, *words):
    top = pathlib.Path(room).absolute()
    env = {**os.environ, "LOCALAPPDATA": str(top / "local"), "APPDATA": str(top / "roaming")}
    done = subprocess.run([os.path.abspath(PROGRAMS[who]), "dev", *map(str, words)], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8", errors="replace", env=env)
    said = [line.replace(str(top), "ROOM").replace(top.as_posix(), "ROOM").replace("\\", "/") for line in (done.stdout + done.stderr).splitlines()]
    return [f"exit {done.returncode}", *said]


def plain(lines):
    """Without what is meant to differ: the line of JSON behind the Rust program's answers (its program adds it, the command does not), the times,
    the folders file that it makes, paths written with \\\\?\\, and our findings, which are one revision and some tables more."""
    out = []
    for line in lines:
        if line.startswith(("finalize_s=", "Campaign ", '{"command":"dev ', "/local/", 'form "finding.', "records cursors", "  revision ", "named ")):
            continue
        if re.match(r"run \d+ form finding\.", line):
            continue
        line = re.sub(r" tables \d+ ", " ", line)
        out.append(re.sub(r"/(dev-\w+)-[ro]/", r"/\1/", line.replace("\\\\", "/").replace("//?/", "")))
    return out


def main(names):
    good = True
    for name in names:
        source, *options = SMALL[name]
        base = f"dev-{name}"
        shutil.rmtree(base, ignore_errors=True)
        os.makedirs(base)
        print(*rooms.run(rooms.RUST, "made", f"{rooms.INPUTS}{source}.battleplan", base, *options), flush=True)
        told = {}
        for who in "ro":
            room = f"{base}-{who}"
            shutil.rmtree(room, ignore_errors=True)
            shutil.copytree(base, room)
            for folder in ("recordings", "local", "roaming"):
                os.makedirs(f"{room}/{folder}")
            config = pathlib.Path(room, "session-1/bin/collector.json")
            held = json.loads(config.read_text(encoding="utf-8"))
            held["replay_dir"] = str(pathlib.Path(room, "recordings").absolute())
            config.write_text(json.dumps(held), encoding="utf-8")
            session = pathlib.Path(room, "session-1").absolute()
            said = dev(who, room, "finalize", session, "--out", pathlib.Path(room, "recordings").absolute())
            again = dev(who, room, "finalize", session, "--out", pathlib.Path(room, "recordings").absolute())
            path = rooms.recordings(room)[0] if rooms.recordings(room) else None
            told[who] = (said + ["-- again"] + again, rooms.run(rooms.RUST, "room", room), path)
        wrong = rooms.differing(plain(told["o"][0]), plain(told["r"][0]), 12) + rooms.differing(plain(told["o"][1]), plain(told["r"][1]), 12)
        if told["o"][2] and told["r"][2]:
            wrong += rooms.differing(plain(rooms.digests(told["o"][2])), plain(rooms.digests(told["r"][2])))
            # The same file, told by both.
            one, two = dev("o", f"{base}-o", "inspect", told["r"][2]), dev("r", f"{base}-r", "inspect", told["r"][2])
            wrong += rooms.differing(plain(one), plain(two), 12)
            print(f"inspect: {len(two)} lines")
        good = good and not wrong
        print(f"finalize {name}: {'DIFFERS' if wrong else '0 differ'}; {len(told['r'][0])} lines, {len(told['r'][1])} about the room")
        print("\n".join(wrong), end="\n" if wrong else "", flush=True)
    return good


if __name__ == "__main__":
    sys.exit(0 if main(sys.argv[1:]) else 1)
