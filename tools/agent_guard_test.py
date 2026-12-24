"""Tests for tools/agent_guard.py: python tools/agent_guard_test.py"""

import io
import json
from pathlib import Path
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import agent_guard


def rules(command, powershell=False):
    return [rule for rule, _ in agent_guard.check(command, powershell)]


class Refusals(unittest.TestCase):
    def test_killing_by_name_is_refused_and_by_captured_pid_is_not(self):
        self.assertEqual(rules("Stop-Process -Name hoi4"), ["kill-by-name"])
        self.assertEqual(rules("Get-Process recorder | Stop-Process -Force"), ["kill-by-name"])
        self.assertEqual(rules("taskkill /F /IM battleplan-cli.exe"), ["kill-by-name"])
        self.assertEqual(rules("pkill -f battleplan"), ["kill-by-name"])
        self.assertEqual(rules("Stop-Process -Id $pid"), [])
        self.assertEqual(rules("kill 4242"), [])
        self.assertEqual(rules("taskkill /PID 4242"), [])

    def test_only_tagged_or_addressed_stash_use_passes(self):
        self.assertEqual(rules("git stash"), ["git-stash"])
        self.assertEqual(rules("git stash pop"), ["git-stash"])
        self.assertEqual(rules("git stash push -u"), ["git-stash"])
        self.assertEqual(rules("git stash push -u -m audit-1"), [])
        self.assertEqual(rules("git stash list --format='%H %gs'"), [])
        self.assertEqual(rules("git stash apply 1a2b3c"), [])

    def test_the_shared_cargo_cache_is_left_alone(self):
        self.assertEqual(rules("python tools/cargo.py build --target-dir C:/t -p recorder"), ["cargo-target-dir"])
        self.assertEqual(rules("CARGO_TARGET_DIR=x python tools/cargo.py build"), ["cargo-target-dir"])
        self.assertEqual(rules("$env:CARGO_TARGET_DIR = 'x'; python tools/cargo.py build"), ["cargo-target-dir"])
        self.assertEqual(rules("python tools/cargo.py clippy -j 4 -p a"), ["cargo-jobs"])
        self.assertEqual(rules("python tools/cargo.py build --jobs=2"), ["cargo-jobs"])
        self.assertEqual(rules("echo $CARGO_TARGET_DIR"), [])
        self.assertEqual(rules("python tools/cargo.py build --release -p app-shell"), [])

    def test_bare_build_commands_name_the_entry_point(self):
        for command in ("build", "clippy", "test -p replay -- spool", "run", "rustc", "+nightly --locked build"):
            refusal = dict(agent_guard.check("cargo " + command))
            self.assertIn("python tools/cargo.py", refusal["cargo-entry"])
        self.assertEqual(rules("cargo test -p replay"), ["cargo-entry", "test-suite"])
        self.assertEqual(rules("cargo build --jobs=2"), ["cargo-entry", "cargo-jobs"])
        self.assertEqual(rules("cargo build --target-dir scratch"), ["cargo-entry", "cargo-target-dir"])
        self.assertEqual(rules("python tools/cargo.py --local run -- cargo"), [])
        self.assertEqual(rules("python tools/cargo.py --portable test -p replay"), ["test-suite"])

    def test_cargo_check_points_at_clippy(self):
        self.assertEqual(rules("cargo check -p replay"), ["cargo-check"])
        self.assertEqual(rules("cargo +nightly check"), ["cargo-check"])
        self.assertEqual(rules("python tools/cargo.py clippy -p replay --all-targets --no-deps"), [])

    def test_a_test_run_names_its_crate_and_its_test(self):
        self.assertEqual(rules("python tools/cargo.py test"), ["test-suite"])
        self.assertEqual(rules("python tools/cargo.py test -p replay"), ["test-suite"])
        self.assertEqual(rules("python tools/cargo.py test --workspace -- spool"), ["test-suite"])
        self.assertEqual(rules("python tools/cargo.py nextest run -p replay"), ["test-suite"])
        self.assertEqual(rules("python tools/cargo.py test -p replay --test format"), ["test-suite"])
        self.assertEqual(rules("python tools/cargo.py test -p replay -- spool_recovers"), [])
        self.assertEqual(rules("python tools/cargo.py test -p replay spool_recovers"), [])
        self.assertEqual(rules("python tools/cargo.py nextest run -p replay spool_recovers"), [])
        self.assertEqual(rules("python tools/cargo.py test -p replay --features test-support -- spool"), [])
        self.assertEqual(rules("python tools/boat.py test -p replay"), ["test-suite"])
        self.assertEqual(rules("python tools/boat.py test -p replay -- spool_recovers"), [])
        self.assertEqual(rules("python tools/boat.py clippy -p replay --all-targets --no-deps"), [])
        self.assertEqual(rules("python tools/boat.py build --release -p app-shell"), [])

    def test_the_recorder_cli_needs_its_own_out(self):
        self.assertEqual(rules("target/release/battleplan-cli.exe dev record --once"), ["recorder-out"])
        self.assertEqual(rules(r"& .\target\release\battleplan-cli.exe dev record --once --user-dir D:/u"), ["recorder-out"])
        self.assertEqual(rules("battleplan-recorder.exe record"), ["recorder-out"])
        self.assertEqual(rules("battleplan-recorder.exe attach --once"), ["recorder-out"])
        self.assertEqual(rules("battleplan-recorder.exe dev record --once"), ["recorder-out"])
        self.assertEqual(rules("battleplan-recorder.exe dev record --cache-dir --out --once"), ["recorder-out"], "--cache-dir takes --out as its folder")
        self.assertEqual(rules("battleplan-cli.exe dev record --cache-dir --out --once"), ["recorder-out"])
        self.assertEqual(rules("battleplan-cli.exe dev record --user-dir --out --once"), ["recorder-out"])
        self.assertEqual(rules("battleplan-recorder.exe dev --once"), ["recorder-out"], "a dev call that names no tool records")
        self.assertEqual(rules("battleplan-recorder.exe dev clock --pid 12"), [])
        self.assertEqual(rules(r"& .\target\debug\battleplan-recorder.exe dev record --once"), ["recorder-out"])
        self.assertEqual(rules("battleplan-recorder.exe dev record --once --out D:/scratch/cap"), [])
        self.assertEqual(rules("battleplan-recorder.exe dev record --help"), [])
        self.assertEqual(rules("battleplan-recorder.exe dev inspect D:/scratch/cap/a.battleplan"), [])
        self.assertEqual(rules("battleplan-cli.exe dev record --once --out D:/scratch/cap"), [])
        self.assertEqual(rules("battleplan-cli.exe dev record --help"), [])
        self.assertEqual(rules("battleplan-cli.exe record start"), [], "the tray app's recording is the user's own")
        self.assertEqual(rules("battleplan-cli.exe dev inspect D:/scratch/cap/a.battleplan"), [])
        self.assertEqual(rules("battleplan-recorder.exe"), [])

    def test_user_data_is_read_but_never_written(self):
        self.assertEqual(rules(r"Remove-Item -Recurse $env:LOCALAPPDATA\BattlePlan\captures\x"), ["user-data"])
        self.assertEqual(rules(r"rm -rf ~/AppData/Local/BattlePlan/cache"), ["user-data"])
        self.assertEqual(rules(r"cp a.battleplan %LOCALAPPDATA%\BattlePlan\captures"), ["user-data"])
        self.assertEqual(rules(r"cp %LOCALAPPDATA%\BattlePlan\captures\a.battleplan D:\scratch"), [])
        self.assertEqual(rules(r"Get-ChildItem $env:LOCALAPPDATA\BattlePlan"), [])
        self.assertEqual(rules('echo x > "$LOCALAPPDATA/BattlePlan/settings.json"'), ["user-data"])

    def test_the_game_launches_only_under_the_lock(self):
        self.assertEqual(rules(r"powershell -File tools\smoke.ps1 -Action Launch -ContinueLastSave"), ["game-lock"])
        self.assertEqual(rules(r"python tools/dev.py run --game --label l -- powershell -File tools/smoke.ps1 -Action Launch -ContinueLastSave"), [])
        self.assertEqual(rules(r"powershell -File tools\smoke.ps1 -Action Smoke"), [])
        self.assertEqual(rules(r"& 'F:\Games\hoi4.exe' -debug", powershell=True), ["game-lock"])
        self.assertEqual(rules("start steam://rungameid/394360"), ["game-lock"])
        self.assertEqual(rules(r"$exe = 'F:\Games\hoi4.exe'; Get-FileHash $exe", powershell=True), [])

    def test_text_is_not_a_command(self):
        for text in ("git commit -F - <<'EOF'\nRecorder tests: cargo check is gone\n\ngit stash\npkill hoi4\nEOF",
                     "cat >> notes.txt <<EOF\ncargo test; Recorder panel & git stash\nEOF",
                     "git commit -m 'Recorder panel: say more\n\ncargo check no longer runs'",
                     "grep -rn 'smoke.ps1 -Action Launch\\|cargo test' docs",
                     "sed -n 5p tools/cargo.py # cargo test",
                     "which cargo rustc",
                     "command -v cargo rustc python",
                     "python x.py box 'cd /home/user && CARGO_TARGET_DIR=/t cargo test'"):
            self.assertEqual(rules(text), [], text)
        self.assertEqual(rules("cat <<'EOF' > a.txt\ncargo check\nEOF\ngit stash"), ["git-stash"], "what follows a heredoc is read again")
        self.assertEqual(rules("$body = @'\ncargo check\n'@\ngit stash", powershell=True), ["git-stash"])

    def test_what_runs_inside_another_command_is_found(self):
        for text in ("bash -c 'cargo check'", "bash <<'EOF'\ncargo check\nEOF", "x=$(cargo check 2>&1)", 'echo "$(cargo check)"', "if cargo check; then ls; fi",
                     "(cd a && cargo check)", "nice -n 15 timeout 600 cargo check", "RUST_LOG=info cargo check", 'powershell -Command "cargo check"',
                     "python tools/dev.py run --label x -- cargo check", "for c in a b; do cargo check -p $c; done"):
            self.assertEqual(rules(text), ["cargo-check"], text)
        self.assertEqual(rules("$o = cargo check 2>&1 | Out-String", powershell=True), ["cargo-check"])
        self.assertEqual(rules("Get-Content a | ForEach-Object { cargo check -p $_ }", powershell=True), ["cargo-check"])

    def test_a_redirection_is_not_an_argument(self):
        for end in (" 2>&1 | tail -5", " > t.log 2>&1", " 2>/dev/null", " &> t.log"):
            self.assertEqual(rules("python tools/cargo.py test -p replay" + end), ["test-suite"], end)
            self.assertEqual(rules("python tools/cargo.py test -p replay -- spool_recovers" + end), [], end)
            self.assertEqual(rules("kill 2051 2049" + end), [], end)

    def test_a_name_that_matches_every_test_is_no_name(self):
        for name in ("_", "::", "tests", "tests::"):
            self.assertEqual(rules(f"python tools/cargo.py test -p replay -- {name}"), ["test-suite"], name)
        self.assertEqual(rules("python tools/cargo.py nextest run -p replay -E 'test(spool_recovers)'"), [])

    def test_asking_runs_nothing(self):
        for text in ("cargo nextest --version", "python tools/boat.py test --help", "cargo check --help | head -1",
                     "python tools/agent_guard.py -- cargo test -p replay", "battleplan-cli dev record -h"):
            self.assertEqual(rules(text), [], text)
        self.assertEqual(rules("cargo run -p battleplan-cli -- --help"), ["cargo-entry"], "that help is the program's, which is built first")

    def test_an_agent_stops_its_own_process_and_no_other(self):
        for text in ("kill %1", "kill -0 $pid", "sleep 9 & P=$!; kill $P 2>/dev/null", "taskkill //PID 41 //F"):
            self.assertEqual(rules(text), [], text)
        self.assertEqual(rules("Get-Process hoi4 | ForEach-Object { Stop-Process -Id $_.Id }", powershell=True), ["kill-by-name"])
        self.assertEqual(rules("Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'final.exe' } | ForEach-Object { Stop-Process -Id $_.ProcessId }", powershell=True), ["kill-by-name"])
        self.assertEqual(rules("Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -like 'D:\\mine\\*' } | ForEach-Object { Stop-Process -Id $_.ProcessId }", powershell=True), [])

    def test_a_search_names_its_folder(self):
        self.assertEqual(rules("find / -name vec.blood 2>/dev/null"), ["whole-drive"])
        self.assertEqual(rules("find /c -iname '*trace*'"), ["whole-drive"])
        self.assertEqual(rules("find /c/battle-plan -name '*.rs'"), [])
        self.assertEqual(rules("find / -maxdepth 1"), [])
        self.assertEqual(rules("read -t 9 < <(tail -f /dev/null)"), ["endless-tail"])
        self.assertEqual(rules("diff <(tail -1 a.log 2>/dev/null) b"), [])

    def test_each_segment_of_a_chain_is_checked(self):
        self.assertEqual(rules("git status && git stash; cargo check"), ["git-stash", "cargo-check"])
        self.assertEqual(rules('git commit -m "no git stash here; cargo check"'), [])


