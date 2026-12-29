"""T043. Record one winter day and photograph the same front in each of its 24 hours.

Run check with --save SAVE. Only the lead runs play under a game ticket, with
--save SAVE --game GAME --z4 KIT --profiles SCRATCH --out OUT --province ID
--below UNITS_DISTANCE_CUTOFF.
Use a plain save, a test copy of the game and the full Z4 bin_today binaries.
"""
import argparse
import ctypes
from ctypes import wintypes
import json
from pathlib import Path
import sys
import time

from PIL import ImageGrab

sys.path.insert(0, str(Path(__file__).resolve().parent / "Z4"))
import game
from play_on import head_of
from whole_game import Whole


def hours(save):
    start = head_of(save)[0]
    span = range(start + 1, start + game.DAY + 1)
    if any(game.date_of(h).split(".")[1] not in ("12", "1", "2") for h in span):
        raise game.Stop("Choose a save with a full day of northern winter ahead")
    return span


def camera(clock):
    return [clock["look_at"][0], clock["look_at"][2], clock["eye"][1]]


def check_clock(clock, hour, paused):
    if clock["hour"] != hour or bool(clock["paused"]) != paused:
        raise game.Stop(f"Expected hour {hour} paused={paused}, got {clock['hour']} paused={clock['paused']}")
    if not all(clock.get(key) for key in ("look_at", "eye", "viewport")):
        raise game.Stop("The clock did not return the camera and viewport")


def photograph(run, hour, phase):
    paused = phase == "settled"
    before = run.present()
    check_clock(before, hour, paused)
    start = time.perf_counter_ns()
    image = ImageGrab.grab(window=run.game.window)
    end = time.perf_counter_ns()
    after = run.present()
    check_clock(after, hour, paused)
    if camera(before) != camera(after) or before["viewport"] != after["viewport"]:
        raise game.Stop(f"The camera moved during {hour} {phase}")
    row = dict(hour=hour, date=game.date_of(hour), phase=phase, camera=camera(before),
               viewport=before["viewport"], started_ns=start, ended_ns=end,
               before=before, after=after, image=f"{hour}-{phase}.png")
    return image, row


def capture_day(run, span):
    # Each sample is taken at the end of its hour. Let the last hour finish too.
    with (run.out / "pictures.jsonl").open("x", encoding="utf-8") as index:
        for hour in span:
            run.doing = f"waiting for {hour}"
            run.pause(False)
            run.wait(lambda: run.hour() >= hour, 60, run.doing)
            first = photograph(run, hour, "first")
            time.sleep(0.15)
            moving = photograph(run, hour, "moving")
            run.pause(True)
            time.sleep(1)
            settled = photograph(run, hour, "settled")
            # File compression and disk writes happen only once the clock is paused.
            for image, row in (first, moving, settled):
                if not image.convert("L").getbbox():
                    raise game.Stop(f"Black frame at {row['image']}")
                image.save(run.out / row["image"])
                print(json.dumps(row), file=index, flush=True)
            run.say(f"{hour} {game.date_of(hour)} camera {settled[1]['camera']} first moving settled")
        run.pause(False)
        run.wait(lambda: run.hour() >= span.stop, 60, "the last pictured hour is sampled")
        run.pause(True)
        run.wait(lambda: (run.status().get("last_hour") or -1) >= span.stop - 1, 60, "recorder reaches the last picture")


