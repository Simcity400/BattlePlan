"""Plays a plain save on into the war, without any recorder, and keeps a save at each chosen date.

    python tools/blood.py ticket game --why "saves from the war" -- python parity/Z4/play_on.py run --out OUT --runs DIR --game HOI4.EXE --save PLAIN.hoi4 --saves DIR --profiles DIR
        OUT is that of `game.py build` (its bin_ship reads the clock, its parity_z4.exe says who plays; nothing of it goes into the game). Each
        run makes a folder run01, run02 .. in --runs, with result.txt. --profiles has no hyphen in its path. The same command again goes on
        from the newest save of this campaign, whether the script ended by itself, was ended, or the computer went down.
    python parity/Z4/play_on.py check      tries everything here that needs no game; standin.py plays the rest.

How a save is made: by the game itself. Its settings.txt knows the key `save_date`, once for each date (CSettings reads and writes it as key
0x34bf into the list at +0x298; the daily update 0x140e527a0 looks through the list and 0x140e42610 writes `autosave_date_YYYY_MM_DD_HH.hoi4`;
build 724a). Beside it the game saves at the start of each month (`autosave="MONTHLY"`, as new_saves.py does), into autosave.hoi4. The
monthly one is what the next run goes on from. It also stands in: when the game shouldn't take a `save_date`, the first monthly save behind
the date is kept for it. So each kept save is called after the hour that stands in the save itself, never after the date we asked for.

When the clock stands still: a pause is taken back with the space bar; a window that is in the way gets the escape key now and then; a game
that is at work (its window doesn't answer: a save, a peace conference) is left alone. After --patience seconds the game is ended and started
again from the last save, once. When no new save has come since, it would only stand there again, and the script stops and says where.
When somebody starts a recorder, which would attach to this game, the game is ended at once; it goes on from the last save when that one is gone.
The window never comes to the front, and nobody has to sit there."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import time

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parents[1] / "tools" / "blood"), str(HERE.parents[1] / "tools" / "local")]
import game as first_runs
from game import Stop, date_of
import machine
from new_saves import MENU

DATES = "1939.9.15,1940.6.15,1941.7.15,1942.6.15"
ESCAPE = 0x1B
GIB = 2 ** 30
ROOM_GIB, MEMORY_GIB = 10, 1.5
STANDS_IN_DAYS = 45
"""A monthly save stands in for a date that lies at most so long before it; one of these days always is the start of a month."""


class Trouble(Stop):
    """The game itself is gone or stands still. There is a save to go on from."""


class Over(Stop):
    """Our own time is over, whatever else is the matter."""


def hour_at(date):
    """The first hour of a day, as the game counts: the other way round of `date_of`."""
    year, month, day = map(int, date.split("."))
    lengths = (31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31)
    if not (1 <= month <= 12 and 1 <= day <= lengths[month - 1]):
        raise ValueError(f"{date} is no day of the game")
    return 24 * (365 * (year + 5000) + sum(lengths[:month - 1]) + day - 1)


def head_of(save):
    """The hour and the campaign that stand at the head of a save. The game writes both before anything else: `date` (0x284a) is a whole number."""
    with open(save, "rb") as file:
        head = file.read(4096)
    hour, campaign = re.search(rb"J\(\x01\x00\x0c\x00(.{4})", head, re.S), re.search(rb"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}", head)
    if not head.startswith(b"HOI4bin") or not hour or not campaign or struct.unpack("<i", hour[1])[0] <= MENU:
        raise ValueError(f"{save} doesn't begin like a save of the game")
    return struct.unpack("<i", hour[1])[0], campaign[0].decode()


def at_rest(save):
    """Whether nobody has the file open: the game is done with it."""
    k = first_runs.windows()[0]
    handle = k.CreateFileW(str(save), 0x80000000, 0, None, 3, 0x80, None)
    if handle in (None, first_runs.w.HANDLE(-1).value):
        return False
    k.CloseHandle(handle)
    return True


class Store:
    """The plain saves of one campaign: one for each chosen date, and the newest, from which the next run goes on."""

    def __init__(self, folder, first, dates):
        self.folder, self.first = Path(folder).resolve(), Path(first).resolve()
        self.dates = sorted(map(hour_at, dates))
        _, self.campaign = head_of(self.first)
        self.newest = self.folder / "plain_USA_going_on.hoi4"

    def ours(self):
        """Every save of this campaign with its hour. Another campaign's lies there in peace."""
        found = {}
        for save in {self.first, *self.folder.glob("plain_USA_*.hoi4")}:
            with contextlib.suppress(ValueError):
                hour, campaign = head_of(save)
                if campaign == self.campaign:
                    found[save] = hour
        return found

    def missing(self):
        """The dates for which nothing is kept yet."""
        kept = [hour for save, hour in self.ours().items() if re.fullmatch(r"plain_USA_\d{4}_\d\d_\d\d\.hoi4", save.name)]
        return [date for date in self.dates if not any(date <= hour < date + 24 * STANDS_IN_DAYS for hour in kept)]

    def begin(self):
        """The latest save that lies before the first missing date. Every date behind it can still come."""
        first = self.missing()[0]
        before = {save: hour for save, hour in self.ours().items() if hour <= first}
        if not before:
            raise Stop(f"no save of this campaign lies before {date_of(first)}")
        return max(before, key=lambda save: (before[save], save == self.newest))

    def put(self, save, target):
        """A copy that is there whole or not at all, whoever ends us."""
        part = target.with_suffix(".part")
        shutil.copyfile(save, part)
        if head_of(part) != head_of(save) or part.stat().st_size != save.stat().st_size:
            raise ValueError(f"{save.name} changed while it was copied")
        os.replace(part, target)

    def keep(self, save):
        """Keeps what a new save is good for, and answers in words what that was."""
        hour, campaign = head_of(save)
        if campaign != self.campaign:
            raise Stop(f"{save} belongs to another campaign: {campaign}")
        said = []
        if any(date <= hour < date + 24 * STANDS_IN_DAYS for date in self.missing()):
            year, month, day, _ = map(int, date_of(hour).split("."))
            target = self.folder / f"plain_USA_{year}_{month:02}_{day:02}.hoi4"
            if target.exists():
                raise Stop(f"{target} is there already, from another campaign: name another folder with --saves")
            self.put(save, target)
            said.append(f"kept as {target}")
        if not self.newest.exists() or head_of(self.newest)[1] != campaign or head_of(self.newest)[0] < hour:
            self.put(save, self.newest)
            said.append("the next run goes on from it")
        return f"{date_of(hour)}, {save.stat().st_size / 1e6:.0f} MB: {', '.join(said) or 'nothing new'}"


