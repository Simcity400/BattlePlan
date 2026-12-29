"""Compare a settled save_date save with its recorded hour and use H-1 as a timing control.

From the repository root under tools/blood.py ticket game, supply --inputs (the
read-only game, captures/saves and reference/programs tree), --z4 (the build
holding bin_ship and parity_z4.exe), --work (where the oracle was
built) and --profiles (a private, hyphen-free parent). --plan launches nothing.
Use --month-end for the first change of month more than two days after loading.

For finished plays: dated.py --finished RUN [RUN ...]. Supply the run1936_XX or
run1942_XX directories. Each gets a fresh comparison under WORK/judged. WORK
defaults to the run's parent. No game, ticket or write to the original run.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import contextlib
import ctypes
from ctypes import wintypes as win
import hashlib
import json
import msvcrt
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import threading
import time
from types import SimpleNamespace
import zlib

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "parity/Z4"))
import game
from game import Stop
import tickets

JUDGE = HERE / "judge.py"
TEXT_SAVE = ROOT / "apps/parity/C4/text_save.py"
INPUTS = {"1936": "plain_USA_2.hoi4", "1942": "plain_USA_1942_06_15.hoi4"}


def sha256_of(path):
    with open(path, "rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def nobody_plays(seconds=300):
    """Waits until any hoi4.exe from an earlier run has finished exiting (same guard as whole_game.py)."""
    end = time.monotonic() + seconds
    while "hoi4.exe" in subprocess.run(
        ["tasklist", "/fi", "imagename eq hoi4.exe", "/fo", "csv", "/nh"],
        capture_output=True, text=True, check=True, timeout=60,
    ).stdout.lower():
        if time.monotonic() > end:
            raise Stop(f"the game of the run before still runs after {seconds} seconds")
        time.sleep(2)


def require(condition, reason):
    if not condition:
        raise Stop(reason)


def schedule(save, month_end=False):
    # The raw hour in the binary save header, followed to a day boundary in the game's 365-day calendar.
    with save.open("rb") as stream:
        head = stream.read(4096)
    stamp = re.search(rb"J\(\x01\x00\x0c\x00(.{4})", head, re.S)
    identity = re.search(rb"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}", head)
    require(head.startswith(b"HOI4bin") and stamp and identity, f"Unknown input header in {save}")
    first = struct.unpack("<i", stamp[1])[0]
    # The air loss ledger at H-1 visits H-48 through H-1. The loaded hour
    # always has a partial event interval, so H-48 must be strictly later.
    target = (first // 24 + 3) * 24
    if month_end:
        while game.date_of(target).split(".")[2] != "1":
            target += 24
    year, month, day, hour = map(int, game.date_of(target).split("."))
    require(hour == 1 and first > 0, "Invalid daily boundary")
    return SimpleNamespace(first=first, campaign=identity[0].decode(), target=target,
                           date=f"{year}.{month}.{day}", name=f"autosave_date_{year:04}_{month:02}_{day:02}_01.hoi4")


def qpc():
    value = ctypes.c_longlong()
    if not ctypes.windll.kernel32.QueryPerformanceCounter(ctypes.byref(value)):
        raise ctypes.WinError()
    return value.value


def observe_save(path, copy, cancel):
    # Pin the exact file for reading before the timestamp. An open writer denies this handle.
    kernel = game.windows()[0]
    until = time.monotonic() + 180
    while time.monotonic() < until and not cancel.is_set():
        handle = kernel.CreateFileW(str(path), 0x80000000, 1, None, 3, 0x80, None)
        if handle not in (None, win.HANDLE(-1).value):
            try:
                fd = msvcrt.open_osfhandle(handle, os.O_RDONLY | os.O_BINARY)
            except BaseException:
                kernel.CloseHandle(handle)
                raise
            with os.fdopen(fd, "rb") as src:
                length = os.fstat(fd).st_size
                if length > 10000 and src.read(8).startswith((b"HOI4txt", b"HOI4bin")):
                    seen = qpc()
                    src.seek(0)
                    with copy.open("xb") as dst:
                        shutil.copyfileobj(src, dst)
                    require(copy.stat().st_size == length, "Short copy of the dated save")
                    return seen
        cancel.wait(0.001)
    raise Stop(f"Did not observe a complete dated save at {path}")


def witnesses(folder, session, load, target):
    # record/spool/spool.blood, record/records/control.blood, record/frame/writer.blood.
    # The collector writes a ClockWitness immediately before its frame. Take it while attached.
    found = []
    for segment in sorted(folder.rglob("spool.*.h4s")):
        with segment.open("rb") as src:
            end = os.fstat(src.fileno()).st_size
            pending = None
            while src.tell() < end:
                header = src.read(14)
                require(len(header) == 14, f"Short spool header in {segment}")
                magic, version, size, checksum = struct.unpack("<4sHII", header)
                require(magic == b"H4SV" and version == 1 and 0 < size <= min(1 << 30, end - src.tell()),
                        f"Bad spool record in {segment} at {src.tell()-14}")
                start = src.tell()
                prefix = src.read(min(size, 30))
                tag = prefix[0]
                require(pending is None or tag == 2, "Orphaned clock witness")
                if tag == 5:
                    require(size == 30 and zlib.crc32(prefix) == checksum, "Invalid clock witness")
                    _, owner, tick, hour, present, signal = struct.unpack("<BQQiBq", prefix)
                    require((owner, present, signal) == (session, 1, load), "Session or load changed")
                    pending = (hour, tick)
                elif tag == 2:
                    require(size >= 15 and pending, "Frame without an adjacent clock witness")
                    _, branch, hour, key, mode = struct.unpack_from("<BQiBB", prefix)
                    require((branch, hour, mode) == (1, pending[0], 0) and key in (0, 1), "Unexpected frame identity")
                    if hour in (target - 1, target):
                        crc = zlib.crc32(prefix)
                        while src.tell() < start + size:
                            part = src.read(min(1 << 20, start + size - src.tell()))
                            require(part, "Truncated target frame")
                            crc = zlib.crc32(part, crc)
                        require(crc == checksum, "Damaged target frame")
                        found.append(pending)
                    pending = None
                else:
                    require(tag in (0, 1, 9, 10), f"Loss, gap, partial, late or unexpected record {tag}")
                    pending = None
                src.seek(start + size)
            require(pending is None, "Missing frame after final witness")
    require([hour for hour, _ in found] == [target - 1, target], f"Missing, repeated or unordered frames: {found}")
    return found[0][1], found[1][1]


def previous_save(save, copy, plan, seed):
    """Change one header value in a new file. Keep original bytes, line endings and nested dates."""
    data = save.read_bytes()
    require(data.startswith(b"HOI4txt"), "Expected a text save")
    # text_save.py writes nested keys without indentation. Only consider the initial header.
    identity = re.search(rb'(?m)^game_unique_id="([^"]+)"\r?$', data)
    require(identity and identity[1] == plan.campaign.encode(), "Wrong saved campaign")
    section = re.compile(rb"(?m)^\w+=\{").search(data, identity.end())
    header = data[:section.start()] if section else data
    require(re.findall(rb"(?m)^game_unique_seed=(-?\d+)\r?$", header) == [str(seed).encode()], "Wrong saved seed")
    dates = list(re.finditer(rb'(?m)^date="([^"]+)"\r?$', header))
    require(len(dates) == 1 and dates[0][1] == game.date_of(plan.target).encode(), "Wrong dated save hour")
    start, end = dates[0].span(1)
    with copy.open("xb") as out:
        out.write(data[:start])
        out.write(game.date_of(plan.target - 1).encode())
        out.write(memoryview(data)[end:])


ROW_COMPARISONS = ("WeatherProvinces", "WeatherRegions", "Raids", "AirTransferInputs",
                   "AirMissionInputs", "AirRegionalMissions", "WargoalJustifications", "DivisionStatus", "UnitLeaders")


# The recorder's own sums, each counted again from rows that are held against the save (pkg/oracle/recount).
RECOUNTS = ("ArmyTotals", "ArmyMix", "ArmyGroupTotals", "TerritoryTotals", "AirForceTotals", "AirForceParts", "NavyTotals", "NavyClasses",
            "CountryStability", "CountryNukeTotals", "StockByVariant", "TradeFlows", "SupplyHealth", "CasualtyLifetimes", "ResearchInputs",
            "FactionTotals", "ThreatTotals",
            "CasualtyTotals", "ProductionTotals", "ProductionCountryTotals", "ProductionTypeTotals", "ProducedValues",
            "TagNames", "TagHolders", "CountryGameScores", "AirForceWingSignatures", "AirForceWingKinds",
            "AirRegionWings", "NavalLossTotals", "AirLossTotals", "BombingTotals")


COUNTERS = (
    "debug_current_ref_id", "unit", "order_index", "front_index", "theatre_index", "theater_group_index",
    "military_deployment_line_index", "military_deployment_conveyor_index", "equipment_variant_index",
    "country_leader_index", "navy_id", "land_combat_id", "multiplayer_random_count",
)
COMPLETE = ("Comparison status for recorded-format coverage: complete; 0 table availability issues; "
            "0 failed or skipped comparison groups; 0 groups with membership exclusions")


def identity_problems(text, hour, session):
    header = f"Oracle: save {game.date_of(hour)} / hour {hour}, session {session}, branch 1"
    if not text.startswith(header + "\nSample boundary: after_hourly_update "):
        yield "wrong save date, hour, session, branch or sample boundary"
    if not re.search(r"(?m)^Content verified under policy \d+: .+$", text):
        yield "content not verified"
    if "carried, not compared" in text or "without a fresh save comparison" in text or "are carried and not compared" in text:
        yield "comparison includes carried values"


def recount_problems(text):
    rows = dict(re.findall(r"(?m)^  (\w+): (\d+) rows$", text))
    measured = re.findall(r"(?m)^Compared recount of (\w+): (\d+)$", text)
    for name in RECOUNTS:
        if [count for table, count in measured if table == name] != [rows.get(name)]:
            yield f"{name} was not counted again"


def control_problems(text, hour, session):
    """Raw values may differ from the next hour's save. Every total must still match its own inputs."""
    yield from identity_problems(text, hour, session)
    yield from recount_problems(text)
    for name, count in re.findall(r"(?m)^  Differences (recount of .+): ([1-9]\d*)$", text):
        yield f"{name}: {count} differences"


