"""Run under a card ticket. Compare the two live apps, never a recording or profile in place."""

import argparse
from collections import Counter
from contextlib import contextmanager
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import time

from PIL import Image, ImageChops


GOLDEN = runpy.run_path(str(Path(__file__).resolve().parents[2] / "tools/map_golden.py"))
INPUTS = [
    ("click", ["click", "map:3200,1500"]),
    ("box", ["drag", "map:3200,1500", "--by", "128,80", "--button", "primary"]),
    ("pan", ["key", "Right", "--seconds", "0.5"]),
    ("drag", ["drag", "map:3200,1500", "--by", "150,0", "--button", "middle"]),
    ("choose-walk", ["key", "F12"]),
    ("walk", ["click", "at:800,400"]),
    ("walking", ["key", "W", "--seconds", "0.5"]),
    ("fly", ["key", "F12"]),
    ("flying", ["key", "W", "--seconds", "0.5"]),
]


@contextmanager
def session(folder, app, recording, profile, deadline):
    folder.mkdir()
    shutil.copytree(app, folder / "run")
    home = folder / "home"
    (home / "BattlePlan").mkdir(parents=True)
    shutil.copyfile(profile, home / "BattlePlan/settings.json")
    copy = folder / recording.name
    shutil.copyfile(recording, copy)
    env = dict(os.environ, APPDATA=str(home), LOCALAPPDATA=str(home), USERPROFILE=str(home),
               BATTLEPLAN_CACHE=str(folder / "cache"), BATTLEPLAN_AGENT_DIR=str(folder / "agent"))
    program = folder / "run/battleplan.exe"
    calls = folder / "calls.jsonl"

    def call(*args, expected_error=None):
        remaining = deadline - time.monotonic()
        stopping = args[:2] == ("session", "stop")
        if remaining <= 0 and not stopping:
            raise TimeoutError(f"{folder.name} exceeded the comparison time at {args}")
        words = list(args)
        if words[0] == "app":
            words.extend(["--session", "places"])
        result = subprocess.run([program, *words], cwd=program.parent, env=env, capture_output=True,
                                timeout=20 if stopping else min(110, remaining), creationflags=subprocess.CREATE_NO_WINDOW)
        entry = [words, result.returncode, result.stderr.decode(errors="replace")]
        if not result.returncode and words[:3] == ["app", "map", "--report"]:
            report = json.loads(result.stdout).get("result", {}).get("report", {})
            entry.append({key: report.get(key) for key in ("loaded", "waiting", "shown")})
        with calls.open("a", encoding="utf-8") as log:
            log.write(json.dumps(entry) + "\n")
        if expected_error:
            answer = json.loads(result.stdout)
            if answer.get("error", {}).get("code") == expected_error:
                return answer["error"]
            raise RuntimeError(f"{folder.name} {words}: expected {expected_error}, got {result.stdout[:300]!r}")
        if result.returncode:
            raise RuntimeError(f"{folder.name} {words}: {result.returncode} {result.stdout[-400:]!r} {result.stderr[-200:]!r}")
        return json.loads(result.stdout)["result"]

    def report(label, *args, unavailable=False):
        if unavailable:
            error = call("app", "map", "--report", *args, expected_error="map.modeUnavailable")
            value = {"camera": None, "report": {"code": error["code"], "message": error["message"]}}
            (folder / f"{label}.json").write_text(json.dumps(value, indent=2), encoding="utf-8")
            print(folder.name, label, error["code"], flush=True)
            return value
        answer = call("app", "map", "--report", *args)
        try:
            while True:
                current = answer["report"]
                if current["loaded"] and current["shown"] and not current["shown"]["stale"]:
                    break
                call("app", "wait", "--seconds", "1")
                answer = call("app", "map", "--report")
        finally:
            value = {"camera": answer["camera"], "report": answer["report"]}
            (folder / f"{label}.json").write_text(json.dumps(value, indent=2), encoding="utf-8")
        print(folder.name, label, value["report"]["mode"], flush=True)
        return value

    def picture(label):
        call("app", "wait", "--seconds", "1")
        image = call("app", "shot")["path"]
        shutil.copyfile(image, folder / f"{label}.png")

    try:
        call("session", "start", "places", "--size", "1280x720", "--scale", "1", "--idle", "60", "--from-profile")
        call("app", "open", str(copy), "--timeout", "90")
        bounds = call("app", "state")["recording"]
        call("app", "show", "map", "--timeout", "60")
        initial = report("opening")
        yield call, report, picture, bounds, initial
    finally:
        call("session", "stop", "places")