class PlaysOn(first_runs.Run):
    def __init__(self, asked):
        self.store = Store(asked.saves, asked.save, asked.dates.split(","))
        self.until, asked.limit = time.monotonic() + 60 * asked.limit, asked.limit + 5
        super().__init__(asked)
        self.seen, self.kept_since, self.full = {}, 0, 0

    def stage(self):
        super().stage()
        dates = "".join(f'\nsave_date="{date_of(hour).rpartition(".")[0]}"' for hour in self.store.missing())
        settings = (HERE / "user" / "settings.txt").read_text(encoding="utf-8")
        ours = settings.replace('autosave="NEVER"', f'autosave="MONTHLY"{dates}')
        if ours == settings:
            raise Stop("user/settings.txt has no line autosave=\"NEVER\" to change")
        (self.profile / "settings.txt").write_text(ours, encoding="utf-8")
        self.seen = {save.name: (stamp(save), True) for save in (self.profile / "save games").glob("*.hoi4")}

    def play_all(self, _):
        without = 0
        while self.store.missing():
            begin = self.store.begin()
            self.asked.save, self.kept_since = str(begin), 0
            self.doing = f"starting the game from {begin.name}"
            self.say(f"== from {begin.name}, {date_of(self.store.ours()[begin])}; still to come: {', '.join(map(date_of, self.store.missing()))}")
            try:
                self.until_alone()
                self.launch()
                self.doing = "playing on"
                self.watch()
            except Trouble as why:
                without = 0 if self.kept_since else without + 1
                self.say(f"TROUBLE {why}")
                if without > 1:
                    raise Stop(f"twice without a new save between: {why}") from why
            except Stop as why:
                if isinstance(why, Over) or not self.intruder:
                    raise
                self.say(f"TROUBLE {why}")
            self.end()

    def until_alone(self):
        """Waits while another recorder runs, and says so. The one that watches for them goes home with the first it finds."""
        told = -60.0
        while found := [path for process, path in first_runs.other_recorders() if not self.is_ours(process)]:
            if time.monotonic() > self.until:
                raise Over("the time is over, and another recorder still runs")
            if time.monotonic() - told >= 60:
                told = time.monotonic()
                self.say(f"{time.strftime('%H:%M')} waits until these recorders are gone: {', '.join(found)}")
            time.sleep(self.asked.wait)
        if self.intruder:
            self.intruder = None
            threading.Thread(target=self.watch_for_others, daemon=True).start()

    def watch(self):
        """Plays at top speed until every date has its save."""
        self.pause(False)
        hour = began_at = self.present()["hour"]
        began = moved = told = time.monotonic()
        tried = 0
        while self.store.missing():
            time.sleep(self.asked.look)
            try:
                self.look_at_game("the next look at its clock")
            except Stop as why:
                raise (why if self.intruder else Trouble(str(why))) from None
            self.take_saves()
            now, at = self.now(), time.monotonic()
            if now and now["hour"] != hour:
                hour, moved, tried = now["hour"], at, 0
            if at > self.until:
                raise Over(f"the time is over at {date_of(hour)}. The same command goes on from the newest save")
            if at - moved > self.asked.patience:
                self.picture_of_trouble(f"stands{date_of(hour).replace('.', '_')}")
                raise Trouble(f"the clock has stood at {date_of(hour)} for {at - moved:.0f} seconds")
            if now and self.wants_a_key(now, at - moved, tried):
                tried += 1
                self.wake(now, hour, tried)
            elif now and now["speed"] < first_runs.TOP_SPEED:
                self.game.key(first_runs.PLUS)
            if at - told >= self.asked.tell:
                self.tell(hour, (hour - began_at) / (at - began))
                began_at, began, told = hour, at, at

    def wants_a_key(self, now, stands, tried):
        """After three seconds of a pause, or ten of a clock that stands without one, unless the game is at work. Each further key has five."""
        if self.game.hangs():
            return False
        return stands > (3 if now["paused"] else 10) + 5 * tried

    def wake(self, now, hour, tried):
        """Every third key is the escape key: it shuts a window that keeps the space bar from the game, and also the game's own menu that it
        opens when there was none."""
        if tried == 1:
            self.say(f"INFO the clock stands at {date_of(hour)}, {'paused' if now['paused'] else 'though nothing paused it'}")
            self.picture_of_trouble(f"woken{date_of(hour).replace('.', '_')}")
        if tried % 3 == 0 or not now["paused"]:
            self.game.key(ESCAPE)
        else:
            self.game.key(first_runs.SPACE)

    def take_saves(self):
        """Each save the game has finished: it looks the same as a second ago, and nobody has it open."""
        ready = []
        for save in (self.profile / "save games").glob("*.hoi4"):
            with contextlib.suppress(OSError):
                looks, taken = stamp(save), False
                before = self.seen.get(save.name)
                if before == (looks, True):
                    continue
                if before == (looks, False) and at_rest(save):
                    ready.append((looks[1], save))
                    taken = True
                self.seen[save.name] = looks, taken
        for _, save in sorted(ready):
            try:
                said = self.store.keep(save)
            except ValueError as why:
                self.say(f"INFO {why}: the next save stands in for it")
                continue
            self.kept_since += 1
            self.say(f"SAVE {save.name}, {said}")
            if "kept as" in said:
                self.pause(True)
                self.observe()
                self.pause(False)

    def tell(self, hour, speed):
        free = {where: shutil.disk_usage(where).free / GIB for where in (self.store.folder, self.profile)}
        memory, missing = machine.free_memory() / GIB, self.store.missing()
        first, last = (max(0, missing[at] - hour) / speed / 60 if speed > 0 and missing else 0 for at in (0, -1))
        left = f"{first:.0f} min to {date_of(missing[0])}, {last:.0f} to the last, at this speed" if speed > 0 and missing else "no hour passed"
        self.say(f"{time.strftime('%H:%M')} {date_of(hour)}  {speed:.1f} hours a second ({1000 / speed if speed else 0:.0f} ms each)  game {self.game.counts()['private MiB'] / 1024:.1f} GiB, "
                 f"free: {memory:.1f} GiB of memory, {' and '.join(f'{room:.0f} GiB on {where.drive}' for where, room in free.items())}  {left}")
        if min(free.values()) < self.asked.room:
            raise Stop(f"less than {self.asked.room} GiB of disk are free")
        self.full = self.full + 1 if memory < self.asked.memory else 0
        if self.full == 3:
            raise Stop(f"three times in a row less than {self.asked.memory} GiB of memory were free")


