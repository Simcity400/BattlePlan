"""Tests for tools/cache_warmer.py and its start from tools/setup_worktree.py: python tools/cache_warmer_test.py"""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import textwrap
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import cache_warmer
import setup_worktree

FAKE_CARGO = textwrap.dedent("""\
    import json, os, pathlib, sys, time
    args = sys.argv[1:]
    with open(os.environ["FAKE_CARGO_RECORD"], "a", encoding="utf-8") as out:
        out.write(json.dumps({"args": args, "cwd": os.getcwd(), "env": dict(os.environ)}) + "\\n")
    if os.environ.get("FAKE_CARGO_HANG"):
        pathlib.Path(os.environ["FAKE_CARGO_HANG"]).mkdir()
        time.sleep(3600)
    print("mbx[cache]: 7 hits, 2 misses")
    sys.exit(1 if os.environ.get("FAKE_CARGO_FAIL") in args else 0)
""")


class Clock:
    def __init__(self):
        self.now = 1_800_000_000

    def __call__(self):
        self.now += 5
        return self.now


class Stop(Exception):
    pass


class Warmer(unittest.TestCase):
    def setUp(self):
        self.work = Path(tempfile.mkdtemp(prefix="warmer-")).resolve()
        self.addCleanup(self.remove_all)
        self.repo = self.work / "repo"
        self.repo.mkdir()
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.email", "warmer@example.invalid")
        self.git("config", "user.name", "warmer")
        self.write("Cargo.toml", '[workspace]\nmembers = ["crates/*"]\n')
        self.write("crates/app-shell/Cargo.toml", '[package]\nname = "app-shell"\n[dependencies]\nlow = { path = "../low" }\n')
        self.write("crates/low/Cargo.toml", '[package]\nname = "low"\n')
        self.write("crates/other/Cargo.toml", '[package]\nname = "other"\n')
        self.commit("one")
        self.git("worktree", "add", "-q", "--detach", str(self.work / "agent"), "HEAD")
        self.lock = self.work / "hoi4_game.lock"
        self.record = self.work / "cargo.jsonl"
        bin_dir = self.work / "bin"
        bin_dir.mkdir()
        (bin_dir / "fake_cargo.py").write_text(FAKE_CARGO, encoding="utf-8")
        if os.name == "nt":
            (bin_dir / "cargo.cmd").write_text(f'@"{sys.executable}" "%~dp0fake_cargo.py" %*\n', encoding="utf-8")
        else:
            (bin_dir / "cargo").write_text(f'#!/bin/sh\nexec "{sys.executable}" "$(dirname "$0")/fake_cargo.py" "$@"\n', encoding="utf-8")
            (bin_dir / "cargo").chmod(0o755)
        clean = {name: value for name, value in os.environ.items() if name not in cache_warmer.KEYED}
        self.environ = {**clean, "PATH": str(bin_dir) + os.pathsep + clean.get("PATH", ""), "FAKE_CARGO_RECORD": str(self.record)}
        self.state = cache_warmer.State.of(self.repo)
        self.clock = Clock()

    def remove_all(self):
        subprocess.run(["git", "-C", str(self.repo), "worktree", "prune"], capture_output=True)
        import shutil
        shutil.rmtree(self.work, ignore_errors=True)

    def git(self, *args, cwd=None):
        return subprocess.run(["git", "-C", str(cwd or self.repo), *args], capture_output=True, text=True, check=True).stdout.strip()

    def write(self, name, text):
        path = self.repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def commit(self, message, empty=False):
        self.git("add", "-A")
        self.git("commit", "-q", "-m", message, *(["--allow-empty"] if empty else []))
        return self.git("rev-parse", "HEAD")

    def calls(self):
        return [json.loads(line) for line in self.record.read_text(encoding="utf-8").splitlines()] if self.record.exists() else []

    def cargo(self, **extra):
        return cache_warmer.Cargo({**self.environ, **extra}, self.lock, poll=0)

    def step(self, **extra):
        return cache_warmer.step(self.state, self.repo, self.cargo(**extra), self.clock, self.lock)

    def test_a_commit_builds_every_lane_in_its_own_clean_checkout_at_low_priority_app_first(self):
        sha = cache_warmer.enqueue(self.repo, "HEAD")
        self.assertEqual(self.step(), "done")
        calls = self.calls()
        self.assertEqual([call["args"][0] for call in calls], ["clippy", "build", "clippy", "build", "build"])
        self.assertEqual(calls[0]["args"][:5], ["clippy", "-p", "app-shell", "-p", "low"])
        self.assertNotIn("other", calls[0]["args"])
        self.assertIn("--workspace", calls[2]["args"])
        self.assertEqual(calls[-1]["args"], ["build", "--release", "-p", "app-shell"])
        checkout = Path(calls[0]["cwd"]).resolve()
        self.assertEqual(checkout, (self.work / cache_warmer.CHECKOUT).resolve())
        self.assertEqual(self.git("rev-parse", "HEAD", cwd=checkout), sha)
        for call in calls:
            self.assertEqual(call["env"]["MBX_SCHEDULER_PRIORITY"], "low")
            self.assertFalse({"-j", "--jobs", "--target-dir", "clean"} & set(call["args"]))
            self.assertFalse(any(arg.startswith(("-j", "--target-dir")) for arg in call["args"]))
        record = self.state.done(self.git("rev-parse", "HEAD^{tree}"))
        self.assertEqual((record["outcome"], record["commit"]), ("done", sha))
        self.assertEqual({lane["cache"] for lane in record["lanes"]}, {"mbx[cache]: 7 hits, 2 misses"})
        self.assertEqual(list(self.state.queue.iterdir()), [])
        self.assertIn("mbx[cache]: 7 hits, 2 misses", cache_warmer.status(self.repo))

    def test_a_commit_whose_tree_was_built_is_skipped(self):
        cache_warmer.enqueue(self.repo, "HEAD")
        self.assertEqual(self.step(), "done")
        built = len(self.calls())
        cache_warmer.enqueue(self.repo, self.commit("same content", empty=True))
        self.assertEqual(self.step(), "idle")
        self.assertEqual(len(self.calls()), built)
        self.assertEqual(list(self.state.queue.iterdir()), [])

    def test_a_failing_lane_is_recorded_and_not_retried(self):
        cache_warmer.enqueue(self.repo, "HEAD")
        self.assertEqual(self.step(FAKE_CARGO_FAIL="clippy"), "failed")
        record = self.state.done(self.git("rev-parse", "HEAD^{tree}"))
        self.assertEqual([lane["exit"] for lane in record["lanes"]], [1, 0, 1, 0, 0])
        built = len(self.calls())
        self.assertEqual(self.step(), "idle")
        self.assertEqual(len(self.calls()), built)
        self.assertIn("failed", cache_warmer.status(self.repo))

    def test_the_game_lock_stops_it_before_and_during_a_lane(self):
        cache_warmer.enqueue(self.repo, "HEAD")
        self.lock.mkdir()
        self.assertEqual(self.step(), "game lock")
        self.assertEqual(self.calls(), [])
        self.lock.rmdir()
        self.assertEqual(self.step(FAKE_CARGO_HANG=str(self.lock)), "paused")
        self.assertEqual(len(self.calls()), 1)
        self.assertIsNone(self.state.done(self.git("rev-parse", "HEAD^{tree}")))
        self.assertEqual(self.step(), "game lock")
        self.lock.rmdir()
        self.assertEqual(self.step(), "done")

    def test_the_default_branch_and_watched_branches_are_built_without_a_queue(self):
        self.git("update-ref", "refs/remotes/origin/main", "HEAD")
        self.assertEqual(self.step(), "done")
        self.git("switch", "-q", "-c", "lead")
        self.write("crates/low/src.rs", "")
        lead = self.commit("two")
        self.assertEqual(self.step(), "idle")
        self.state.watch.write_text("lead  # the lead's branch\n", encoding="utf-8")
        self.assertEqual(self.step(), "done")
        self.assertEqual(self.state.done(self.git("rev-parse", "lead^{tree}"))["commit"], lead)

    def test_a_shell_that_changes_compile_keys_is_refused(self):
        cache_warmer.enqueue(self.repo, "HEAD")
        for name in ("RUSTFLAGS", "CARGO_TARGET_DIR", "CC"):
            with self.assertRaisesRegex(cache_warmer.Refused, name):
                self.step(**{name: "x"})
            with self.assertRaisesRegex(cache_warmer.Refused, name):
                cache_warmer.start(self.repo, lambda *_: self.fail("started"), {**self.environ, name: "x"})
        self.assertEqual(self.calls(), [])

    def test_one_instance_runs_and_a_crashed_instances_lock_is_taken_over(self):
        held = cache_warmer.hold_lock(self.state.lock)
        self.addCleanup(held.close)
        self.assertIsNone(cache_warmer.hold_lock(self.state.lock))
        cache_warmer.enqueue(self.repo, "HEAD")
        cache_warmer.run(self.repo, 0, self.environ, self.clock, lambda _: self.fail("waited"), self.lock)
        self.assertEqual(self.calls(), [])
        held.close()
        crash = f"import sys; sys.path.insert(0, {str(ROOT / 'tools')!r}); import cache_warmer, os, pathlib; " \
                f"assert cache_warmer.hold_lock(pathlib.Path({str(self.state.lock)!r})); " \
                f"pathlib.Path({str(self.state.pid)!r}).write_text(f'{{os.getpid()}} {{cache_warmer.identity(os.getpid())}} 0'); os._exit(9)"
        self.assertEqual(subprocess.run([sys.executable, "-c", crash]).returncode, 9)
        self.assertIsNone(cache_warmer.running(self.state))

        def pause(_):
            raise Stop

        with self.assertRaises(Stop):
            cache_warmer.run(self.repo, 0, self.environ, self.clock, pause, self.lock)
        self.assertEqual(len(self.calls()), 5)
        self.assertFalse(self.state.pid.exists())

    def test_setup_queues_the_worktrees_commit_and_starts_the_warmer_without_waiting(self):
        agent = self.work / "agent"
        started = []
        setup_worktree.warm(agent, lambda command, cwd: started.append(command))
        self.assertEqual([entry.name for entry in self.state.queue.iterdir()], [self.git("rev-parse", "HEAD", cwd=agent)])
        self.assertEqual(len(started), 1)
        self.assertEqual(started[0][1:3], [str(Path(cache_warmer.__file__).resolve()), "run"])
        self.assertEqual(self.calls(), [])

    def test_stop_ends_only_the_process_it_recorded(self):
        self.assertEqual(cache_warmer.stop(self.repo), "not running")
        child = subprocess.Popen([sys.executable, "-c", "import sys; sys.stdin.read()"], stdin=subprocess.PIPE)
        self.addCleanup(child.stdin.close)
        self.addCleanup(child.wait)
        self.addCleanup(child.kill)
        self.state.root.mkdir(parents=True, exist_ok=True)
        self.state.pid.write_text(f"{child.pid} not-its-identity 0", encoding="utf-8")
        self.assertEqual(cache_warmer.stop(self.repo), "not running")
        self.assertIsNone(child.poll())
        self.state.pid.write_text(f"{child.pid} {cache_warmer.identity(child.pid)} 0", encoding="utf-8")
        self.assertEqual(cache_warmer.stop(self.repo), f"stopped process {child.pid}")
        self.assertIsNotNone(child.wait())


if __name__ == "__main__":
    unittest.main()
