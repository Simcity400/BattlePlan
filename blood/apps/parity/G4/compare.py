"""Compares unit G4 with the Rust app's own sound code: one part, both programs, in a folder of its own.

usage: compare.py RUST OURS PART ..
RUST is `reference` of branch blood/G4-reference (python tools/boat.py build --release -p reference --bin reference --out DIR), OURS is
`python tools/blood.py build parity_g4.main -o OURS`. DATA below holds `game`, `stacks/NAME`, `reference/inputs` and `work/C3/names`; where
Wine runs both programs, a link of that name lies beside this script. PART is one of
  pure:SEED:COUNT                samples of files and devices, made up
  files:STACK:K/N                every sound and every song of a stack, the K-th of N parts
  play:STACK:SEED:PICTURES       playback that nobody played, over the stack's own sounds and songs
  hours:STACK:RECORDING:K/N      battles, what is heard of them, and the songs' chances at the recording's 300 hours
  cost:STACK:RECORDING:ROUNDS    what each step costs, both programs in turn; a table, never a fault
  app:STACK:FOLDER               a tape and a log that the app itself wrote (app.tape, app.log)
STACK is vanilla, campaign, uk or madeSEED: a mod that made.py makes from the game's files.
A line that differs is a fault. `pure`: weights, balance and ramps are only copied, the playback shows them."""
from collections import Counter
import itertools
import os
from pathlib import Path
import shutil
import subprocess
import sys

HERE = Path(__file__).absolute().parent
DATA = os.environ.get("BATTLEPLAN_PARITY_DATA", "L:/battleplan-blood")
sys.path.insert(0, str(HERE))
import made

NOT_OURS = ("weights ", "balance ", "ramp ")


def run(program, args, folder, more=()):
    home = folder / "home"
    (home / "cache").mkdir(parents=True, exist_ok=True)
    wine = os.name != "nt"
    seen = (lambda path: f"Z:{path}") if wine else str
    env = dict(os.environ, LOCALAPPDATA=seen(home), APPDATA=seen(home), BATTLEPLAN_CACHE=seen(home / "cache"), **dict(more))
    done = subprocess.run([*(["wine"] if wine else []), str(program), *map(str, args)], cwd=folder, env=env, capture_output=True)
    said = done.stderr.decode(errors="replace")
    lines = [line for line in said.splitlines() if line.strip() and "fixme:" not in line and "err:" not in line and "wine:" not in line]
    print(f"  {Path(program).name} {args[0]}: exit {done.returncode} {' | '.join(lines[-3:])[:600]}", flush=True)
    return done.returncode


def differences(name, theirs, ours, skipped=()):
    count, kinds, shown = 0, Counter(), 0
    with open(theirs, encoding="utf-8", errors="surrogateescape", newline="\n") as a, open(ours, encoding="utf-8", errors="surrogateescape", newline="\n") as b:
        lines = 0
        for number, (x, y) in enumerate(itertools.zip_longest(a, b), 1):
            lines += 1
            if x == y:
                continue
            count += 1
            kinds[(x or y).split(" ", 1)[0]] += 1
            if shown < 6:
                shown += 1
                print(f"    line {number}\n      Rust  {(x or '(nothing)').rstrip()[:300]!a}\n      Blood {(y or '(nothing)').rstrip()[:300]!a}")
    print(f"  {name}: {count} of {lines} lines differ {dict(kinds) if kinds else ''}", flush=True)
    return count + (lines == 0)


