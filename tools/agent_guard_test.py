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

    def test_a_wait_leaves_no_tail_behind(self):
        self.assertEqual(rules("until x; do read -t 10 < <(tail -f /dev/null); done"), ["endless-tail"])
        self.assertEqual(rules("tail -5 log 2>/dev/null"), [])

    def test_a_test_run_names_what_it_tests(self):
        for command in ("python tools/blood.py test", "PATCHED=1 python tools/blood.py test --guard", "python tools/blood.py test --slowest 5"):
            self.assertEqual(rules(command), ["test-suite"], command)
        for command in ("python tools/blood.py test pkg/record", "python tools/blood.py test -k rows", "python tools/blood.py test --slowest 5 pkg/record pkg/value", "python tools/blood.py check",
                        "python tools/blood.py ci", "grep test tools/blood.py"):
            self.assertEqual(rules(command), [], command)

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

        self.assertEqual(rules("battleplan-recorder-cli inspect a.battleplan"), ["recorder-cli-gone"])
        self.assertEqual(rules("recorder.exe record --out D:/scratch/cap"), ["recorder-cli-gone"])
        self.assertEqual(rules("build/release/recorder.exe record --once"), ["recorder-cli-gone"])
        self.assertEqual(rules("recorder --once"), ["recorder-cli-gone"])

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

        self.assertEqual(rules(r"python tools/blood.py ticket game -- powershell -File tools/smoke.ps1 -Action Launch -ContinueLastSave"), [])
        self.assertEqual(rules(r"python tools/blood.py ticket heavy,game --why pan -- powershell -File tools/smoke.ps1 -Action Launch"), [])
        self.assertEqual(rules(r"python tools/blood.py ticket heavy --why game -- powershell -File tools/smoke.ps1 -Action Launch"), ["game-lock"])

    def test_the_game_itself_is_started_only_under_the_lock(self):
        self.assertEqual(rules(r"& 'D:\copy of the game\hoi4.exe' -debug"), ["game-lock"])
        self.assertEqual(rules("Start-Process D:/game/hoi4.exe"), ["game-lock"])
        self.assertEqual(rules("steam -applaunch 394360"), ["game-lock"])
        self.assertEqual(rules("start steam://rungameid/394360"), ["game-lock"])
        self.assertEqual(rules("python tools/blood.py ticket game -- D:/game/hoi4.exe -debug"), [])
        self.assertEqual(rules("nice -n 10 python tools/blood.py ticket game -- steam -applaunch 394360"), [])
        for command in ("$p = Start-Process D:/game/hoi4.exe -PassThru", "$p = (Start-Process D:/game/hoi4.exe -PassThru).Id",
                        "if (-not (Get-Process hoi4)) { Start-Process D:/game/hoi4.exe }", "Invoke-Item D:/game/hoi4.exe", "cd D:/game && ./hoi4.exe",
                        "FOO=1 D:/game/hoi4.exe -debug", "env FOO='a b' D:/game/hoi4.exe", "nohup D:/game/hoi4.exe &", "nice -n 10 timeout 60s D:/game/hoi4.exe",
                        r"/d/Hearts\ of\ Iron\ IV/hoi4.exe -debug", "powershell -Command D:/game/hoi4.exe", "powershell -NoProfile -Command \"& 'D:/my game/hoi4.exe'\"",
                        "bash -lc 'cd /d/game && ./hoi4.exe'", 'cmd /c start "" "D:/game/hoi4.exe"', "$exe = 'D:/game/hoi4.exe'; Start-Process $exe",
                        "$env:EXE = 'D:/game/hoi4.exe'; & $env:EXE -debug", 'exe=/d/game/hoi4.exe; nohup "${exe}" &', "python tools/blood.py ticket heavy -- D:/game/hoi4.exe",
                        "python tools/blood.py ticket timing --why 'a -- b' -- bash -c D:/game/hoi4.exe", "python tools/dev.py run --label l -- D:/game/hoi4.exe"):
            self.assertEqual(rules(command), ["game-lock"], command)

    def test_the_file_of_the_game_can_be_read(self):
        for command in ("ls D:/game/hoi4.exe", "grep 394360 tools/check-game-content.py", "nice -n 10 sha256sum D:/game/hoi4.exe", "HOI4_EXE=D:/game/hoi4.exe bash run.sh",
                        "bash run.sh D:/game/hoi4.exe", "bash -c 'ls -l D:/game/hoi4.exe'", "powershell -File tools/x.ps1 -GameExe D:/game/hoi4.exe",
                        "$exe = 'D:/game/hoi4.exe'; (Get-Item $exe).VersionInfo", "$p = Get-Process hoi4; if ($p) { 'it runs' }", "$OBJDUMP -d D:/game/hoi4.exe",
                        "python tools/blood.py run exe.main -- D:/game/hoi4.exe", "python tools/blood.py ticket heavy -- python tools/sites.py D:/game/hoi4.exe",
                        "$p = Start-Process python -ArgumentList 'tools/blood.py ticket game -- D:/game/hoi4.exe' -PassThru"):
            self.assertEqual(rules(command), [], command)

    def test_the_blood_compiler_runs_only_through_its_tool(self):
        for command in ("blood check", "blood.exe test pkg/game", r"& .\toolchain\blood.exe build cli.main -o cli.exe", "nice -n 10 timeout 60 blood lint pkg/sys",
                        "BLOOD_JOBS=2 blood --all-errors check", "blood --db store run k7.main", "bdev bootstrap --seed blood.exe",
                        "python tools/blood.py ticket heavy -- blood check"):
            self.assertEqual(rules(command), ["blood-entry"], command)
        for command in ("python tools/blood.py check", "python tools/blood.py build cli --dev", "python tools/blood.py ticket heavy -- python tools/sites.py check", "ls tools/blood",
                        "git add tools/blood", "grep -rn check tools/blood", "blood --version", "git add blood check", "echo blood.py test"):
            self.assertEqual(rules(command), [], command)

    def test_text_is_not_a_command(self):
        self.assertEqual(rules("$p.CommandLine.Contains('D:/game/hoi4.exe')", powershell=True), [])
        for text in ("git commit -F - <<'EOF'\nRecorder tests: blood check is gone\n\ngit stash\npkill hoi4\nEOF",
                     "cat >> notes.txt <<EOF\ncargo test; Recorder panel & git stash\nEOF",
                     "git commit -m 'Recorder panel: say more\n\nblood check no longer runs'",
                     "grep -rn 'smoke.ps1 -Action Launch\\|cargo test' docs",
                     "sed -n 5p tools/cargo.py # cargo test",
                     "which cargo rustc",
                     "command -v cargo rustc python",
                     "python x.py box 'cd /home/user && CARGO_TARGET_DIR=/t cargo test'"):
            self.assertEqual(rules(text), [], text)
        self.assertEqual(rules("cat <<'EOF' > a.txt\nblood check\nEOF\ngit stash"), ["git-stash"], "what follows a heredoc is read again")
        self.assertEqual(rules("$body = @'\nblood check\n'@\ngit stash", powershell=True), ["git-stash"])

    def test_what_runs_inside_another_command_is_found(self):
        for text in ("bash -c 'blood check'", "bash <<'EOF'\nblood check\nEOF", "x=$(blood check 2>&1)", 'echo "$(blood check)"', "if blood check; then ls; fi",
                     "(cd a && blood check)", "nice -n 15 timeout 600 blood check", "RUST_LOG=info blood check", 'powershell -Command "blood check"',
                     "python tools/dev.py run --label x -- blood check", "for c in a b; do blood check -p $c; done"):
            self.assertEqual(rules(text), ["blood-entry"], text)
        self.assertEqual(rules("$o = blood check 2>&1 | Out-String", powershell=True), ["blood-entry"])
        self.assertEqual(rules("Get-Content a | ForEach-Object { blood check -p $_ }", powershell=True), ["blood-entry"])

    def test_a_redirection_is_not_an_argument(self):
        for end in (" 2>&1 | tail -5", " > t.log 2>&1", " 2>/dev/null", " &> t.log"):
            self.assertEqual(rules("python tools/blood.py test" + end), ["test-suite"], end)
            self.assertEqual(rules("python tools/blood.py test -k spool_recovers" + end), [], end)
            self.assertEqual(rules("kill 2051 2049" + end), [], end)

    def test_asking_runs_nothing(self):
        for text in ("cargo nextest --version", "python tools/boat.py test --help", "blood check --help | head -1",
                     "python tools/agent_guard.py -- cargo test -p replay", "battleplan-cli dev record -h"):
            self.assertEqual(rules(text), [], text)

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
        self.assertEqual(rules("git status && git stash; blood check"), ["git-stash", "blood-entry"])
        self.assertEqual(rules('git commit -m "no git stash here; blood check"'), [])


class RealCommands(unittest.TestCase):
    """Commands our agents ran, from evals/guard.jsonl: which ones the guard must refuse, and which it once refused wrongly."""

    def test_each_is_refused_or_allowed_as_it_should_be(self):
        lines = (Path(__file__).resolve().parent / "evals" / "guard.jsonl").read_text(encoding="utf-8").splitlines()
        for case in map(json.loads, lines):
            if "blind" not in case and case.get("rule") not in {"cargo-check", "cargo-entry", "test-suite"}:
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

        self.assertEqual(limit("python tools/blood.py test -- spool 2>&1 | tail -5"), 7_200_000)
        self.assertEqual(limit("cd a && python tools/ci.py check", timeout=600_000), 7_200_000)
        self.assertIsNone(limit("python tools/blood.py build", timeout=7_200_000))
        self.assertIsNone(limit("python tools/blood.py build", run_in_background=False))
        self.assertIsNone(limit("python serve.py"))

    def test_a_refusal_blocks_the_call_and_says_why(self):
        code, said = self.run_hook("git stash")
        self.assertEqual(code, 2)
        self.assertIn("agent-guard git-stash:", said)
        self.assertEqual(self.run_hook("git status"), (0, ""))


if __name__ == "__main__":
    unittest.main()
