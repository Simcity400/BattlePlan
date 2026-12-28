"""Runs `dev oracle` of the Rust app and ours on the same recordings and saves, on Boat.

    python parity/saves-joined/compare.py OURS WORK CASE ..      OURS: parity_saves_joined.exe, or - for the Rust app alone
        CASE: NAME=RECORDING,SAVE,STACK    RECORDING and SAVE below captures/saves-joined or whole, STACK below stacks; more arguments of the command behind a
        fourth comma. The word "refusals" stands for a dozen questions that both refuse.
    BASE=NAME before a case's files (NAME=BASE:RECORDING,SAVE,STACK): judge.py also says which groups Rust's report has changed against WORK/BASE.rust.
    With --final WHY it is the run that is reported.
"""
import argparse
import os
import pathlib
import re
import subprocess
import sys

DATA = os.environ.get("BATTLEPLAN_PARITY_DATA", ".")
RUST = "reference/programs/19f46a0997"

parser = argparse.ArgumentParser()
parser.add_argument("ours")
parser.add_argument("work", type=pathlib.Path)
parser.add_argument("cases", nargs="+")
parser.add_argument("--rust", choices=("run", "kept"), default="run", help="kept: Rust's reports lie in WORK from an earlier run")
parser.add_argument("--lanes", type=int, default=2, help="commands at once; the cases of a lane run one after the other with one cache of the game files' hashes")
parser.add_argument("--final")
parser.add_argument("--boat", default=os.environ.get("BOAT_RUN"), help="path of boat-run.py (defaults to BOAT_RUN)")
asked = parser.parse_args()
if not asked.boat:
    parser.error("pass --boat or set BOAT_RUN to the path of boat-run.py")
REFUSED = ["hour=day.battleplan,eng.txt,uk,--hour 5", "words=day.battleplan,eng.txt,uk,--hour x", "branch=day.battleplan,eng.txt,uk,--branch 99", "minus=day.battleplan,eng.txt,uk,--branch -1",
           "twice=day.battleplan,eng.txt,uk,--branch 1 --branch 1", "open=day.battleplan,eng.txt,uk,--branch", "unknown=day.battleplan,eng.txt,uk,--fast 1", "help=day.battleplan,eng.txt,uk,-h",
           f"binary=day.battleplan,{DATA}/captures/z6/saves/ENG_1939_08_14_12.hoi4,uk", "campaign=day.battleplan,ire.txt,uk", "never=day.battleplan,eng-1942.txt,uk", "gap=day.battleplan,eng-1942.txt,uk,--branch 1",
           f"version={DATA}/reference/inputs/fixture8.battleplan,{DATA}/captures/c4/early.txt,uk", "folder=day.battleplan,eng.txt,vanilla", "country=paused.battleplan,eng.txt,uk,--recounted-country XXX"]
asked.cases = [case for one in asked.cases for case in (REFUSED if one == "refusals" else [one])]
asked.work.mkdir(parents=True, exist_ok=True)
here = pathlib.Path(__file__).resolve().parent
send, commands = [here / "judge.py"], []
if asked.ours != "-":
    send.append(pathlib.Path(asked.ours))
for case in asked.cases:
    name, files = case.split("=")
    base = files.split(":")[0] if re.match(r"\w\w+:", files) else ""
    files = files[len(base) + 1:] if base else files
    recording, save, stack, *more = files.split(",")
    recording, save = (one if one.startswith(DATA + "/") or pathlib.PureWindowsPath(one).is_absolute() or pathlib.PurePosixPath(one).is_absolute() else f"{DATA}/captures/saves-joined/{one}" for one in (recording, save))
    given = f"{recording} {save} --game-dir {DATA}/game --user-dir {DATA}/stacks/{stack} {' '.join(more)}".strip()
    steps = []
    if asked.rust == "run":
        steps.append(f"(BATTLEPLAN_CACHE=co-r wine {DATA}/{RUST}/battleplan-recorder.exe dev oracle {given} > {name}.rust 2> {name}.rust-err; cat {name}.rust-err)")
    else:
        send.append(asked.work / f"{name}.rust")
    if asked.ours != "-":
        steps.append(f"(BATTLEPLAN_CACHE=co-o ./{pathlib.Path(asked.ours).name} {given} > {name}.ours 2> {name}.ours-err; head -c 2000 {name}.ours-err)")
        steps.append(f"python3 judge.py {name}.rust {name}.ours{f' {base}.rust' if base else ''}")
        if base and asked.work / f"{base}.rust" not in send:
            send.append(asked.work / f"{base}.rust")
    commands.append("; ".join(steps))
lanes = ["; ".join(commands[lane::asked.lanes]).replace("=co-r ", f"=co-r{lane} ").replace("=co-o ", f"=co-o{lane} ") for lane in range(min(asked.lanes, len(commands)))]
names = [case.split("=")[0] for case in asked.cases]
fetch = [f"{name}.{side}" for name in names for side in (("rust", "ours") if asked.ours != "-" else ("rust",))]
subprocess.run([sys.executable, asked.boat, "--send", *map(str, send), "--data", RUST, "mods/3747646769", "mods/bpnaval", "--cache", "co-*", "--fetch", *fetch, "--to", str(asked.work),
                *(["--final", asked.final, "--minutes", "30"] if asked.final else []), "--", *lanes])
