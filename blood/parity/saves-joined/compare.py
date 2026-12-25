"""Runs `dev oracle` of the Rust app and ours on the same recordings and saves, on Boat.

    python blood/parity/saves-joined/compare.py OURS WORK CASE ..      OURS: parity_saves_joined.exe, or - for the Rust app alone
        CASE: NAME=RECORDING,SAVE,STACK    RECORDING and SAVE below captures/saves-joined, STACK below stacks
    BASE=NAME before a case's files (NAME=BASE:RECORDING,SAVE,STACK): judge.py also says which groups Rust's report has changed against WORK/BASE.rust.
    With --final WHY it is the run that is reported.
"""
import argparse
import pathlib
import subprocess
import sys

DATA = "L:/battleplan-blood"
RUST = "reference/programs/19f46a0997"
BOAT = "C:/Users/aaugu/battleplan-blood/scripts/boat-run.py"

parser = argparse.ArgumentParser()
parser.add_argument("ours")
parser.add_argument("work", type=pathlib.Path)
parser.add_argument("cases", nargs="+")
parser.add_argument("--rust", choices=("run", "kept"), default="run", help="kept: Rust's reports lie in WORK from an earlier run")
parser.add_argument("--lanes", type=int, default=2, help="commands at once; the cases of a lane run one after the other with one cache of the game files' hashes")
parser.add_argument("--final")
asked = parser.parse_args()
asked.work.mkdir(parents=True, exist_ok=True)
here = pathlib.Path(__file__).resolve().parent
send, commands = [here / "judge.py"], []
if asked.ours != "-":
    send.append(pathlib.Path(asked.ours))
for case in asked.cases:
    name, files = case.split("=")
    base, _, files = files.rpartition(":")
    recording, save, stack = files.split(",")
    given = f"{DATA}/captures/saves-joined/{recording} {DATA}/captures/saves-joined/{save} --game-dir {DATA}/game --user-dir {DATA}/stacks/{stack}"
    steps = []
    if asked.rust == "run":
        steps.append(f"(BATTLEPLAN_CACHE=co-r wine {DATA}/{RUST}/battleplan-cli.exe dev oracle {given} > {name}.rust 2> {name}.rust-err; cat {name}.rust-err)")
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
subprocess.run([sys.executable, BOAT, "--send", *map(str, send), "--data", RUST, "mods/3747646769", "mods/bpnaval", "--cache", "co-*", "--fetch", *fetch, "--to", str(asked.work),
                *(["--final", asked.final, "--minutes", "30"] if asked.final else []), "--", *lanes])