def check_opening_warnings(report):
    for line, count in Counter(report["warnings"]).items():
        if count > 1:
            raise ValueError(f"Data Limitations lists the same warning {count} times on opening: {line}")


def play(call, report, picture, bounds, modes):
    first, last = bounds["first"]["hour"], bounds["last"]["hour"]
    for name, share, step, extra in sorted(GOLDEN["SCENES"], key=lambda scene: "--camera" in scene[3]):
        options = dict(zip(extra[::2], extra[1::2]))
        start = first + int((last - first - step * GOLDEN["FRAMES"]) * share)
        if "--fog" in options:
            call("app", "settings", "--set", "map.fog=" + options["--fog"])
        for index in range(GOLDEN["FRAMES"]):
            hour = start + index * step
            call("app", "playback", "--seek", str(hour))
            label = f"{name}-{index}"
            move = ["--move", options["--camera"]] if "--camera" in options else []
            value = report(label, "--mode", options.get("--map-mode", "default"), *move)
            if value["report"]["shown"]["hour"]["hour"] != hour:
                raise ValueError(f"{label} did not reach hour {hour}")
            picture(label)
    call("app", "settings", "--set", "map.fog=on")
    for mode, unavailable in modes.items():
        value = report(f"mode-{mode}", "--mode", mode, "--move", "3200,1500,400", unavailable=unavailable)
        if not unavailable and value["report"]["mode"] != mode:
            raise ValueError(f"requested {mode}, got {value['report']['mode']}")
    report("start-far", "--mode", "default", "--move", "3200,1500,3000")
    call("app", "click", "map:3200,1500")
    report("far-click")
    picture("far-click")
    call("app", "key", "Escape")
    report("start-input", "--mode", "default", "--move", "3200,1500,110")
    exercise_input(call, report, picture)


def exercise_input(call, report, picture):
    for label, command in INPUTS:
        call("app", *command)
        report(label)
        picture(label)


def planned(modes):
    pictures = {"far-click", *(label for label, _ in INPUTS)}
    for name, *_ in GOLDEN["SCENES"]:
        pictures.update(f"{name}-{i}" for i in range(GOLDEN["FRAMES"]))
    reports = pictures | {"opening", "start-far", "start-input"} | {f"mode-{mode}" for mode in modes}
    return {f"{label}.json" for label in reports} | {f"{label}.png" for label in pictures}


def compare(root, modes):
    left, right = root / "rust", root / "blood"
    names = planned(modes)
    differences = []
    for name in sorted(names):
        a, b = left / name, right / name
        if not a.exists() or not b.exists():
            differences.append([name, "missing"])
        elif a.suffix == ".json":
            one, two = (json.loads(p.read_bytes()) for p in (a, b))
            if one != two:
                fields = sorted(key for key in one["report"].keys() | two["report"].keys()
                                if key not in one["report"] or key not in two["report"]
                                or one["report"][key] != two["report"][key])
                if one.get("camera") != two.get("camera"):
                    fields.append("camera")
                differences.append([name, fields])
        else:
            with Image.open(a) as one, Image.open(b) as two:
                if one.size != two.size:
                    differences.append([name, "size"])
                else:
                    rect = ImageChops.difference(one.convert("RGB"), two.convert("RGB")).getbbox()
                    if rect:
                        differences.append([name, rect])
    (root / "differences.json").write_text(json.dumps(differences, indent=2), encoding="utf-8")
    print(f"{len(names)} comparisons, {len(differences)} differences", differences[:10])
    return bool(differences) or not names


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("rust", "blood", "recording", "profile", "out"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    root = args.out.resolve()
    root.mkdir()
    modes = {}
    failures = []
    deadline = time.monotonic() + 560
    for side, app in [("rust", args.rust), ("blood", args.blood)]:
        try:
            with session(root / side, app, args.recording, args.profile, deadline) as run:
                initial = run[4]
                check_opening_warnings(initial["report"])
                if side == "rust":
                    modes = {item["token"]: item["unavailable"] is not None for item in initial["report"]["modes"]}
                    if len(modes) != 17:
                        raise ValueError(f"Expected 17 modes in this recording, got {modes}")
                play(*run[:4], modes)
        except (RuntimeError, TimeoutError, ValueError, KeyError, subprocess.TimeoutExpired) as error:
            print(error, flush=True)
            failures.append(str(error))
            if not modes:
                break
    (root / "failures.txt").write_text("\n".join(failures), encoding="utf-8")
    if not (root / "blood").is_dir():
        return 1
    return int(compare(root, modes) or bool(failures))


if __name__ == "__main__":
    raise SystemExit(main())