def report_problems(text, hour, session):
    """Require the whole dated frame, also when checking the deliberately damaged transfer copy."""
    yield from identity_problems(text, hour, session)
    if not re.search(r"(?m)^Compared: .* [1-9]\d* exact field comparisons$", text):
        yield "no exact field comparisons"
    coverage = re.findall(r"(?m)^Comparison status .*", text)
    if coverage != [COMPLETE]:
        yield "missing coverage" if not coverage else " / ".join(coverage)
    for line in text.splitlines():
        if line.startswith(("  Comparison ", "Warning:")) or ": publication deferred (" in line:
            yield line.strip()

    # The census alone says nothing about equality. Require the actual comparisons too.
    kinds = re.findall(r"(?m)^Replay format \d+: comparison checks (\d+) table types$", text)
    rows = dict(re.findall(r"(?m)^  (\w+): (\d+) rows$", text))
    # schedule.blood Table.is_recorded_in excludes this map-only table from Full.
    # It is outside the comparison, and contributes zero to the measured counts.
    map_only = f"  DivisionModelInputs: hour {hour} DivisionModelInputs is not recorded in a full recording\n"
    if kinds != [str(len(rows) + 1)] or text.count(map_only) != 1:
        yield "missing recorded tables"
    measured = dict(re.findall(r"(?m)^Compared (.+): (\d+)$", text))
    for name in ROW_COMPARISONS:
        if name not in measured or measured[name] != rows.get(name):
            yield f"{name} lacks a complete save comparison"
    if measured.get("Campaign.start") != "1":
        yield "missing campaign start comparison"
    yield from recount_problems(text)
    if rows.get("AirRegionalMissions") != rows.get("AirMissionInputs"):
        yield "mission roster and input counts disagree"
    # An unselected mission bit has no column value. The oracle checks those cells against the wing masks.
    if "AirMissionCounts" not in measured or measured["AirMissionCounts"] != rows.get("AirMissionCounts"):
        yield "missing regional mission totals"
    for table, field in re.findall(r"(?m)^    (\w+)\.(.+): \d+ rows not recorded$", text):
        if table in ROW_COMPARISONS or table in ("AirWings", "CombatLogObservers", "TradeRoutes", "AirLossEvents"):
            yield f"{table}.{field} has unrecorded values"
    if any(rows.get(name) == "0" for name in ("WeatherProvinces", "WeatherRegions")):
        yield "empty weather tables"
    wings = re.search(r"(?m)^Map tables: .* naval combat participants, (\d+) air wings,", text)
    if not wings or wings[1] != rows.get("AirWings") or any(
            wings[1] != measured.get(name) for name in ("AirWings.name", "AirWings fuel columns")):
        yield "missing air wing comparisons"
    battles = re.search(r"(?m)^Map tables: .* players, (\d+) land combats,", text)
    if not battles or measured.get("CombatLogObservers") != str(2 * int(battles[1])):
        yield "missing combat side comparisons"
    for name in ("AirLossEvents", "TradeRoutes", "TradeRoutes market saved endpoints"):
        if name not in measured:
            yield f"{name} comparison missing"
    if rows.get("TradeRoutes") != "0" and measured.get("TradeRoutes") == "0":
        yield "no trade origins compared"

    counts = re.findall(r"(?m)^Differences: (\d+)$", text)
    groups = re.findall(r"(?m)^  Differences (.+): ([1-9]\d*)$", text)
    total = sum(int(count) for _, count in groups)
    if counts != [str(total)] or len(dict(groups)) != len(groups):
        yield "missing, duplicate or inconsistent difference counts"
    if total:
        # Check the actual rows, so a truncated report or an unlisted group cannot pass.
        marker = f"\nAll {total} differences, by group:\n"
        details = iter(text.partition(marker)[2].partition("\nBoundary witness (")[0].splitlines())
        for name, count in groups:
            yield f"{name}: {count} differences"
            if (next(details, None) != f"  {name}: {count} differences"
                    or any(not next(details, "").startswith("    ") for _ in range(int(count)))):
                yield f"missing rows for {name}"
                break
        if next(details, None) is not None:
            yield "unaccounted difference rows"
    elif re.search(r"(?m)^All \d+ differences, by group:|^  .+: \d+ differences$", text):
        yield "differences despite a zero count"
    expected = (f"refused: oracle: {total} differences; 0 unavailable, truncated or invalid tables; "
                "0 failed or skipped comparison groups; 0 groups with membership exclusions; comparison completed"
                if total else "done")
    if not text.rstrip().endswith("\n" + expected):
        yield "missing or unsuccessful oracle conclusion"