def main():
    rust, ours = (word if word.startswith(DATA) else Path(word).absolute() for word in sys.argv[1:3])
    data = DATA
    root = Path.cwd()
    bad = 0
    for part in sys.argv[3:]:
        kind, *words = part.split(":")
        folder = root / part.replace(":", "_").replace("/", "of")
        folder.mkdir()
        print(part, flush=True)
        seen = (lambda path: f"Z:{path}") if os.name != "nt" else str
        if kind == "pure":
            failed = run(rust, ["sound", "pure", "--seed", words[0], "--count", words[1], "--out", "rust"], folder) or run(ours, ["pure", "rust/pure.txt", "ours.txt"], folder)
            bad += bool(failed) or differences(part, folder / "rust/pure.txt", folder / "ours.txt")
            shutil.rmtree(folder)
            continue
        stack, *words = words
        user, names = f"{data}/stacks/{stack}", "campaign" if stack == "campaign" else "vanilla"
        if stack.startswith("made"):
            own = folder / "stack"
            made.main(HERE / data / "game", own, int(stack[4:]))
            text = (own / "mod/made.mod").read_text()
            (own / "mod/made.mod").write_text(text.replace(f'path="{(own / "files").as_posix()}"', f'path="{seen(own / "files")}"'))
            user = seen(own)
        place = ["--game", f"{data}/game", "--user", user, "--cache", seen(folder / "cache")]
        mount = [f"{data}/game", user, seen(folder / "cache-ours"), f"{data}/work/C3/names", names]
        if kind == "files":
            failed = run(rust, ["sound", "files", *place, "--part", words[0], "--out", "rust"], folder) or run(ours, ["files", "ours.txt", *mount, words[0]], folder)
            bad += bool(failed) or differences(part, folder / "rust/files.txt", folder / "ours.txt")
        elif kind == "play":
            failed = run(rust, ["sound", "play", *place, "--seed", words[0], "--count", words[1], "--out", "rust"], folder) or run(ours, ["tape", "rust/play.tape", "ours.tape", *mount, "ours.log"], folder)
            bad += bool(failed) or differences(f"{part} calls and blocks", folder / "rust/play.tape", folder / "ours.tape") + differences(f"{part} log", folder / "rust/play.log", folder / "ours.log")
        elif kind == "hours":
            recording = f"{data}/reference/inputs/{words[0]}.battleplan"
            hours = HERE / f"{'campaign' if words[0].startswith('long') else words[0]}.300.txt"
            failed = run(rust, ["sound", "hours", recording, "--hours", seen(hours), *place, "--part", words[1], "--out", "rust"], folder) or run(ours, ["hours", "rust/hours.txt", "ours.txt", *mount, recording], folder)
            bad += bool(failed) or differences(part, folder / "rust/hours.txt", folder / "ours.txt")
        elif kind == "cost":
            recording = f"{data}/reference/inputs/{words[0]}.battleplan"
            hours = HERE / f"{'campaign' if words[0].startswith('long') else words[0]}.300.txt"
            taken = {}
            for at in range(int(words[1])):
                failed = run(rust, ["sound", "cost", recording, "--hours", seen(hours), *place, "--seed", "9", "--count", "1500", "--out", f"rust{at}"], folder) or run(ours, ["cost", f"rust{at}/play.tape", f"ours{at}.txt", *mount, recording], folder)
                bad += bool(failed)
                for side, name in (("rust", f"rust{at}/cost.txt"), ("ours", f"ours{at}.txt")):
                    for line in (folder / name).read_text().splitlines():
                        step, least, middle, most, *more = line.split()
                        taken.setdefault(step, {}).setdefault(side, []).append((int(least), int(middle), int(most), " ".join(more)))
            print(f"    {'step':18}{'Rust ms':>12}{'Blood ms':>12}{'Rust : Blood':>16}   of the rounds")
            for step, sides in taken.items():
                if len(sides) == 2:
                    middles = [[one[1] for one in sides[side]] for side in ("rust", "ours")]
                    ratios = sorted(a / max(b, 1) for a, b in zip(*middles))
                    print(f"    {step:18}{min(one[0] for one in sides['rust']) / 1e6:12.3f}{min(one[0] for one in sides['ours']) / 1e6:12.3f}{ratios[len(ratios) // 2]:16.2f}   {ratios[0]:.2f} to {ratios[-1]:.2f}  {sides['ours'][-1][3]}")
        elif kind == "app":
            for name in ("app.tape", "app.log"):
                shutil.copyfile(HERE / words[0] / name, folder / name)
            failed = run(ours, ["tape", "app.tape", "ours.tape", *mount, "ours.log", "app"], folder)
            bad += bool(failed) or differences(f"{part} calls and blocks", folder / "app.tape", folder / "ours.tape") + differences(f"{part} log", folder / "app.log", folder / "ours.log")
        else:
            sys.exit(f"no part called {kind}")
        if not bad:
            shutil.rmtree(folder)
    print("0 differ" if not bad else f"DIFFERENT: {bad}")
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
