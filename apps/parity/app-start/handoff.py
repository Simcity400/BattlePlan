"""One Windows restart in a new folder, with the recording and profile private.

python apps/parity/app-start/handoff.py PROGRAM OUT CASE
Run each CASE separately under a card ticket. OUT must be new.
"""
import argparse
import json
import msvcrt
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
from contextlib import contextmanager
from types import SimpleNamespace
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[3]
sys.path[:0] = [str(ROOT / "parity/app-start"), str(ROOT / "tools/blood")]
import asks
import start

CASES = ("again-file", "again-empty", "question-file", "question-empty", "resume", "adapter")


def command(program, env, *words):
    answer = subprocess.run([program, *words], capture_output=True, timeout=20,
                            env={**env, "BATTLEPLAN_CLI_SHIM": "1"})
    if answer.returncode:
        raise RuntimeError(words, answer.stdout[-500:], answer.stderr[-500:])
    return json.loads(answer.stdout)["result"]


def adapter(program, folder, env, available):
    """A hidden session may advertise itself only after obtaining the requested device."""
    agent = Path(env["BATTLEPLAN_AGENT_DIR"])
    name = "adapter-restart"
    record = agent / "sessions" / name / "session.json"
    attempts = []
    for number in (1, 2):
        available()
        (record.parent / f"run-{number}").mkdir(parents=True)
        args = [program, "session-host", "--id", name, "--agent-dir", agent,
                "--game", folder / "private/game", "--user", folder / "private/user",
                "--keep", "--run", str(number)]
        requested = dict(env)
        if number == 1:
            requested["WGPU_ADAPTER_NAME"] = "battleplan-deliberately-absent-adapter"
        else:
            requested.pop("WGPU_ADAPTER_NAME", None)
        with (folder / f"session-{number}.log").open("wb") as log:
            child = subprocess.Popen(args, env=requested, cwd=folder, stdout=log, stderr=log)
            try:
                def ready():
                    try:
                        return json.loads(record.read_bytes()).get("pid") == child.pid
                    except (FileNotFoundError, json.JSONDecodeError):
                        return False

                if not start.until(lambda: ready() or child.poll() is not None, 32):
                    raise TimeoutError("session neither announced itself nor exited")
                announced = ready()
                if announced:
                    command(program, env, "session", "stop", name)
                result = (child.wait(timeout=20), announced)
                print("session", number, "exit and announced", result, flush=True)
                attempts.append(result)
            finally:
                if child.poll() is None:
                    child.terminate()
                    child.wait(timeout=10)
    assert attempts == [(3, False), (0, True)], attempts