def problems(before, at, target, session):
    issues = []
    saved = {}
    for hour, text in [(target - 1, before), (target, at)]:
        # The earlier frame can disagree even on membership and the boundary. It
        # verifies which save was used and can never excuse a difference at H.
        check = report_problems if hour == target else control_problems
        issues.extend(f"{hour}: {why}" for why in check(text, hour, session))
        counters = re.findall(r"(?m)^  (\w+): recorded (-?\d+), save (-?\d+), gap ([+-]\d+)$", text)
        if tuple(name for name, *_ in counters) != COUNTERS:
            issues.append(f"{hour}: missing or duplicate counter witnesses")
        for name, recorded, value, gap in counters:
            if saved.setdefault(name, value) != value or int(value) - int(recorded) != int(gap):
                issues.append(f"{hour}: inconsistent {name} witness")
            if hour == target and int(gap) != 0:
                issues.append(f"{hour}: {name} recorded {recorded}, save {value}, gap {gap}")
    return issues


class Dated(game.Run):
    def __init__(self, asked, plan):
        self.plan = plan
        self.source_save_sha256 = sha256_of(asked.save)
        self.report = dict(passed=False, source_save=str(asked.save), source_save_sha256=self.source_save_sha256)
        super().__init__(asked)

    def watch_for_others(self):
        if not self.asked.finished:
            super().watch_for_others()

    def stage(self):
        require(self.profile is None, "Only a fresh profile may be staged")
        super().stage()
        settings = self.profile / "settings.txt"
        text = settings.read_text(encoding="utf-8")
        require('autosave="NEVER"' in text and "save_as_binary=yes" in text, "Unexpected base profile")
        require("save_date=" not in text, "The profile already asks for another save")
        text = text.replace('autosave="NEVER"', 'autosave="MONTHLY"').replace("save_as_binary=yes", "save_as_binary=no")
        settings.write_text(text + f'\nsave_date="{self.plan.date}"\n', encoding="utf-8")
        self.saved = self.profile / "save games" / self.plan.name
        require(not self.saved.exists(), f"Refusing an existing save at {self.saved}")

    def present(self):
        """An unavailable clock sample need not mean the campaign ended."""
        now = self.now()
        if now:
            return now
        self.say("Clock unavailable, waiting up to 60 seconds for a fresh sample")

        def readable():
            nonlocal now
            self.look_at_game("the next reading of its clock")
            require(self.clock.poll() is None, "The clock reader exited")
            now = self.now()
            return bool(now)

        self.wait(readable, 60, "a readable campaign clock", may_hang=True)
        return now

    def pause(self, paused):
        """Presses Space and polls quickly (as in smoke.ps1:1098) instead of sleeping 0.7 s blindly."""
        for _ in range(8):
            self.look_at_game("it took the pause key")
            if bool(self.present()["paused"]) == paused:
                return
            self.game.key(game.SPACE)
            until = time.monotonic() + 5.0
            while time.monotonic() < until:
                if bool(self.present()["paused"]) == paused:
                    return
                time.sleep(0.005)
        self.picture_of_trouble("pause")
        raise Stop("the game didn't take the pause key: look at the picture for a window that is in the way")

    def set_speed(self, wanted):
        for _ in range(12):
            actual = self.present()["speed"]
            if actual == wanted:
                return
            self.game.key(game.PLUS if actual < wanted else game.MINUS)
            time.sleep(0.2)
        raise Stop(f"the game did not take speed {wanted}: stuck at {self.present()['speed']}")

    def status_path(self):
        found = list(self.folder.rglob("status.json"))
        return found[0] if len(found) == 1 else None

    def fresh_status(self, since_ns, what, timeout=None):
        """Waits for a readable status.json whose mtime is strictly after `since_ns` and that holds capture counters."""
        limit = time.monotonic() + (timeout if timeout is not None else self.asked.patience)
        while time.monotonic() < limit:
            self.look_at_game(f"fresh status after {what}")
            path = self.status_path()
            if path:
                with contextlib.suppress(OSError, ValueError):
                    if path.stat().st_mtime_ns > since_ns:
                        data = json.loads(path.read_text(encoding="utf-8"))
                        capture = data.get("capture") or {}
                        if (
                            capture.get("held") is not None
                            and capture.get("beside") is not None
                            and data.get("last_hour") is not None
                            and data.get("hours") is not None
                        ):
                            return data
            time.sleep(0.05)
        raise Stop(f"No readable status with capture counters was written after {what}.")

    def clock_at(self, hour):
        self.look_at_game(f"waiting at {hour}")
        now = self.present()
        require(now["play_session_started_at"] == self.load and now["seed"] == self.seed, "Unexpected load or seed")
        require(now["hour"] == hour and now["paused"], f"Expected pause at {hour}, got {now}")
        return now

    def advance(self, hour):
        remaining = hour - self.present()["hour"]
        self.pause(False)
        until = time.monotonic() + 60 + 4 * remaining
        while True:
            self.look_at_game(f"advancing to {hour}")
            now = self.present()
            require(now["play_session_started_at"] == self.load and now["seed"] == self.seed, "Unexpected load or seed")
            require(self.plan.first <= now["hour"] <= hour, f"Missed {hour} at {now['hour']}")
            if now["hour"] == hour:
                if not now["paused"]:
                    self.game.key(game.SPACE)
                break
            require(not now["paused"] and time.monotonic() < until, f"Stopped short of {hour}")
            if self.recorder.poll() is not None:
                raise Stop("The recorder exited during play")
            status = self.status()
            if status.get("error") or status.get("worker_panic"):
                raise Stop(f"Collector failed before {hour}")
            time.sleep(0.01)
        self.wait(lambda: self.present()["paused"], 120, "pause at the chosen hour", may_hang=True)
        self.clock_at(hour)

    def check_status(self, data, hour, state):
        expected = hour - self.plan.first
        require(data["state"] == state and data["sample_boundary"] == "after_hourly_update", "Wrong status or boundary")
        require(data["campaign"] == self.plan.campaign and data["session"] == self.sid, "Session or campaign changed")
        require((data["first_hour"], data["last_hour"], data["hours"]) == (self.plan.first, hour, expected),
                f"Discontinuous recording at {hour}")
        require(all(data[name] == 0 for name in ("dropped_frames", "write_errors", "truncated_hours")), "Lost or truncated hours")
        require(not data["error"] and not data["worker_panic"], "Collector failed")
        capture = data["capture"]
        require(capture["placement"] == "beside the game" and capture["batch_publication"].split(":")[0] == "proven",
                "Capture placement or batch publication unproven")
        require(all(capture[name] == 0 for name in ("hours_late", "hours_waiting", "hours_lost_to_load", "hours_half_done", "worlds_unread")),
                "Late, pending, lost or half-finished hour")
        require(capture["held"] + capture["beside"] == expected + 1, "Expected the loaded frame and one per update")
        if state == "detached":
            require(data["drain_complete"], "Final collector status not drained")

    def posted(self, hour, name):
        since = time.time_ns()
        end = time.monotonic() + self.asked.patience
        while True:
            data = self.fresh_status(since, name, max(0, end-time.monotonic()))
            if data["last_hour"] >= hour and not data["capture"]["hours_waiting"]:
                break
            since = time.time_ns()
        self.clock_at(hour)
        (self.out / f"{name}.json").write_text(json.dumps(data, indent=2), encoding="utf-8")
        self.check_status(data, hour, "recording")
        return data["capture"]

    def refresh(self, hour):
        self.clock_at(hour)
        require(not self.saved.exists(), "The dated save already exists before refresh")
        code, said, err = self.ask_program(self.cli("ship"), "dev", "refresh", "--out", self.folder, timeout=60)
        require(code == 0, f"Refresh failed {said} {err}")
        self.clock_at(hour)
        self.say(f"Refresh acknowledged at {hour} for {hour + 1}")

    def text_save(self, path):
        with path.open("rb") as src:
            header = src.read(7)
        if header == b"HOI4txt":
            return path
        require(header == b"HOI4bin" and self.asked.keywords, "Binary dated save needs --keywords")
        dest = self.out / "boundary-save.hoi4"
        code, said, err = self.ask_program(sys.executable, "-B", TEXT_SAVE, self.asked.keywords, path, dest)
        require(code == 0, f"text_save.py failed: {said} {err}")
        self.say(f"Converted binary save to text in {dest}")
        return dest

    def oracle_args(self, replay, saved, hour):
        return (replay, saved, "--hour", hour, "--branch", 1,
                "--game-dir", Path(self.asked.game).parent, "--user-dir", self.profile)

    def run_pair(self, replay, saved, hour):
        args = self.oracle_args(replay, saved, hour)
        reports = []
        exits = []
        expected = []
        for label, command in [("rust", (self.cli("today"), "dev", "oracle")), ("ours", (self.asked.oracle,))]:
            code, out, err = self.ask_program(*command, *args, timeout=600)
            path = self.out / f"oracle.{hour}.{label}"
            path.write_text(out, encoding="utf-8")
            path.with_suffix(f".{label}.err").write_text(err, encoding="utf-8")
            reports.append(path)
            exits.append(code)
            last = out.rstrip().rsplit("\n", 1)[-1]
            ok = json.loads(last)["ok"] if last.startswith('{"command":"dev oracle"') else last == "done"
            expected.append(0 if ok else 1)
            count = re.search(r"(?m)^Differences: (\d+)$", out)
            self.say(f"{hour} {label} exit {code}, {count[1] if count else 'unknown'} differences")
        code, said, err = self.ask_program(sys.executable, "-B", JUDGE, "--dated", *reports, timeout=120)
        self.say(said + err)
        self.expect(code == 0, f"{hour} judge exit {code}")
        ours = reports[1].read_text(encoding="utf-8")
        self.expect(exits == expected, f"{hour} oracle exits {exits}, expected {expected}")
        return ours

    def prove_transfer_progress(self, replay, saved, hour, report):
        # compare_transfers counts even a wing whose eligibility test skipped its
        # progress. Removing the keys must expose one difference per incoming wing.
        count = int(re.search(r"(?m)^Compared AirTransferInputs: (\d+)$", report)[1])
        if not count:
            return
        control = self.out / "no-progress.hoi4"
        data, removed = re.subn(rb"(?m)^[ \t]*transfer_progress=[^\r\n]*\r?\n", b"", saved.read_bytes())
        require(removed == count, f"Expected {count} saved transfer progress values, found {removed}")
        with control.open("xb") as out:
            out.write(data)
        self.say(f"Negative control: removed {count} transfer progress keys from COPY {control}")
        args = self.oracle_args(replay, control, hour)
        code, out, err = self.ask_program(self.asked.oracle, *args, timeout=600)
        (self.out / "no-progress.ours").write_text(out, encoding="utf-8")
        (self.out / "no-progress.err").write_text(err, encoding="utf-8")
        seen = set(re.findall(r'(?m)^    Air transfer (\d+) progress: replay -?\d+, save "absent"$', out))
        issues = list(report_problems(out, hour, self.sid))
        require(code == 1 and len(seen) == count and issues == [f"AirTransferInputs: {count} differences"],
                f"Failed transfer progress control at {hour}: {len(seen)} of {count} wings, exit {code}, {issues}")

    def compare(self, replay, saved):
        target = self.plan.target
        with replay.open("rb") as stream:
            require(stream.read(12) == b"BPRECORD" + struct.pack("<I", 8), "Expected a published format-8 recording")
        code, inspect, err = self.ask_program(self.cli("today"), "dev", "inspect", replay, timeout=600)
        (self.out / "inspect.txt").write_text(inspect + err, encoding="utf-8")
        require(code == 0 and re.search(r"(?m)^content_verified=true sessions=1 branches=1 runs=[1-9]\d*$", inspect),
                "dev inspect refused or failed identity/session/branch/run checks")
        require(not re.search(r"(?m)^(gap |unrecorded |gap_summary |partial |event_loss |recovery )", inspect),
                "dev inspect named a gap, partial, lost events or recovery")
        require(f"collector_sha256={self.asked.dll_hash}" in inspect, "Recording names another collector")
        before = self.out / "before.hoi4"
        previous_save(saved, before, self.plan, self.seed)
        self.say(f"Changed only the header date in COPY {before}: {game.date_of(target)} -> {game.date_of(target-1)}")
        self.say(f"Require every comparison and counter at {target}. Use {target-1} as a timing control.")
        earlier = self.run_pair(replay, before, target - 1)
        at = self.run_pair(replay, saved, target)
        issues = problems(earlier, at, target, self.sid)
        self.report["open"] = issues
        for issue in issues:
            self.say(f"OPEN {issue}")
        require(not issues and not self.bad, "Two-hour save comparison failed")
        self.say(re.search(r"(?m)^Compared: .+$", at)[0])
        self.prove_transfer_progress(replay, saved, target, at)

    def check_capture_steps(self, base, before, at, after):
        for steps, capture in enumerate((before, at, after), 1):
            require(capture["held"] == base["held"] and capture["beside"] == base["beside"] + steps,
                    f"Expected one new beside capture per step at {self.plan.target-2+steps}")

    def check_published(self):
        completed, = self.folder.rglob("completed.json")
        done = json.loads(completed.read_text(encoding="utf-8"))
        self.report["completion"] = done
        require(done["detached"] and done["drain_complete"] and not done["partial"] and not done["issues"]
                and not done["warnings"] and not done["omitted"] and not done["capture_failed"] and not done["waiting"],
                "Incomplete recording")
        final = json.loads(self.status_path().read_text(encoding="utf-8"))
        self.check_status(final, self.plan.target + 1, "detached")

    def judge_finished(self, run, proof):
        self.doing = "checking the finished play"
        target = self.plan.target
        require(proof["source_save_sha256"] == self.source_save_sha256 and proof["save_hour"] == target
                and proof["initial_clock"]["hour"] == self.plan.first, "Wrong source save or hour")
        require(proof["initial_clock"].get("paused") is True, "Expected a paused initial clock")
        require(proof["previous_frame_qpc"] < min(proof["first_closed_qpc"], proof["frame_qpc"])
                and proof["save_observed_qpc"] > max(proof["first_closed_qpc"], proof["frame_qpc"]),
                "Unordered frame or save witnesses")
        saved = run / "dated.hoi4"
        require(sha256_of(saved) == proof["save_sha256"], "Settled save has changed")
        self.profile = Path(proof["profile"])
        self.seed = proof["initial_clock"]["seed"]
        self.folder, = (run / "sessions").iterdir()
        self.sid = json.loads((run / "at-save.json").read_text(encoding="utf-8"))["session"]
        captures = []
        for hour, name in enumerate(("before-refresh", "before-save", "at-save", "after-save"), target - 2):
            status = json.loads((run / f"{name}.json").read_text(encoding="utf-8"))
            self.check_status(status, hour, "recording")
            captures.append(status["capture"])
        self.check_capture_steps(*captures)
        self.check_published()
        replay, = self.folder.glob("*.battleplan")
        require(replay.name == Path(proof["replay"]).name, "Wrong published recording")
        self.report.update(finished=str(run), replay=str(replay), save_hour=target, save_sha256=proof["save_sha256"])
        self.doing = "inspect and compare"
        self.compare(replay, self.text_save(saved))
        self.report["passed"] = self.bad == 0

    def execute(self):
        self.doing = "loading the isolated profile"
        nobody_plays()
        self.launch()
        now = self.present()
        first, target = self.plan.first, self.plan.target
        self.load, self.seed = now["play_session_started_at"], now["seed"]
        now = self.clock_at(first)
        require(now["viewport"][2:4] == [1280, 720], f"Unexpected viewport {now['viewport']}")
        self.report.update(initial_clock=now, save_hour=target, profile=str(self.profile))
        self.doing = "attaching our collector"
        require(self.attach("ship", name="dated"), "Attach failed")
        require(sum(name.lower() == "collector.dll" for name, *_ in self.game.modules()) == 1, "Expected one collector")
        self.sid = self.status()["session"]
        self.doing = "requesting full reads for both hours"
        self.clock_at(first)
        self.set_speed(1)
        self.advance(target - 2)
        base = self.posted(target - 2, "before-refresh")
        self.refresh(target - 2)
        self.advance(target - 1)
        before = self.posted(target - 1, "before-save")
        self.refresh(target - 1)
        self.doing = "observing the dated save and its capture"
        first_copy = self.out / "first-closed.hoi4"
        cancel = threading.Event()
        with ThreadPoolExecutor(max_workers=1) as watcher:
            saved = watcher.submit(observe_save, self.saved, first_copy, cancel)
            try:
                self.advance(target)
                saved_qpc = saved.result(timeout=180)
            finally:
                cancel.set()
        self.clock_at(target)
        at = self.posted(target, "at-save")
        previous_qpc, capture_qpc = witnesses(self.folder, self.sid, self.load, target)
        self.report.update(previous_frame_qpc=previous_qpc, first_closed_qpc=saved_qpc,
                           frame_qpc=capture_qpc, first_closed_sha256=sha256_of(first_copy))
        require(previous_qpc < capture_qpc and previous_qpc < saved_qpc, "Unordered frame or save witnesses")
        self.advance(target + 1)
        after = self.posted(target + 1, "after-save")
        # The game can finish one whole file during H, then replace its contents
        # at the same date. Take the file after the next frame has been posted.
        copy = self.out / "dated.hoi4"
        final_qpc = observe_save(self.saved, copy, threading.Event())
        self.clock_at(target + 1)
        require(final_qpc > max(capture_qpc, saved_qpc), "Save copy precedes the dated frame")
        self.report.update(save_observed_qpc=final_qpc, save_sha256=sha256_of(copy))
        changed = self.report["first_closed_sha256"] != self.report["save_sha256"]
        self.say(f"QPC: previous {previous_qpc}, first close {saved_qpc}, dated frame {capture_qpc}, "
                 f"copy after next frame {final_qpc}, rewritten={changed}")
        self.check_capture_steps(base, before, at, after)

        self.doing = "detach, drain and publish"
        code, said, err = self.ask_program(self.cli("ship"), "dev", "detach", "--out", self.folder, timeout=120)
        require(code == 0, f"Detach failed {said} {err}")
        self.wait(lambda: self.recorder.poll() is not None, 180, "the recorder exits")
        require(self.recorder.returncode == 0, "Recorder exited unsuccessfully")
        require(not any(name.lower() == "collector.dll" for name, *_ in self.game.modules()), "Collector still loaded")
        require(not game.changes(self.code, self.game.code()), "Game code not restored")
        self.check_published()
        self.end()
        require(sha256_of(self.saved) == self.report["save_sha256"], "Dated save changed after the next frame")
        require(sha256_of(self.asked.save) == self.source_save_sha256, "Input save changed")
        replay, = self.folder.glob("*.battleplan")
        self.report["replay"] = str(replay)
        self.doing = "inspect and compare"
        self.compare(replay, self.text_save(copy))
        self.report["passed"] = self.bad == 0