def stamp(save):
    now = save.stat()
    return now.st_size, now.st_mtime_ns


def play(asked):
    import tickets
    if "game" not in tickets.held():
        raise SystemExit("Only under the game's ticket: python tools/blood.py ticket game --why ... -- python parity/Z4/play_on.py run ...")
    if "-" in str(Path(asked.profiles).resolve()):
        raise SystemExit("The game splits its arguments at hyphens: name a folder without one for --profiles.")
    run, why = PlaysOn(asked), "every date has its save"
    try:
        run.play_all(None)
    except (Exception, KeyboardInterrupt) as stopped:
        run.bad += 1
        why = f"after {asked.limit} minutes everything we started was ended" if run.late else str(stopped) if isinstance(stopped, Stop) else repr(stopped)
        run.say(f"STOP {why} (in: {run.doing})")
    finally:
        run.watchdog.cancel()
        run.over.set()
        run.end()
    for save, hour in sorted(run.store.ours().items(), key=lambda one: one[1]):
        run.say(f"HAVE {date_of(hour):>13}  {save}")
    missing = run.store.missing()
    run.say(f"{'NOT DONE' if run.bad or missing else 'DONE'}: {why}; missing: {', '.join(map(date_of, missing)) or 'nothing'}. {run.result}")
    return not run.bad and not missing