class Winter(Whole):
    def programs(self, flavour):
        return self.made / "bin_today"

    def aim(self, delta):
        # smoke takes outer-window coordinates, also at fractional desktop scales.
        user = ctypes.windll.user32
        hwnd = wintypes.HWND(self.game.window)
        outer, client = wintypes.RECT(), wintypes.RECT()
        if not user.GetWindowRect(hwnd, ctypes.byref(outer)) or not user.GetClientRect(hwnd, ctypes.byref(client)):
            raise game.Stop("Cannot locate the game window")
        # Move the pointer out of the centre after zooming so tooltips miss the front.
        point = wintypes.POINT(client.right // (2 if delta else 8), client.bottom // 2)
        if not user.ClientToScreen(hwnd, ctypes.byref(point)):
            raise game.Stop("Cannot locate the centre of the map")
        self.powershell("smoke.ps1", "-Action", "Wheel" if delta else "Move", "-X", point.x - outer.left, "-Y", point.y - outer.top,
                        "-Delta", delta, "-GameExe", self.asked.game, "-GameId", self.game.process,
                        "-UserDirectory", self.profile, "-CaptureRoot", self.out, "-BinaryDirectory", self.programs("today"))

    def prepare(self, start):
        self.launch()
        check_clock(self.present(), start, True)
        # Clock speed 0 is the first of the game's five GAME_SPEED_SECONDS entries.
        while self.present()["speed"] > 0:
            speed = self.present()["speed"]
            self.game.key(game.MINUS)
            self.wait(lambda: self.present()["speed"] < speed, 5, "one speed step down")
        self.type_word(f"goto_province {self.asked.province}")
        time.sleep(2)
        self.say(f"Province {self.asked.province}, before zoom {camera(self.present())}")
        height = camera(self.present())[2]
        while height >= self.asked.below:
            self.aim(1)
            time.sleep(2)
            closer = camera(self.present())[2]
            if closer >= height:
                raise game.Stop(f"Cannot zoom below {height} at province {self.asked.province}")
            height = closer
        self.aim(0)
        check_clock(self.present(), start, True)
        self.say(f"After zoom {camera(self.present())}")
        self.say(f"Inspect {self.picture('front')} for the town, combat, figures and aircraft")


def play(args, span):
    import tickets
    if "game" not in tickets.held():
        raise game.Stop("Use python tools/blood.py ticket game --why ... -- python -B parity/winter.py play ...")
    if "-" in str(args.profiles.resolve()):
        raise game.Stop("Use a hyphen-free path for the game's private profile")
    binaries = args.z4 / "bin_today"
    for path in [args.game, args.z4 / "parity_z4.exe", binaries / "battleplan-cli.exe", binaries / "collector.dll"]:
        if not path.is_file():
            raise game.Stop(f"Missing {path}")
    ctypes.windll.user32.SetProcessDPIAware()
    # Z4 keeps its compiled programs in out. Give every run a separate writable root.
    args.runs, args.out = args.out, args.z4
    run = Winter(args)
    try:
        run.prepare(span.start - 1)
        if not run.attach("today", name="winter"):
            raise game.Stop(f"Recorder failed to start: {run.complaint()}")
        try:
            capture_day(run, span)
        finally:
            recording, _ = run.todays_ends()
        run.is_unbroken(recording, span.start, span.stop - 1)
        run.go_on()
        run.say(f"Compare {run.out / 'pictures.jsonl'} with {recording}")
    except (game.Stop, OSError) as why:
        run.say(f"Stopped during {run.doing}: {why}")
        raise
    finally:
        run.watchdog.cancel()
        run.over.set()
        run.end()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["check", "play"])
    parser.add_argument("--save", type=Path, required=True)
    for path in ("game", "z4", "profiles", "out"):
        parser.add_argument("--" + path, type=Path)
    parser.add_argument("--province", type=int)
    parser.add_argument("--below", type=float, help="zoom just inside the game's unit visibility cutoff")
    parser.add_argument("--limit", type=float, default=30, help="minutes for launch, capture and publication")
    parser.set_defaults(other_save=None)
    args = parser.parse_args()
    span = hours(args.save)
    print(f"{len(span)} hours, {span.start} to {span.stop - 1}, {game.date_of(span.start)} to {game.date_of(span.stop - 1)}")
    if args.action == "play":
        if not all([args.game, args.z4, args.profiles, args.out, args.province, args.below]):
            parser.error("play requires --game, --z4, --profiles, --out, --province and --below")
        play(args, span)


if __name__ == "__main__":
    try:
        main()
    except game.Stop as error:
        sys.exit(str(error))