def destinations(args):
    for folder in [args.work] if args.finished else [args.profiles, args.work]:
        require(folder.is_absolute() and folder.resolve() == folder and folder.drive.upper() != "L:",
                f"Use a physical, absolute output folder off L: {folder}")
        require(not folder.is_relative_to(args.inputs.resolve()), "Keep output outside the read-only inputs")
        require(not any(name.lower() in ("paradox interactive", "hearts of iron iv") for name in folder.parts)
                and not any((parent / "save games").exists() for parent in (folder, *folder.parents)),
                f"Keep output outside the game and user folders: {folder}")
    if not args.finished:
        require("-" not in str(args.profiles), "A hyphen would split the profile path")


def stage_programs(build, reference, out):
    shutil.copytree(build / "bin_ship", out / "bin_ship")
    today = out / "bin_today"
    today.mkdir()
    for name in game.PROGRAMS:
        shutil.copy2(reference / name, today / name)
    shutil.copy2(build / "parity_z4.exe", out / "parity_z4.exe")
    # Older Z4 drivers select by the recorder's entry point. The manifest-based
    # selector also checks each image when the process starts.
    if hasattr(game, "identity"):
        identity = game.identity
        declared = identity.manifest(build)
        require(declared["entry"] in (identity.CLI, identity.RECORDER), "Unknown recorder entry point")
        identity.save(out, declared["entry"] == identity.CLI, ["ship", "today"])
        for digest, owner in identity.manifest(out)["images"].items():
            require(declared["images"].get(digest) == owner, f"Staged {owner} image differs from the Z4 build: {digest}")