def like_a_save(hour, campaign="fd1e3240-5ac4-4a57-9768-d58cb38b3860"):
    """The head of a save as the game writes it, and nothing behind it: for the tests."""
    return b"HOI4bin5*\x01\x00\x0f\x00\x03\x00USAJ(\x01\x00\x0c\x00" + struct.pack("<i", hour) + b"/;\x01\x00\x0f\x00$\x00" + campaign.encode() + b"\0" * 2_000_000


def made_save(path, date, **more):
    path.write_bytes(like_a_save(hour_at(date) + 2, **more))
    return path


def check(_=None):
    """All that needs no game: dates, the head of a save, and which save is kept, called what, and gone on from."""
    cases = [("a date and its hour are one", all(date_of(hour_at(date) + 13) == f"{date}.14" for date in (*DATES.split(","), "1936.1.1", "1942.12.31", "1940.3.1"))),
             ("the game's hours are ours", hour_at("1939.8.14") + 11 == 60791051 and hour_at("1936.1.1") + 11 == 60759371)]
    for wrong in ("1940.2.29", "1941.13.1"):
        with contextlib.suppress(ValueError):
            hour_at(wrong)
            cases.append((f"{wrong} is refused", False))
    (HERE.parents[1] / "build").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=HERE.parents[1] / "build") as folder:
        place, game = Path(folder) / "saves", Path(folder) / "game"
        place.mkdir()
        game.mkdir()
        first = made_save(place / "plain_USA_2.hoi4", "1936.3.1")
        store = Store(place, first, DATES.split(","))
        cases.append(("the head of a save tells its hour and campaign", head_of(first) == (hour_at("1936.3.1") + 2, "fd1e3240-5ac4-4a57-9768-d58cb38b3860")))
        cases.append(("the first run begins with the save it was given", store.begin() == first and len(store.missing()) == 4))
        store.keep(made_save(game / "autosave.hoi4", "1939.9.1"))
        cases.append(("a monthly save before the date is only gone on from", store.begin() == store.newest and len(store.missing()) == 4 and not (place / "plain_USA_1939_09_01.hoi4").exists()))
        store.keep(made_save(game / "autosave_date_1939_09_15_01.hoi4", "1939.9.15"))
        cases.append(("the save of the date is kept under its own day", head_of(place / "plain_USA_1939_09_15.hoi4")[0] == hour_at("1939.9.15") + 2 and len(store.missing()) == 3))
        store.keep(made_save(game / "autosave.hoi4", "1939.10.1"))
        cases.append(("the month behind it isn't kept as well", len(list(place.glob("plain_USA_19*"))) == 1 and head_of(store.newest)[0] == hour_at("1939.10.1") + 2))
        store.keep(made_save(game / "autosave.hoi4", "1940.7.1"))
        cases.append(("without a save of its own the next month stands in for a date, and says its true day", (place / "plain_USA_1940_07_01.hoi4").exists() and len(store.missing()) == 2))
        again = Store(place, first, DATES.split(","))
        cases.append(("a new run knows all that and goes on from the newest", again.missing() == store.missing() and again.begin() == store.newest))
        made_save(place / "plain_USA_1941_07_15.hoi4", "1941.7.15", campaign="00000000-5ac4-4a57-9768-d58cb38b3860")
        cases.append(("a save of another campaign counts for nothing", len(again.missing()) == 2 and again.begin() == again.newest))
        try:
            again.keep(made_save(game / "autosave.hoi4", "1941.7.15"))
            cases.append(("and is never written over", False))
        except Stop:
            cases.append(("and is never written over", head_of(place / "plain_USA_1941_07_15.hoi4")[1].startswith("0000")))
        old = Store(place, first, ["1938.1.1"])
        cases.append(("a date before the newest save is played from an older one", old.begin() == first))
        (game / "text.hoi4").write_bytes(b"HOI4txt\n" * 9)
        try:
            head_of(game / "text.hoi4")
            cases.append(("a file that is no save is named", False))
        except ValueError as why:
            cases.append(("a file that is no save is named", "text.hoi4" in str(why)))
        with open(first, "rb"):
            cases.append(("a save that somebody has open isn't taken", not at_rest(first)))
        cases.append(("one that nobody has open is", at_rest(first)))
    for what, ok in cases:
        print(f"{'PASS' if ok else 'FAIL'} playing on: {what}", flush=True)
    return all(ok for _, ok in cases)


def main(words):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    verbs = parser.add_subparsers(dest="verb", required=True)
    played = verbs.add_parser("run")
    for name in ("--out", "--runs", "--game", "--save", "--saves", "--profiles"):
        played.add_argument(name, required=True)
    played.add_argument("--dates", default=DATES)
    played.add_argument("--limit", type=float, default=240, help="minutes after which it ends by itself")
    played.add_argument("--patience", type=float, default=300, help="seconds that the clock may stand still")
    played.add_argument("--tell", type=float, default=60, help="seconds between two lines")
    played.add_argument("--look", type=float, default=1, help=argparse.SUPPRESS)
    played.add_argument("--wait", type=float, default=15, help=argparse.SUPPRESS)
    played.add_argument("--room", type=float, default=ROOM_GIB, help="GiB of disk that stay free")
    played.add_argument("--memory", type=float, default=MEMORY_GIB, help="GiB of memory that stay free")
    played.set_defaults(other_save=None, clicks=None)
    verbs.add_parser("check")
    asked = parser.parse_args(words)
    return 0 if {"run": play, "check": check}[asked.verb](asked) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