class RealCommands(unittest.TestCase):
    """Commands our agents ran, from evals/guard.jsonl: which ones the guard must refuse, and which it once refused wrongly."""

    def test_each_is_refused_or_allowed_as_it_should_be(self):
        lines = (Path(__file__).resolve().parent / "evals" / "guard.jsonl").read_text(encoding="utf-8").splitlines()
        for case in map(json.loads, lines):
            if "blind" not in case:
                with self.subTest(case["command"][:200]):
                    self.assertEqual("refuse" if rules(case["command"]) else "allow", case["expected"])


class Hook(unittest.TestCase):
    def run_hook(self, command):
        stdin, stderr = sys.stdin, sys.stderr
        sys.stdin, sys.stderr = io.StringIO(json.dumps({"tool_name": "Bash", "tool_input": {"command": command}})), io.StringIO()
        try:
            return agent_guard.main(["--hook"]), sys.stderr.getvalue()
        finally:
            sys.stdin, sys.stderr = stdin, stderr

    def test_a_queued_background_run_gets_the_longest_limit(self):
        def limit(command, **given):
            changed = agent_guard.lengthened({"command": command, "run_in_background": True, **given})
            return changed and changed["timeout"]

        self.assertEqual(limit("python tools/cargo.py test -p replay -- spool 2>&1 | tail -5"), 7_200_000)
        self.assertEqual(limit("cd a && python tools/boat.py clippy -p replay", timeout=600_000), 7_200_000)
        self.assertIsNone(limit("python tools/cargo.py build", timeout=7_200_000))
        self.assertIsNone(limit("python tools/cargo.py build", run_in_background=False))
        self.assertIsNone(limit("python serve.py"))

    def test_a_refusal_blocks_the_call_and_says_why(self):
        code, said = self.run_hook("git stash")
        self.assertEqual(code, 2)
        self.assertIn("agent-guard git-stash:", said)
        self.assertEqual(self.run_hook("git status"), (0, ""))


if __name__ == "__main__":
    unittest.main()
