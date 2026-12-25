"""Tests for tools/agent_guard.py: python tools/agent_guard_test.py"""

import io
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import agent_guard


def rules(command):
    return [rule for rule, _ in agent_guard.check(command)]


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

    def test_rust_compiles_on_boat(self):
        found = agent_guard.on_boat("cd x && python tools/cargo.py --local build --release -p replay")
        self.assertEqual([rule for rule, _ in found], ["rust-on-boat"])
        for command in ("BOAT_REFUSED=1 python tools/cargo.py --local build --release -p replay", "python tools/cargo.py config",
                        "python tools/boat.py build --release -p replay --bin replay --out out", "grep build tools/cargo.py"):
            self.assertEqual(agent_guard.on_boat(command), [], command)

    def test_blood_compiles_on_boat(self):
        for command in ("HERE=1 python tools/blood.py build cli.main -o out/cli.exe", "cd x && HERE=1 BLOOD_CPU=generic python tools/blood.py check"):
            self.assertEqual([rule for rule, _ in agent_guard.on_boat(command)], ["blood-on-boat"], command)
        for command in ("python tools/blood.py build cli.main -o out/cli.exe", "HERE=1 python tools/blood.py test pkg/sys",
                        "HERE=1 BOAT_REFUSED=1 python tools/blood.py check"):
            self.assertEqual(agent_guard.on_boat(command), [], command)

    def test_our_programs_run_on_boat(self):
        for command in ("cd work && ./ours.exe answers a.battleplan", "C:/x/battleplan-blood/r4-work/r4.exe treat a b", "time timeout 600 $W/bin/m9.exe poses 0 40 > a.out",
                        "for i in 1 2; do ./ours.exe $i & done", "A=1 nohup '/c/x/my programs/s1.exe' 3"):
            self.assertEqual([rule for rule, _ in agent_guard.on_boat(command)], ["runs-on-boat"], command)
        for command in ("HERE=card ./m5.exe pictures", "cd x && HERE=short timeout 20 ./ours.exe 1", "python scripts/boat-run.py --send a/ours.exe -- \"ours.exe 1\"",
                        "ls -la out/ours.exe", "sha256sum ours.exe", "python.exe -c 1", "nvidia-smi.exe", "cp a.exe b.exe"):
            self.assertEqual(agent_guard.on_boat(command), [], command)

    def test_our_programs_run_here_while_there_is_room(self):
        for idle, rules in ((9.0, []), (5.0, []), (4.9, ["runs-on-boat"]), (0.0, ["runs-on-boat"])):
            with mock.patch.object(agent_guard, "idle_threads", return_value=idle):
                self.assertEqual([rule for rule, _ in agent_guard.on_boat("cd x && HERE=room timeout 600 ./ours.exe 1")], rules, idle)
                self.assertEqual([rule for rule, _ in agent_guard.on_boat("./ours.exe 1")], ["runs-on-boat"], idle)

    def test_waiting_is_one_program(self):
        for command in ("for i in $(seq 57); do grep -q '^exit' a.txt && break; sleep 10; done; tail a.txt", "until grep -q done a.log; do sleep 3; done",
                        "while ! grep -q x a; do sleep 0.5; done", "cd a; for i in 1 2; do sleep 5; if grep -q x a; then break; fi; done"):
            self.assertEqual([rule for rule, _ in agent_guard.on_boat(command)], ["wait-loop"], command)
        for command in ("python scripts/until.py a.txt '^exit'", "for f in *.txt; do grep x $f; done", "sleep 30; grep x a", "for i in 1 2 3; do ./on.sh vm 'grep x log'; sleep 5; done",
                        "while ! grep -q x a; do sleep 60; done"):
            self.assertEqual(agent_guard.on_boat(command), [], command)

    def test_the_leads_message_reaches_those_it_names_once(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            self.assertEqual(agent_guard.news("a1", folder), [])
            letter = folder / "news.md"
            letter.write_text("@ .*\nL is on C now\n\n@ write:K.*\nThe gate opens early\n", encoding="utf-8")
            self.assertEqual(agent_guard.news("a1", folder), [])
            (folder / "labels.json").write_text('{"a1": "write:K9", "a2": "fix:M1"}', encoding="utf-8")
            self.assertIn("The gate opens early", agent_guard.news("a1", folder)[0][1])
            self.assertEqual(agent_guard.news("a1", folder), [])
            others = agent_guard.news("a2", folder)[0][1]
            self.assertIn("L is on C now", others)
            self.assertNotIn("The gate opens early", others)
            letter.write_text(letter.read_text(encoding="utf-8") + "\n@ fix:.*\nReport now\n", encoding="utf-8")
            self.assertEqual(agent_guard.news("a1", folder), [])
            self.assertNotIn("L is on C now", agent_guard.news("a2", folder)[0][1])
            for stranger in (None, "../a1", "a3"):
                self.assertEqual(agent_guard.news(stranger, folder), [])

    def test_a_wait_leaves_no_tail_behind(self):
        self.assertEqual(rules("until x; do read -t 10 < <(tail -f /dev/null); done"), ["endless-tail"])
        self.assertEqual(rules("tail -5 log 2>/dev/null"), [])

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
        self.assertEqual(rules("battleplan-recorder-cli inspect a.battleplan"), ["recorder-cli-gone"])
        self.assertEqual(rules("recorder.exe record --out D:/scratch/cap"), ["recorder-cli-gone"])
        self.assertEqual(rules("target/release/recorder.exe record --once"), ["recorder-cli-gone"])
        self.assertEqual(rules("recorder --once"), ["recorder-cli-gone"])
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

    def test_the_game_launches_only_under_the_lock(self):
        self.assertEqual(rules(r"powershell -File tools\smoke.ps1 -Action Launch -ContinueLastSave"), ["game-lock"])
        self.assertEqual(rules(r"python tools/dev.py run --game --label l -- powershell -File tools/smoke.ps1 -Action Launch -ContinueLastSave"), [])
        self.assertEqual(rules(r"powershell -File tools\smoke.ps1 -Action Smoke"), [])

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

    @unittest.skip("the rule comes back once every unit has tools/blood.py")
    def test_the_blood_compiler_runs_only_through_its_tool(self):
        for command in ("blood check", "blood.exe test pkg/game", r"& .\toolchain\blood.exe build cli.main -o cli.exe", "nice -n 10 timeout 60 blood lint pkg/sys",
                        "BLOOD_JOBS=2 blood --all-errors check", "blood --db store run k7.main", "bdev bootstrap --seed blood.exe",
                        "python tools/blood.py ticket heavy -- blood check"):
            self.assertEqual(rules(command), ["blood-entry"], command)
        for command in ("python tools/blood.py check", "python tools/blood.py build cli --dev", "python tools/blood.py ticket heavy -- python tools/cargo.py build --release -p app-shell",
                        "cd blood && ls pkg", "git add blood", "git diff --stat main -- blood", "grep -rn check blood", "blood --version"):
            self.assertEqual(rules(command), [], command)

    def test_a_search_names_its_folder(self):
        for command in ("find / -name uint*", 'grep x $(find / -type d -name "uint*" | head -1)', "find /c -name x", "find C:/ -name x", "ls; find -L / -name x"):
            self.assertEqual(rules(command), ["whole-drive"], command)
        for command in ("find . -name x", "find /c/Users/Player/work -name x", "find blood -name x", "ls /", "git grep find"):
            self.assertEqual(rules(command), [], command)

    def test_each_segment_of_a_chain_is_checked(self):
        self.assertEqual(rules("git status && git stash; cargo check"), ["git-stash", "cargo-check"])
        self.assertEqual(rules('git commit -m "no git stash here; cargo check"'), [])


class Hook(unittest.TestCase):
    def run_hook(self, command):
        stdin, stderr = sys.stdin, sys.stderr
        sys.stdin, sys.stderr = io.StringIO(json.dumps({"tool_name": "Bash", "tool_input": {"command": command}})), io.StringIO()
        try:
            return agent_guard.main(["--hook"]), sys.stderr.getvalue()
        finally:
            sys.stdin, sys.stderr = stdin, stderr

    def test_a_refusal_blocks_the_call_and_says_why(self):
        code, said = self.run_hook("git stash")
        self.assertEqual(code, 2)
        self.assertIn("agent-guard git-stash:", said)
        self.assertEqual(self.run_hook("git status"), (0, ""))


if __name__ == "__main__":
    unittest.main()
