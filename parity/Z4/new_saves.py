"""Makes the saves that the game tests load: a new campaign of the plain game, without mods and with every DLC of the copy. The
game opens a save only with the same DLC, so make them again when the copy gets another one.

    python tools/blood.py ticket game --why "new saves" -- python parity/Z4/new_saves.py --game HOI4.EXE --profiles DIR --out DIR --cli battleplan-cli.exe --players parity_z4.exe [--tag USA] [--months 2] [--stack DIR --allowed 'WHO, WHEN']

--stack makes them with the mods of a stack instead (dlc_load.json and mod/*.mod): a save opens only with the mods that it was made with. They are called modded_TAG_1 and so on. The user allows game tests with plain
saves only, so --allowed says who allowed this one, and when.

The game starts by itself into the campaign (-start_tag). The console then hands every country to the computer (`observe`), and the
game's own memory has to say that it worked (`game.py`, let_the_computer_play). Then the game plays at top speed and saves at the
start of each month; the script ends it when the wanted number of saves is there. A save doesn't keep that the computer plays every
country: `game.py` types the word again after each load. The user's own folder is not even read."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
MENU = 50_000_000
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))
import game as first_runs


def profile_in(profiles, tag, stack=None, allowed=None):
    """A fresh user folder: no mods or those of a stack, a window without sound, a save at the start of each month."""
    number = 1
    while (folder := profiles / f"saves{tag}{number}").exists():
        number += 1
    (folder / "save games").mkdir(parents=True)
    settings = (HERE / "user" / "settings.txt").read_text(encoding="utf-8").replace('autosave="NEVER"', 'autosave="MONTHLY"')
    (folder / "settings.txt").write_text(settings, encoding="utf-8")
    shutil.copy(HERE / "user" / "pdx_settings.txt", folder)
    (folder / "dlc_load.json").write_text(json.dumps(first_runs.PLAIN), encoding="utf-8")
    if stack:
        print(f"with mods, allowed by {allowed}: {', '.join(first_runs.with_stack(folder, stack, allowed))}", flush=True)
    return folder


def picture(asked, folder, game, name):
    name = f"{folder.name}-{time.strftime('%H%M%S')}-{name}"
    subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", ROOT / "tools" / "smoke.ps1", "-Action", "Screenshot", "-GameExe", asked.game, "-UserDirectory", folder,
                    "-GameId", str(game), "-Out", str(asked.out / name), "-CaptureRoot", str(asked.out), "-BinaryDirectory", str(asked.cli.parent)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=60, check=False)
    print(f"picture {asked.out / name}", flush=True)


class Clock:
    """The game's own clock as today's command line reads it, or None while no campaign is on the screen: the hour stands there
    already while the graphics load, and a word typed then is lost. The menu stands at hour 43,808,760, and 1936 begins at 60,759,371;
    MENU lies between them."""

    def __init__(self, cli, process):
        self.program = subprocess.Popen([str(cli), "dev", "clock", "--pid", str(process)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        if not json.loads(self.program.stdout.readline())["ready"]:
            sys.exit("the game's clock can't be read")

    def now(self):
        self.program.stdin.write("\n")
        self.program.stdin.flush()
        line = self.program.stdout.readline()
        clock = json.loads(line)["clock"] if line else None
        return clock if clock and clock.get("eye") and clock["hour"] > MENU else None


def tell(asked, folder, game, action, *words):
    done = subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", ROOT / "tools" / "smoke.ps1", "-Action", action, "-GameExe", asked.game, "-UserDirectory", folder,
                           "-GameId", str(game), "-CaptureRoot", str(asked.out), "-BinaryDirectory", str(asked.cli.parent), *words], capture_output=True, text=True, timeout=120, check=False)
    print(f"{action} {' '.join(words)}: {done.returncode} {(done.stdout + done.stderr).strip()[-400:]}", flush=True)
    return done.returncode == 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("--game", "--profiles", "--out", "--cli", "--players"):
        parser.add_argument(name, type=Path, required=True)
    parser.add_argument("--tag", default="USA")
    parser.add_argument("--months", type=int, default=2)
    parser.add_argument("--limit", type=float, default=40)
    parser.add_argument("--stack", type=Path)
    parser.add_argument("--allowed")
    asked = parser.parse_args()
    if asked.stack and not (asked.allowed or "").strip():
        sys.exit("--stack needs --allowed 'WHO, WHEN': the user allows game tests with plain saves only.")
    asked.out, asked.cli, asked.game = asked.out.resolve(), asked.cli.resolve(), asked.game.resolve()
    asked.out.mkdir(parents=True, exist_ok=True)
    folder = profile_in(asked.profiles.resolve(), asked.tag, asked.stack, asked.allowed)
    job = first_runs.ends_with_us()
    game = job.start([str(asked.game.resolve()), "--gdpr-compliant", f"-userdir={folder}", "-debug", f"-start_tag={asked.tag}", "-historical"],
                     cwd=asked.game.resolve().parent, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    print(f"started process {game.pid} with {folder}", flush=True)
    began, looked, seen, kept = time.monotonic(), 0, {}, []
    try:
        clock = None
        while not (clock and clock.now()):
            if game.poll() is not None:
                sys.exit(f"the game ended by itself with {game.returncode}")
            if time.monotonic() - began > 900:
                picture(asked, folder, game.pid, "stuck.png")
                sys.exit("no campaign after a quarter of an hour")
            time.sleep(3)
            clock = clock or (Clock(asked.cli, game.pid) if time.monotonic() - began > 20 else None)
        print(f"{time.monotonic() - began:.0f} s: the campaign is there, {clock.now()}", flush=True)
        time.sleep(8)
        picture(asked, folder, game.pid, "begun.png")
        keys = first_runs.Game(game.pid)
        if not keys.find_window():
            sys.exit("the game has no window")
        base = next(base for name, base, _ in keys.modules() if name.lower() == "hoi4.exe")

        def who():
            asks = subprocess.run([str(asked.players), "players", str(asked.game), str(game.pid), str(base)], capture_output=True, text=True, timeout=300, check=False)
            return first_runs.Observing(asks.stdout or asks.stderr)

        plays = first_runs.let_the_computer_play(who, lambda word: tell(asked, folder, game.pid, "Console", "-Text", word), keys.key)
        print(plays.said, flush=True)
        if not plays.alone:
            picture(asked, folder, game.pid, "players.png")
            sys.exit("the computer doesn't play every country")
        for _ in range(12):
            if clock.now()["speed"] == first_runs.TOP_SPEED:
                break
            keys.key(first_runs.PLUS)
            time.sleep(0.4)
        if clock.now()["paused"]:
            keys.key(first_runs.SPACE)
        time.sleep(8)
        picture(asked, folder, game.pid, "observing.png")
        print(f"now {clock.now()}", flush=True)
        while len(kept) < asked.months:
            if game.poll() is not None:
                sys.exit(f"the game ended by itself with {game.returncode}")
            for save in sorted((folder / "save games").glob("*.hoi4")):
                held = (save.stat().st_size, save.stat().st_mtime_ns)
                if held[0] > 1_000_000 and seen.get(save.name) == held and held not in kept:
                    kept.append(held)
                    target = asked.out / f"{'modded' if asked.stack else 'plain'}_{asked.tag}_{len(kept)}.hoi4"
                    shutil.copy(save, target)
                    print(f"{time.monotonic() - began:.0f} s: {save.name}, {held[0]} bytes, kept as {target}", flush=True)
                seen[save.name] = held
            if time.monotonic() - began > 60 * asked.limit:
                picture(asked, folder, game.pid, "stuck.png")
                sys.exit("the time is over")
            if time.monotonic() - looked > 120:
                looked = time.monotonic()
                picture(asked, folder, game.pid, "now.png")
            time.sleep(4)
    finally:
        job.terminate()
    print(f"done, {len(kept)} saves")


if __name__ == "__main__":
    main()
