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

seen = (lambda path: f"Z:{path}") if os.name != "nt" else str


def wine_of(folder):
    """A Wine of the part's own. All Wine programs of one prefix wait for one server with one thread, and whoever reads the
    game's files asks it so often that parts side by side stand almost still."""
    own, shared = folder / "wine", Path(os.environ.get("WINEPREFIX", Path.home() / ".wine"))
    if not own.exists() and (shared / "drive_c").is_dir():
        own.mkdir()
        for file in [*shared.glob("*.reg"), shared / ".update-timestamp"]:
            shutil.copy2(file, own)
        shutil.copytree(shared / "dosdevices", own / "dosdevices", symlinks=True)
        (own / "drive_c").symlink_to(shared / "drive_c")
    return {"WINEPREFIX": str(own)} if own.exists() else {}


def run(program, args, folder, more=()):
    home = folder / "home"
    (home / "cache").mkdir(parents=True, exist_ok=True)
    wine = os.name != "nt"
    env = dict(os.environ, LOCALAPPDATA=seen(home), APPDATA=seen(home), BATTLEPLAN_CACHE=seen(home / "cache"), WINEDLLOVERRIDES="winedbg.exe=d", **(wine_of(folder) if wine else {}), **dict(more))
    with open(folder / "said.txt", "wb") as told:
        done = subprocess.run([*(["wine"] if wine else []), str(program), *map(str, args)], cwd=folder, env=env, stdin=subprocess.DEVNULL, stdout=told, stderr=told)
    said = (folder / "said.txt").read_text(encoding="utf-8", errors="replace")
    lines = [line for line in said.splitlines() if line.strip() and "fixme:" not in line and "err:" not in line and "wine:" not in line]
    print(f"  {Path(program).name} {args[0]}: exit {done.returncode} {' | '.join(lines[-3:])[:600]}", flush=True)
    return done.returncode


def differences(name, theirs, ours):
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


def mounted(stack, folder):
    """The arguments that name a stack to both programs; a made one is made first."""
    user, names = f"{DATA}/stacks/{stack}", "campaign" if stack == "campaign" else "vanilla"
    if stack.startswith("made"):
        own = folder / "stack"
        if not own.exists():
            made.main(HERE / DATA / "game", own, int(stack[4:]))
            text = (own / "mod/made.mod").read_text()
            (own / "mod/made.mod").write_text(text.replace(f'path="{(own / "files").as_posix()}"', f'path="{seen(own / "files")}"'))
        user = seen(own)
    return ["--game", f"{DATA}/game", "--user", user, "--cache", seen(folder / "cache")], [f"{DATA}/game", user, seen(folder / "cache-ours"), f"{DATA}/work/C3/names", names]


def hours_of(recording):
    return f"{DATA}/reference/inputs/{recording}.battleplan", HERE / f"{'campaign' if recording.startswith('long') else recording}.300.txt"


def theirs(rust, part, folder):
    """The Rust side's answers, into the folder's `rust`."""
    kind, *words = part.split(":")
    if kind == "pure":
        return run(rust, ["sound", "pure", "--seed", words[0], "--count", words[1], "--out", "rust"], folder)
    place, _ = mounted(words[0], folder)
    if kind == "files":
        return run(rust, ["sound", "files", *place, "--part", words[1], "--out", "rust"], folder)
    if kind == "play":
        return run(rust, ["sound", "play", *place, "--seed", words[1], "--count", words[2], "--out", "rust"], folder)
    if kind == "hours":
        recording, hours = hours_of(words[1])
        return run(rust, ["sound", "hours", recording, "--hours", seen(hours), *place, "--part", words[2], "--out", "rust"], folder)
    if kind == "app":
        (folder / "rust").mkdir()
        for name in ("tape", "log"):
            shutil.copyfile(HERE / words[1] / f"app.{name}", folder / f"rust/play.{name}")
        return 0
    sys.exit(f"no part called {kind}")


def answers(ours, part, folder, to):
    """Our answers behind the same inputs, into `to`: pairs of files that have to be equal, or none when the program ended."""
    kind, *words = part.split(":")
    out, rust = seen(to), "rust"
    if kind == "pure":
        return [] if run(ours, ["pure", "rust/pure.txt", f"{out}/ours.txt"], folder) else [("rust/pure.txt", "ours.txt")]
    _, mount = mounted(words[0], folder)
    if kind == "files":
        return [] if run(ours, ["files", f"{out}/ours.txt", *mount, words[1]], folder) else [("rust/files.txt", "ours.txt")]
    if kind == "hours":
        return [] if run(ours, ["hours", "rust/hours.txt", f"{out}/ours.txt", *mount, hours_of(words[1])[0]], folder) else [("rust/hours.txt", "ours.txt")]
    more = ["app"] if kind == "app" else []
    return [] if run(ours, ["tape", "rust/play.tape", f"{out}/ours.tape", *mount, f"{out}/ours.log", *more], folder) else [("rust/play.tape", "ours.tape"), ("rust/play.log", "ours.log")]


def judge(ours, inputs, to):
    """The first of the kept parts in which this program differs or ends, for `wrong.py`."""
    for folder in sorted(inputs.iterdir()):
        to.mkdir()
        part = (folder / "part.txt").read_text()
        pairs = answers(ours, part, folder, to)
        differs = not pairs or any((folder / rust).read_bytes() != (to / own).read_bytes() for rust, own in pairs)
        shutil.rmtree(to)
        if differs:
            return part + ("" if pairs else " (the program ended)")
    return None


def cost(rust, ours, stack, recording, rounds, folder):
    place, mount = mounted(stack, folder)
    path, hours = hours_of(recording)
    taken, bad = {}, 0
    for at in range(rounds):
        bad += bool(run(rust, ["sound", "cost", path, "--hours", seen(hours), *place, "--seed", "9", "--count", "1500", "--out", f"rust{at}"], folder)
                    or run(ours, ["cost", f"rust{at}/play.tape", f"ours{at}.txt", *mount, path, seen(hours)], folder))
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
    return bad


def main():
    rust, ours = (word if word.startswith(DATA) else Path(word).absolute() for word in sys.argv[1:3])
    bad = 0
    for part in sys.argv[3:]:
        folder = Path.cwd() / part.replace(":", "_").replace("/", "of")
        folder.mkdir()
        print(part, flush=True)
        if part.startswith("cost:"):
            _, stack, recording, rounds = part.split(":")
            bad += cost(rust, ours, stack, recording, int(rounds), folder)
        else:
            (folder / "part.txt").write_text(part)
            pairs = [] if theirs(rust, part, folder) else answers(ours, part, folder, folder)
            bad += not pairs
            for one, own in pairs:
                bad += differences(f"{part} {Path(own).suffix[1:]}", folder / one, folder / own)
        if not bad and not os.environ.get("KEEP"):
            shutil.rmtree(folder)
    print("0 differ" if not bad else f"DIFFERENT: {bad}")
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