def resume(program, folder, env, available):
    """Keep a settings save blocked while another launch waits for the profile."""
    history = folder / "history.battleplan"
    other = folder / "other.battleplan"
    shutil.copyfile(asks.recording("agent-history"), history)
    shutil.copyfile(asks.recording("agent-switch"), other)
    data = folder / "data"
    config = data / "BattlePlan"

    def ask(*words):
        available()
        return command(program, env, *words, "--data", data)

    @contextmanager
    def window(label, *words):
        with (folder / f"{label}.log").open("wb") as log:
            process = start.Program(program, ["--data", data, *words], env, log, False, 2)
            try:
                yield process
            finally:
                if process.code() is None:
                    handle = start.window_of(process.pid)
                    if handle:
                        start.user.PostMessageW(handle, start.CLOSE, 0, 0)
                    if not start.until(lambda: process.code() is not None, 15):
                        process.kill()

    def ready(process, path, branch, hour):
        def matches():
            state = ask("app", "state", "--session", "window")
            recording = state.get("recording") or {}
            return (Path(recording.get("path") or ".") == path and recording["branch"] == branch
                    and (state.get("playhead") or {}).get("hour") == hour)

        assert start.until(lambda: start.window_of(process.pid), 24)
        handle = start.window_of(process.pid)
        assert start.until(lambda: start.is_drawn(start.picture_of(handle)), 10)
        assert start.until(matches, 25), (path.name, branch, hour)
        print("drawn", path.name, branch, hour, flush=True)
        return handle

    def light(*change):
        reply = ask("app", "settings", "--session", "window", *change, "--match", "appearance.scheme")
        assert reply["settings"][0]["value"] == "Light"

    branches = ask("recording", "branches", history)["branches"]
    alternate = next(b for b in branches if not b["main"] and b["end"]["hour"] > b["start"]["hour"])
    branch, hour = alternate["number"], alternate["end"]["hour"] - 1
    script = folder / "choose.json"
    script.write_text(json.dumps([{"app": {"Open": str(history)}}, "settle",
                                  {"app": {"Campaign": [0, {"ChooseBranch": branch}]}}, "settle"]), encoding="utf-8")
    available()
    subprocess.run([program, "--data", data, "--headless", "--script", script], env=env, check=True, timeout=35)
    notes = config / "campaign-notes.json"
    campaigns = json.loads(notes.read_bytes())["document"]["campaigns"]
    identity, saved = next(iter(campaigns.items()))
    assert saved["branch"] == branch
    with window("first", history, "--hour", hour) as first:
        handle = ready(first, history, branch, hour)
        with (config / "settings.lock").open("a+b") as lock:
            lock.seek(0)
            msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
            light("--set", "appearance.scheme=Light", "--no-settle")
            closed = time.monotonic()
            assert start.user.PostMessageW(handle, start.CLOSE, 0, 0)
            assert start.until(lambda: not start.window_of(first.pid), 1)
            time.sleep(max(0, closed + 0.1 - time.monotonic()))
            with window("waiting") as second:
                time.sleep(2)
                assert first.code() is None and second.code() is None and not start.boxes_of(second.pid)
                lock.close()
                ready(second, history, branch, hour)
                assert first.code() == 0
                light()
                assert json.loads((config / "settings.json").read_bytes())["document"]["appearance"]["scheme"] == "Light"
            assert second.code() == 0
    with window("explicit", other, "--hour", 23) as third:
        ready(third, other, 0, 23)
    assert third.code() == 0
    with window("automatic") as fourth:
        ready(fourth, other, 0, 23)
        light()
    assert fourth.code() == 0
    previous = json.loads(notes.read_bytes())["document"]["campaigns"][identity]
    assert previous["branch"] == branch and previous["place"]["hour"] == hour
    assert not list(config.glob("*.previous-*.json")) and not list(config.glob("*.damaged-*.json"))


def exercise(program, folder, case, available=lambda: None):
    env = asks.private_environment(folder, program)
    env.update(USERPROFILE=str(folder / "private"), TEMP=str(folder), TMP=str(folder), SDL_AUDIO_DRIVER="dummy")
    env.pop("BATTLEPLAN_CLI_SHIM", None)
    native = start.Program

    def launch(*args):
        available()
        return native(*args)

    with patch.dict(os.environ, env, clear=True), patch.object(start, "Program", launch):
        available()
        if case == "adapter":
            adapter(program, folder, env, available)
        elif case == "resume":
            resume(program, folder, env, available)
        else:
            recording = folder / "fixture.battleplan"
            shutil.copyfile(asks.recording("fixture8"), recording)
            options = SimpleNamespace(program=program, file=recording, within=32)
            words = [str(recording)] if case.endswith("-file") else []
            if case.startswith("again-"):
                failure, seen = start.again_once(options, folder, words, 2, 0.2, 0.1)
            else:
                failure, seen = start.asks_once(options, folder, words)
            print(seen, flush=True)
            if failure:
                raise RuntimeError(failure)
    print("PASS", case)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("program", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("case", choices=CASES)
    args = parser.parse_args()
    args.out.mkdir()
    os.environ["BATTLEPLAN_BLOOD_SCRATCH"] = str(args.out.resolve())
    exercise(args.program.resolve(), args.out.resolve(), args.case)