def run_one(args):
    if args.finished:
        args.out = args.finished.resolve()
        run = args.out / "run01"
        proof = json.loads((run / "dated-result.json").read_text(encoding="utf-8"))
        source = Path(proof["source_save"])
        args.era, = [era for era, name in INPUTS.items() if name == source.name]
        args.inputs = args.inputs or source.parents[2]
        args.profiles = Path(proof["profile"]).parent
        args.work = args.work or args.out.parent
        args.runs = args.work / "judged"
        require(not args.runs.resolve().is_relative_to(args.out), "Keep new reports outside the finished play")
        args.z4 = args.out
        args.month_end = game.date_of(proof["save_hour"]).split(".")[2] == "1"
        print(f"Judging {run}", flush=True)
    destinations(args)
    args.save = args.inputs / "captures/saves" / INPUTS[args.era]
    args.game = args.inputs / "game/hoi4.exe"
    args.oracle = args.work / "parity_saves_joined.exe"
    reference = args.out / "bin_today" if args.finished else args.inputs / "reference/programs/19f46a0997"
    dll = args.z4 / "bin_ship/collector.dll"
    players = args.z4 / "parity_z4.exe"
    for path in [args.save, args.game, args.oracle, dll, *(reference / name for name in game.PROGRAMS)]:
        require(path.is_file(), f"Missing {path}")
    if not args.finished:
        require(players.is_file(), f"Missing {players}")
        require((dll.parent / game.RECORDER).is_file(), f"Missing recorder in {dll.parent}")
        print(f"Recorder: {game.RECORDER if game.is_ours_to_record(dll.parent) else 'battleplan-cli.exe'} dev record",
              flush=True)
    plan = schedule(args.save, args.month_end)
    print(f"{args.save.name} = {game.date_of(plan.first)} ({plan.first}); target {game.date_of(plan.target)} "
          f"({plan.target}, +{plan.target-plan.first} hours), {plan.name}", flush=True)
    if args.plan:
        return 0
    args.other_save = None
    args.limit, args.patience = 60, 60
    args.dll_hash = sha256_of(dll)
    if not args.finished:
        require("game" in tickets.held(), "Use tools/blood.py ticket game")
        args.out = game.numbered(args.work, f"run{args.era}_")
        stage_programs(args.z4, reference, args.out)
    runner = Dated(args, plan)
    try:
        if args.finished:
            runner.judge_finished(run, proof)
        else:
            runner.tell_recorders("ship")
            runner.execute()
    except Exception as exc:
        runner.bad += 1
        runner.report.update(passed=False, error=str(exc), step=runner.doing)
        runner.say(f"STOP {runner.doing}: {exc!r}")
    finally:
        runner.over.set()
        runner.watchdog.cancel()
        runner.job.terminate()
        for job in [runner.job, *runner.earlier]:
            if not job.wait_empty(60):
                runner.bad += 1
                runner.report["passed"] = False
                runner.say(f"STOP {job.active()} processes still in the run's job")
        (runner.out / "dated-result.json").write_text(json.dumps(runner.report, indent=2), encoding="utf-8")
    runner.say(f"{'FAILED' if runner.bad else 'PASSED'} dated save check. {runner.result}")
    return int(bool(runner.bad))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("era", nargs="?", choices=INPUTS)
    parser.add_argument("--inputs", type=Path)
    parser.add_argument("--z4", type=Path)
    parser.add_argument("--work", type=Path)
    parser.add_argument("--profiles", type=Path)
    parser.add_argument("--keywords", type=Path, help="keywords.tsv for a binary save")
    parser.add_argument("--month-end", action="store_true")
    parser.add_argument("--plan", action="store_true")
    parser.add_argument("--finished", nargs="+", type=Path, metavar="RUN")
    args = parser.parse_args()
    if args.finished:
        if args.era or args.z4 or args.month_end or args.profiles:
            parser.error("--finished takes its schedule, recorder and profile from the play")
    elif not all((args.era, args.z4, args.work, args.profiles, args.inputs)):
        parser.error("a new play needs ERA --inputs DIR --z4 DIR --work DIR --profiles DIR")
    failed = 0
    for play in args.finished or [None]:
        options = argparse.Namespace(**vars(args))
        options.finished = play
        try:
            failed |= run_one(options)
        except (Stop, OSError, KeyError, ValueError) as exc:
            print(f"STOP {play or args.era}: {exc}", file=sys.stderr, flush=True)
            failed = 1
    return failed


if __name__ == "__main__":
    sys.exit(main())
