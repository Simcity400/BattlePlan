"""Tests for tools/ci.py and the workflow it plans: python tools/ci_test.py"""

import argparse
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import yaml

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("ci", ROOT / "tools" / "ci.py")
ci = importlib.util.module_from_spec(SPEC)
sys.modules["ci"] = ci
SPEC.loader.exec_module(ci)

PIPELINE = """
tiers = ["check", "main"]
[pipeline]
implementation = ["tools/ci.py", "tools/ci.toml"]
[group.all]
runs-on = "ubuntu-24.04"
[group.blood]
runs-on = "ubuntu-24.04"
target = "linux"
[toolchain.python]
files = []
[toolchain.blood]
files = ["package.lock"]
[[job]]
name = "scan"
group = "all"
tier = "check"
toolchain = "python"
inputs = ["src/**"]
command = ["scan"]
[[job]]
name = "ratchet"
group = "all"
tier = "check"
toolchain = "python"
base = true
inputs = ["src/**"]
command = ["ratchet", "{base}"]
[[job]]
name = "per-file"
group = "all"
tier = "check"
kind = "files"
toolchain = "python"
inputs = ["src/**", "*.md"]
shared = ["tools/scan.py"]
command = ["scan", "{files}"]
[[job]]
name = "slow"
group = "all"
tier = "main"
toolchain = "python"
package = "app"
command = ["slow"]
[[job]]
name = "lint"
group = "blood"
tier = "check"
toolchain = "blood"
inputs = ["pkg/**"]
command = ["{python}", "tools/blood.py", "lint"]
[[job]]
name = "test"
group = "blood"
tier = "check"
kind = "packages"
reach = "above"
toolchain = "blood"
command = ["{python}", "tools/blood.py", "test", "{packages}", "--share", "{shard}"]
shards = 2
after-draft = true
"""


def package(name, *deps, tests=True):
    return ci.graph.Package(name, f"pkg/{name}", frozenset(deps), tests)


PACKAGES = {each.name: each for each in (package("core"), package("map", "core"), package("app", "map"), package("tool", "core", tests=False), package("other"))}


def context(changed, text=PIPELINE):
    pipeline = ci.load_pipeline(text)
    return ci.Context({"src/a", "src/b", "README.md", "tools/scan.py", *(f"pkg/core/{at}_tests.blood" for at in range(9000))}, set(changed), PACKAGES, pipeline, {job.name: job.definition for job in pipeline.jobs}, pipeline.frame)


def decide(name, ctx, tier="check"):
    return ci.decide(next(job for job in ctx.pipeline.jobs if job.name == name), ctx, tier)


def bash():
    if os.name == "nt" and (git := shutil.which("git")):
        shell = Path(git).parent.parent / "bin" / "bash.exe"
        if shell.is_file():
            return str(shell)
    return shutil.which("bash")


def workflow(name="ci"):
    return yaml.safe_load((ROOT / ".github" / "workflows" / f"{name}.yml").read_text(encoding="utf-8"))


class Plan(unittest.TestCase):
    def test_globs(self):
        match = ci.matcher(["src/**", "*.md", "tools/**/*.py"])
        self.assertEqual([match(path) for path in ("src/deep/x", "README.md", "docs/README.md", "tools/x.py", "tools/a/x.py", "tools/x.py.bak")], [True, True, False, True, True, False])
        self.assertFalse(ci.matcher([])("anything"))

    def test_a_job_runs_when_something_of_it_changed_and_a_later_tier_is_left_to_it(self):
        for changed, tier, expected in ((["docs/x.md"], "check", {}), (["src/a"], "check", {"scan": "", "ratchet": "", "per-file": "1 files"}), (["pkg/core/a.blood"], "main", {"slow": "", "lint": "", "test": "3 packages"}),
                                        (["pkg/tool/a.blood"], "main", {"lint": ""}), (["package.lock"], "check", {"lint": "", "test": "4 packages (all)"}), (["tools/scan.py"], "check", {"per-file": "3 files"})):
            with self.subTest(changed=changed):
                ctx = context(changed)
                self.assertEqual({job.name: decided.detail for job in ctx.pipeline.jobs if (decided := ci.decide(job, ctx, tier)).state == "run"}, expected)
        self.assertEqual(decide("slow", context(["pkg/core/a.blood"])).state, "later")
        self.assertEqual(decide("slow", context(["pkg/other/a.blood"])).state, "skipped")
        self.assertEqual(decide("test", context(["pkg/core/a.blood"])).arguments, ["pkg/app", "pkg/core", "pkg/map"])
        self.assertEqual(decide("per-file", context(["src/gone"])).state, "skipped", "a file that is gone is not scanned")

    def test_everything_runs_on_a_change_of_what_plans_and_when_asked(self):
        for changed, alter in ((["tools/ci.py"], {}), (["docs/x.md"], {"everything": True}), (["docs/x.md"], {"definitions": None}), (["tools/ci.toml"], {"frame": "before"})):
            with self.subTest(changed=changed, alter=alter):
                ctx = ci.replace(context(changed), **alter)
                self.assertEqual({ci.decide(job, ctx, "main").state for job in ctx.pipeline.jobs}, {"run"})
        ctx = context(["tools/ci.toml"])
        ctx.definitions = {**ctx.definitions, "scan": "before"}
        self.assertEqual({job.name for job in ctx.pipeline.jobs if ci.decide(job, ctx, "main").state == "run"}, {"scan"}, "an edit of one job reaches that job")

    def test_packages_that_cannot_be_read_never_pass_as_unchanged(self):
        ctx = ci.replace(context(["pkg/core/a.blood"]), packages=None)
        self.assertEqual([decide(name, ctx).state for name in ("test", "scan")], ["not run", "skipped"])
        self.assertEqual(ci.verdict([ci.Outcome("a", "pass"), ci.Outcome("b", "not run")]), "error")
        self.assertEqual(ci.verdict([ci.Outcome("a", "fail"), ci.Outcome("b", "not run")]), "failure")
        self.assertEqual(ci.verdict([ci.Outcome("a", state) for state in ("pass", "skipped", "later", "ci only")]), "success")

    def test_a_job_that_is_written_wrongly_is_refused_by_its_name(self):
        scan = 'inputs = ["src/**"]\ncommand = ["scan"]\n'
        for old, new, why in ((scan, scan + 'warm = ["x"]\n', "the word 'warm'"), (scan, scan + "shards = 2\n", "names {shard}"), (scan, 'command = ["scan"]\n', "never runs"), (scan, scan + 'reach = "above"\n', "for kind packages alone"),
                              (scan, 'inputs = ["src/**"]\n', "command"), (scan, 'inputs = ["src/**"]\ncommand = ["{programs}/x"]\n', "programs"), (scan, 'inputs = ["src/**"]\ncommand = ["x", "{base}"]\n', "base"),
                              ('name = "scan"\ngroup = "all"\ntier = "check"', 'name = "scan"\ngroup = "all"\ntier = "weekly"', "tier 'weekly'"), ('name = "ratchet"', 'name = "scan"', "used twice"),
                              ('command = ["scan", "{files}"]', 'command = ["scan"]', "by its kind")):
            with self.subTest(why=why), self.assertRaisesRegex(SystemExit, f"job (?:scan|ratchet|per-file).*{re.escape(why)}"):
                ci.load_pipeline(PIPELINE.replace(old, new, 1))
        self.assertIsNone(ci.base_pipeline("tiers = []\n"))
        self.assertIsNone(ci.base_pipeline("not toml"))

    def test_long_lists_of_files_become_command_lines_that_fit(self):
        files = [f"src/{index:05}/{'x' * 90}" for index in range(600)]
        commands = list(ci.batches(["scan", "{files}"], {}, files))
        self.assertGreater(len(commands), 1)
        self.assertTrue(all(sum(len(part) + 1 for part in command) <= ci.COMMAND_LIMIT for command in commands))
        self.assertEqual([file for command in commands for file in command[1:]], files)


class Runners(unittest.TestCase):
    def planned(self, changed):
        ctx = context(changed)
        decisions = [ci.decide(job, ctx, "check") for job in ctx.pipeline.jobs]
        return ctx, decisions, ci.matrix_legs(ctx.pipeline, decisions)

    def test_every_machine_takes_its_share_of_the_same_packages(self):
        _, decisions, legs = self.planned(["pkg/core/a.blood"])
        self.assertEqual([(leg["name"], leg["jobs"], leg["group"], leg["target"], leg["after_draft"]) for leg in legs],
                         [("test 1/2", "test", "blood", "linux", True), ("test 2/2", "test", "blood", "linux", True), ("blood", "lint", "blood", "linux", False)])
        for at, leg in enumerate(legs[:2], 1):
            (decision,), refused = ci.share_of(decisions, ["test"], "blood", leg["shard"])
            self.assertEqual((decision.arguments, refused), (["pkg/app", "pkg/core", "pkg/map"], []))
            self.assertRegex(ci.expand(decision.job.command, {"python": "p", "packages": decision.arguments, "shard": decision.shard})[-1], rf"^{at}/2/\w+$")

    def test_a_runner_without_the_commit_to_compare_with_refuses(self):
        with self.assertRaisesRegex(SystemExit, "fetch it"):
            ci.plan("check", "HEAD", exact=True, ratchet="1" * 40)

    def test_checks_compare_with_the_commit_that_the_plan_found(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder, "snapshot.json")
            path.write_text(json.dumps({"root": str(ROOT), "ratchet_base": "2" * 40}), encoding="utf-8")
            with patch.dict(os.environ, {ci.check_support.SNAPSHOT_ENV: str(path)}):
                self.assertEqual(ci.check_support.compared_with(ROOT, "2" * 40), "2" * 40)
                self.assertEqual(ci.check_support.compared_with(ROOT, "3" * 40), "")

    def test_a_change_that_reaches_few_tests_takes_few_machines(self):
        ctx = context(["pkg/app/a.blood"])
        ctx.pipeline.jobs = [ci.replace(job, shards=8) for job in ctx.pipeline.jobs]
        ctx.tree = {f"pkg/{name}/{at}_tests.blood" for name in ("core", "map", "app", "other") for at in range(10)}
        with patch.object(ci.shares, "weights", side_effect=lambda files, target: [ci.shares.MACHINE / 5] * len(files)):
            for changed, machines in (("pkg/app/a.blood", 2), ("pkg/core/a.blood", 6), ("package.lock", 8)):
                ctx.changed = {changed}
                self.assertEqual(decide("test", ctx).machines, machines, changed)

    def test_a_runner_that_plans_otherwise_fails(self):
        _, decisions, legs = self.planned(["pkg/core/a.blood"])
        _, elsewhere, _ = self.planned(["pkg/other/a.blood"])
        for own, names, group, shard in ((elsewhere, ["test"], "blood", legs[0]["shard"]), (decisions, ["test"], "blood", ""), (decisions, ["test"], "blood", "1/2"), (decisions, ["test"], "all", legs[0]["shard"]),
                                         (decisions, ["scan"], "all", ""), (decisions, ["gone"], "all", "")):
            with self.subTest(names=names, group=group, shard=shard):
                taken, refused = ci.share_of(own, names, group, shard)
                self.assertEqual((taken, [outcome.state for outcome in refused]), ([], ["fail"]))

    def test_the_plan_is_written_for_the_workflow_and_a_draft_holds_the_tests_back(self):
        ctx, decisions, _ = self.planned(["pkg/core/a.blood", "src/a"])
        for draft, tested, names, held in ((False, False, ["all", "blood", "test 1/2", "test 2/2"], "false"), (True, False, ["all", "blood"], "true"), (False, True, [], "false")):
            with tempfile.TemporaryDirectory() as folder:
                args = argparse.Namespace(tier="check", base="base", exact_base=False, everything=False, draft=draft, tested=tested, github_output=Path(folder, "output"))
                with patch.object(ci, "plan", return_value=(ctx, {"base": "ratchet"}, decisions, "base")), contextlib.redirect_stdout(io.StringIO()):
                    self.assertEqual(ci.changes(args), 0)
                said = dict(line.split("=", 1) for line in Path(folder, "output").read_text(encoding="utf-8").splitlines())
            self.assertEqual((sorted(leg["name"] for leg in json.loads(said["run"])), said["held"], said["base"]), (names, held, "base"))

    def test_what_is_built_for_windows_goes_on_there(self):
        ctx, decisions, _ = self.planned(["pkg/core/a.blood"])
        ctx.pipeline.groups["blood"]["target"] = "windows"
        ship = ci.replace(next(job for job in ctx.pipeline.jobs if job.name == "slow"), name="ship", group="blood", programs=("cli",))
        legs = ci.matrix_legs(ctx.pipeline, [*decisions, ci.Decision(ship, "run")])
        self.assertEqual([(leg["name"], leg["stage"], leg["tests"]) for leg in legs],
                         [("test 1/2", True, True), ("test 2/2", True, True), ("blood", False, False), ("ship", True, False)])

    def test_main_builds_the_same_programs_for_the_same_question_once(self):
        pipeline = ci.load_pipeline(ci.PIPELINE.read_text(encoding="utf-8"))
        jobs = {job.name: job for job in pipeline.jobs}
        built = [jobs[name] for name in ("ship-windows", "ship-windows-collector", "ship-windows-recorder")]

        def names(*states):
            with contextlib.redirect_stdout(io.StringIO()):
                return [decision.job.name for decision in ci.asked_once([ci.Decision(job, state) for job, state in zip(built, states)]) if decision.state == "run"]

        self.assertEqual(names("run", "run", "run"), ["ship-windows", "ship-windows-collector"])
        self.assertEqual(names("run", "skipped", "run"), ["ship-windows", "ship-windows-recorder"])
        self.assertEqual(names("skipped", "run", "later"), ["ship-windows-collector"])

    def test_windows_machines_start_early_while_all_of_them_fit(self):
        leg = {"stage": False, "target": "linux"}, {"stage": True, "target": "windows"}
        for local, staged, early in ((13, 3, True), (14, 3, False), (6, 7, False), (4, 3, True)):
            legs = ci.with_the_rest([leg[0]] * (local - 1) + [{**leg[0], "target": ""}] + [leg[1]] * staged)
            self.assertEqual([each["early"] for each in legs], [False] * local + [early] * staged, (local, staged))
            self.assertEqual([each["marks"] for each in legs], [False] * (local - 1) + [True] + [False] * staged, "one machine that compiles nothing leaves the mark for main")

    def test_an_early_machine_ends_when_the_build_does_and_hands_nothing_over(self):
        steps = workflow("ci-machine")["jobs"]["early"]["steps"]
        script, unpack = (next(step["run"] for step in steps if step.get("name", "").startswith(name)) for name in ("Take what", "Unpack it"))
        for states, there, code in ((["going", "going", "success"], 4, 0), (["going", "failure"], 99, 1), (["going", "success", "success"], 99, 1), ([], 1, 0)):
            with self.subTest(states=states, there=there), tempfile.TemporaryDirectory() as folder:
                Path(folder, "states").write_text("\n".join(states + states[-1:] * 5) + "\n", encoding="utf-8")
                Path(folder, "temp").mkdir()
                Path(folder, "run_tests.py").write_text("the checkout's\n", encoding="utf-8")
                tools = """sleep() { :; }
                gh() {
                  if [ "$1" = run ]; then
                    echo x >> asked; [ "$(wc -l < asked)" -ge "$THERE" ] || return 1
                    to=.; while [ $# -gt 0 ]; do if [ "$1" = --dir ]; then to=$2; fi; shift; done
                    if [ -e "$to/programs.tar.zst" ]; then echo "programs.tar.zst: file exists" >&2; return 1; fi
                    mkdir -p "$to" made/build; echo "the build's" > made/run_tests.py; echo x > made/build/app.exe
                    tar -C made -c run_tests.py build > "$to/programs.tar.zst"; return
                  fi
                  head -n 1 states; sed -i 1d states
                }
                """
                env = dict(os.environ, THERE=str(there), GITHUB_RUN_ID="1", GITHUB_REPOSITORY="o/r", NAME="n", BUILD="b", RUNNER_TEMP=str(Path(folder, "temp")))
                self.assertEqual(subprocess.run([bash(), "-e", "-o", "pipefail", "-c", tools + script], cwd=folder, env=env, capture_output=True, timeout=30).returncode, code)
                unpacked = subprocess.run([bash(), "-e", "-o", "pipefail", "-c", 'zstd() { cat "$2"; }\n' + unpack], cwd=folder, env=env, capture_output=True, timeout=30)
                self.assertEqual(unpacked.returncode == 0, code == 0, "nothing goes on with a program that was not handed over")
                self.assertEqual((Path(folder, "run_tests.py").read_text(encoding="utf-8"), Path(folder, "build/app.exe").exists()),
                                 ("the build's\n", True) if code == 0 else ("the checkout's\n", False))

    def test_a_build_for_windows_only_compiles(self):
        job = next(job for job in ci.load_pipeline(PIPELINE).jobs if job.name == "test")
        programs = str(ci.check_support.workspace(ROOT) / "build" / "release")
        with tempfile.TemporaryDirectory() as folder:
            runner = ci.Runner(Path(folder), {"python": "python"}, phase="stage")
            with patch.object(runner, "execute", side_effect=lambda command, log: log.touch() or 1) as called:
                outcome = runner.run(ci.Decision(job, "run", arguments=["pkg/core"], shard="1/1/x"))
            called.assert_called_once_with(["python", "tools/blood.py", "test", "pkg/core", "--share", "1/1/x", "--stage", programs], Path(folder) / "test.log")
            self.assertEqual(outcome.state, "fail")

    def test_programs_are_built_first_and_a_job_whose_build_fails_does_not_run(self):
        text = PIPELINE + '[[job]]\nname = "ship"\ngroup = "blood"\ntier = "check"\ntoolchain = "blood"\npackage = "app"\nprograms = ["cli", "battleplan"]\ncommand = ["{programs}/battleplan-cli", "schema"]\n'
        job = next(job for job in ci.load_pipeline(text).jobs if job.name == "ship")
        with tempfile.TemporaryDirectory() as folder:
            runner, seen = ci.Runner(Path(folder), {}), []
            for failing, expected in ((None, ["schema"]), ("cli", []), ("battleplan", [])):
                seen.clear()
                with patch.object(runner, "execute", side_effect=lambda command, log: seen.append(command) or log.touch() or (3 if command[-1] == failing else 0)):
                    outcome = runner.run(ci.Decision(job, "run"))
                names = [command[-1] for command in seen]
                self.assertEqual((sorted(names[:2]), names[2:], outcome.state), (["battleplan", "cli"], expected, "fail" if failing else "pass"))
        self.assertTrue(ci.compiles(job))

    def test_a_part_that_a_job_could_not_run_here_is_named(self):
        job = ci.load_pipeline(PIPELINE).jobs[0]
        with tempfile.TemporaryDirectory() as folder:
            for at, (command, expected) in enumerate((([sys.executable, "-c", "print('not run here: the installation (none)')"], ("pass", "not run here: the installation (none)")), ([sys.executable, "-c", "raise SystemExit(4)"], ("fail", "exit 4")),
                                      (["no-such-program-of-ours"], ("not run", "the command could not start")))):
                outcome = ci.Runner(Path(folder), {}).run(ci.Decision(ci.replace(job, name=f"job-{at}", command=tuple(command)), "run"))
                self.assertEqual((outcome.state, outcome.detail), expected)


class Repository(unittest.TestCase):
    def test_the_compiler_runs_on_ubuntu_and_windows_executes_its_own_binaries(self):
        pipeline = ci.load_pipeline(ci.PIPELINE.read_text(encoding="utf-8"))
        jobs = {job.name: job for job in pipeline.jobs}
        workflow_leg = ci.leg(pipeline, "linux", "workflow", [jobs["workflows"]])
        self.assertIn("tools/python-requirements.txt", workflow_leg["requirements"].split())
        for platform in ("linux", "windows"):
            for kind in ("check", "ship", "test"):
                job = jobs[f"{kind}-{platform}"]
                leg, = ci.matrix_legs(pipeline, [ci.Decision(job, "run", arguments=["pkg/app", "pkg/game"])])
                self.assertEqual((leg["runs_on"], leg["target"]), ("ubuntu-24.04", platform))
                self.assertEqual(leg["stage"], platform == "windows" and kind != "check")
                self.assertEqual(bool(leg["artifact"]), leg["stage"])
        self.assertEqual(jobs["ship-linux"].programs, ("linux-app", "linux-cli"))

    def test_every_package_of_a_candidate_uses_the_same_release_profile(self):
        candidate = workflow("release-candidate")
        for system in ("windows", "linux"):
            env = {**candidate["env"], **candidate["jobs"][system]["env"]}
            self.assertEqual(env["PROFILE"], "release", system)

    def test_lint_compares_each_complete_target_and_prints_warnings_even_on_success(self):
        pipeline = ci.load_pipeline(ci.PIPELINE.read_text(encoding="utf-8"))
        jobs = {job.name: job for job in pipeline.jobs}
        with tempfile.TemporaryDirectory() as place:
            log = Path(place) / "lint.log"
            log.write_text("remaining warning", encoding="utf-8")
            for name in ("lint", "lint-windows"):
                job = jobs[name]
                self.assertTrue(job.base)
                self.assertEqual(job.command[-3:], ("lint", "--against", "{base}"))
                with contextlib.redirect_stdout(io.StringIO()) as output:
                    self.assertEqual(ci.report([ci.Outcome(name, "pass", log=str(log))], name), 0)
                self.assertIn("remaining warning", output.getvalue())

    def test_lint_output_precedes_a_failed_check_so_the_verdict_stays_visible(self):
        with tempfile.TemporaryDirectory() as place:
            warnings = Path(place) / "lint.log"
            errors = Path(place) / "check.log"
            warnings.write_text("remaining warning", encoding="utf-8")
            errors.write_text("incomplete compiler result", encoding="utf-8")
            results = [ci.Outcome("check-linux", "fail", log=str(errors)), ci.Outcome("lint", "pass", log=str(warnings))]
            with contextlib.redirect_stdout(io.StringIO()) as output:
                self.assertNotEqual(ci.report(results, "linux"), 0)
            text = output.getvalue()
            self.assertLess(text.index("remaining warning"), text.index("incomplete compiler result"))

    def test_a_passed_share_says_which_of_its_tests_were_slow_and_no_more(self):
        with tempfile.TemporaryDirectory() as place:
            log = Path(place) / "test-linux.log"
            log.write_text("what a passing test said\n90 s of tests in 25 s; 1 took 1 s or more:\n    8.0 s  blood/pkg/a_tests.blood:1:1 slow\n", encoding="utf-8")
            with contextlib.redirect_stdout(io.StringIO()) as output:
                self.assertEqual(ci.report([ci.Outcome("test-linux", "pass", log=str(log))], "linux"), 0)
        self.assertIn("8.0 s  blood/pkg/a_tests.blood:1:1 slow", output.getvalue())
        self.assertNotIn("what a passing test said", output.getvalue())

    def test_windows_checks_lint_and_exercises_the_built_program_with_both_tables(self):
        pipeline = ci.load_pipeline(ci.PIPELINE.read_text(encoding="utf-8"))
        jobs = {job.name: job for job in pipeline.jobs if job.group == "blood-windows"}
        self.assertIn("lint-windows", jobs)
        self.assertIn("lint", jobs["lint-windows"].command)
        job = jobs["ship-windows"]
        self.assertIn("tools/blood/asks.py", job.command)
        self.assertIn("--program", job.command)
        for name in ("commands/help", "shell/undrawn-end"):
            self.assertIn(name, job.command)
            area, case = name.split("/")
            path = ROOT / "e2e" / area / "asks" / f"{case}.json"
            self.assertTrue(path.is_file(), path)
        steps = workflow("release-candidate")["jobs"]["windows"]["steps"]
        smoke = next(step["run"] for step in steps if "tools/release_smoke_windows.py" in step.get("run", ""))
        self.assertIn('--release "$VERSION"', smoke)
        self.assertIn("commands/help shell/undrawn-end", smoke)

    def test_the_pipeline_loads_in_its_order_and_runs_every_check(self):
        pipeline = ci.load_pipeline(ci.PIPELINE.read_text(encoding="utf-8"))
        self.assertEqual([job.name for job in pipeline.jobs], sorted(job.name for job in pipeline.jobs), "each job stands in its sorted place")
        commands = " ".join(part for job in pipeline.jobs for part in job.command)
        self.assertEqual([path.name for path in (ROOT / "tools").glob("check-*.py") if f"tools/{path.name}" not in commands], [])
        for group in pipeline.groups.values():
            self.assertRegex(group["runs-on"], r"^(ubuntu|windows)-(latest|\d{2,4}(\.\d+)?)$")
        found = ci.packages_here(ci.z(ci.git("ls-files", "-co", "--exclude-standard", "-z")))
        self.assertEqual(found, ci.graph.packages(ROOT), "a package keeps its tests in a file that ends in _tests.blood")
        for job in pipeline.jobs:
            for path in (*job.inputs, *job.shared):
                if "*" not in path and not path.endswith("schema-v1.json") and not path.endswith("schema-v4.json"):
                    self.assertTrue((ROOT / path).exists(), f"{job.name}: {path}")

    def test_what_compiles_or_tests_is_left_to_ci(self):
        pipeline = ci.load_pipeline(ci.PIPELINE.read_text(encoding="utf-8"))
        here = [job for job in pipeline.jobs if not job.ci_only]
        self.assertTrue(here)
        self.assertEqual([job.name for job in here if ci.compiles(job) or re.search(r"(^|-)tests?($|-)", job.name)], [])

    def test_what_only_tells_before_a_push_takes_no_machine(self):
        ctx, values, _, base = ci.plan("check", "HEAD", everything=True)
        ctx.changed = {"pkg/map/a.blood"}
        decisions = [ci.decide(job, ctx, "check") for job in ctx.pipeline.jobs]
        self.assertEqual([(decision.job.name, decision.arguments) for decision in decisions if decision.job.here_only and decision.state == "run"], [("lint-touched", ["pkg/map"])])
        args = argparse.Namespace(tier="check", base="HEAD", exact_base=False, everything=True, draft=False, tested=False, github_output=None)
        with patch.object(ci, "plan", return_value=(ctx, values, decisions, base)), contextlib.redirect_stdout(io.StringIO()) as said:
            self.assertEqual(ci.changes(args), 0)
        self.assertNotIn("lint-touched", said.getvalue())

    def test_what_is_built_goes_to_the_windows_machine_with_all_that_it_needs(self):
        jobs = workflow("ci-machine")["jobs"]
        self.assertEqual([(jobs[name]["runs-on"], jobs[name].get("needs"), jobs[name]["if"]) for name in ("windows", "early")],
                         [("windows-latest", "here", "fromJSON(inputs.leg).stage && !fromJSON(inputs.leg).early"), ("windows-latest", None, "fromJSON(inputs.leg).early")])
        self.assertEqual(jobs["early"]["steps"], jobs["windows"]["steps"])
        saved = next(step["with"] for step in jobs["here"]["steps"] if "upload-artifact" in step.get("uses", ""))
        steps = jobs["windows"]["steps"]
        taken = next(at for at, step in enumerate(steps) if "download-artifact" in step.get("uses", ""))
        self.assertEqual(steps[taken]["with"], {"name": saved["name"], "path": "${{ runner.temp }}/handed"})
        self.assertEqual(saved["path"], "${{ runner.temp }}/programs.tar.zst")
        self.assertTrue(all("!fromJSON(inputs.leg).tests" in step["if"] for step in steps[:taken]), "a machine for tests checks nothing out")
        self.assertEqual((steps[taken]["if"], steps[taken + 1]["if"]), ("${{ !fromJSON(inputs.leg).early }}", "fromJSON(inputs.leg).early"))
        self.assertEqual(steps[taken + 1]["env"]["NAME"], saved["name"])
        self.assertEqual((steps[taken + 2].get("if"), steps[taken + 2]["run"].split()[2]), (None, '"$RUNNER_TEMP/handed/programs.tar.zst"'), "it lies where it lay in the checkout that built it")
        self.assertEqual(steps[taken + 3], {"uses": "./.github/actions/windows-vulkan", "with": {"program-folder": "build/release"}})
        self.assertEqual((steps[taken + 4]["if"], steps[taken + 4]["run"]), ("fromJSON(inputs.leg).tests", "python tools/blood/run_tests.py build/release"))
        packed = next(step["run"] for step in jobs["here"]["steps"] if step.get("name", "").startswith("Pack what"))
        for needed in ("build/release", "tools/blood/run_tests.py", ".github/actions/windows-vulkan"):
            self.assertIn(needed, packed.split())

    def test_the_workflow_makes_each_runner_ready_with_what_the_plan_says(self):
        jobs, machine = workflow()["jobs"], workflow("ci-machine")
        self.assertEqual(set(jobs), {"changes", "run", "check", "nightly"})
        self.assertEqual((jobs["run"]["uses"], jobs["run"]["strategy"]["matrix"]["include"]), ("./.github/workflows/ci-machine.yml", "${{ fromJSON(needs.changes.outputs.run) }}"))
        self.assertEqual(set(jobs["run"]["with"]), set(machine[True]["workflow_call"]["inputs"]))
        self.assertEqual(sorted(jobs["check"]["needs"]), ["changes", "run"])
        named = set(re.findall(r"fromJSON\(inputs\.leg\)\.(\w+)", json.dumps(machine["jobs"])))
        pipeline = ci.load_pipeline(ci.PIPELINE.read_text(encoding="utf-8"))
        self.assertEqual(named - set(ci.leg(pipeline, "linux", "x", pipeline.jobs[:1])), set())
        action = yaml.safe_load((ROOT / ".github" / "actions" / "blood" / "action.yml").read_text(encoding="utf-8"))
        ready = next(step for step in machine["jobs"]["here"]["steps"] if step.get("uses") == "./.github/actions/blood")
        self.assertEqual(set(ready["with"]), set(action["inputs"]))
        usage = (ROOT / "tools" / "linux-setup.sh").read_text(encoding="utf-8")
        for group in pipeline.groups.values():
            self.assertIn(f"--{group.get('packages', 'build')})", usage)

    def test_the_check_passes_only_when_every_planned_runner_did(self):
        script = workflow()["jobs"]["check"]["steps"][0]["run"]

        def check(changes="success", held="false", run="skipped", runners="[]"):
            return subprocess.run([bash(), "-e", "-c", script], env=dict(os.environ, CHANGES=changes, HELD=held, RUN=run, RUNNERS=runners), capture_output=True).returncode

        planned = '[{"name":"x"}]'
        self.assertEqual([check(), check(run="success", runners=planned)], [0, 0])
        for state in ("failure", "skipped", "cancelled"):
            self.assertNotEqual(check(run=state, runners=planned), 0)
        for wrong in ({"run": "failure", "runners": planned}, {"run": "skipped", "runners": planned}, {"run": "success"}, {"runners": ""}, {"held": "true"}, {"changes": "failure"}):
            with self.subTest(wrong=wrong):
                self.assertEqual(check(**wrong), 1)

    def test_main_and_a_pull_request_compare_with_the_right_commit(self):
        steps = workflow()["jobs"]["changes"]["steps"]
        tier = next(step["run"] for step in steps if step.get("id") == "tier")
        with tempfile.TemporaryDirectory() as folder:
            def git(*args):
                identity = ["-c", "user.name=ci", "-c", "user.email=ci@example.invalid", "-c", "commit.gpgsign=false"]
                return subprocess.run(["git", *identity, *args], cwd=folder, capture_output=True, text=True, check=True).stdout.strip()

            def commit(name):
                Path(folder, name).write_text(name, encoding="utf-8")
                git("add", name)
                git("commit", "--quiet", "--message", name)
                return git("rev-parse", "HEAD")

            def outputs(event, green="", passed="", pr_base="", ref="refs/heads/main"):
                output = Path(folder, "output")
                output.write_text("", encoding="utf-8")
                gh = """gh() {
                  case "$2" in
                    *artifacts*) echo "$2" >> asked; echo 7 ;;
                    *actions/runs/7) echo $PASSED ;;
                    --paginate) echo "$3" >> asked; echo 0000000000000000000000000000000000000000; [ -z "$GREEN" ] || echo "$GREEN" ;;
                    *workflows/ci.yml/runs*) echo "$2" >> asked; echo 0000000000000000000000000000000000000000; [ -z "$GREEN" ] || [ -n "$LATER" ] || echo "$GREEN" ;;
                  esac
                }
                """
                env = dict(os.environ, EVENT=event, PR_BASE=pr_base, REPO="o/r", GREEN=green, PASSED=passed, GITHUB_OUTPUT=output.as_posix(), GITHUB_REF=ref)
                subprocess.run([bash(), "-eo", "pipefail", "-c", gh + tier], cwd=folder, env=env, check=True, capture_output=True)
                return dict(line.split("=", 1) for line in output.read_text(encoding="utf-8").splitlines())

            git("init", "--quiet", "--initial-branch", "main")
            older, parent = commit("older"), commit("parent")
            git("checkout", "--quiet", "-b", "change")
            change = commit("change")
            self.assertEqual(outputs("pull_request", pr_base=older)["base"], older)
            git("checkout", "--quiet", "--detach", parent)
            git("merge", "--quiet", "--no-ff", "--message", "merge", change)
            merged = outputs("pull_request", pr_base=older)
            self.assertEqual((merged["base"], merged["mark"]), (parent, f"tested-{git('rev-parse', 'HEAD^{tree}')}-on-{parent}"), "the commit it was merged into")
            git("checkout", "--quiet", "main")
            git("merge", "--quiet", "--squash", change)
            git("commit", "--quiet", "--message", "squashed")
            self.assertEqual(outputs("push", green=parent, passed="7")["tested"], "7")
            self.assertIn(f"name={merged['mark']}&", Path(folder, "asked").read_text(encoding="utf-8"), "main asks for the mark that the pull request leaves")
            Path(folder, "asked").unlink()
            self.assertEqual(outputs("push", green="1" * 40)["everything"], "--everything", "no commit of this history was ever green")
            self.assertEqual(len(Path(folder, "asked").read_text(encoding="utf-8").splitlines()), 2, "the newest runs, and all of them when none of those is in this history")
            Path(folder, "asked").unlink()
            self.assertEqual(outputs("push", green=parent)["base"], parent)
            self.assertEqual(Path(folder, "asked").read_text(encoding="utf-8").count("workflows/ci.yml/runs"), 1, "the newest runs answer alone, however long the history is")
            with patch.dict(os.environ, LATER="1"):
                self.assertEqual(outputs("push", green=parent)["base"], parent, "a green commit that only the older pages name is found as well")
            for name, found in (("the run did not pass", outputs("push", green=parent)), ("the parent is not green", outputs("push", green=older, passed="7")), ("nightly", outputs("schedule", green=parent, passed="7"))):
                self.assertNotIn("tested", found, name)
            daily = outputs("schedule", green=parent, passed="7")
            self.assertEqual((daily["everything"], daily["tier"]), ("--everything", "main"))
            self.assertEqual(outputs("workflow_dispatch", green=parent, passed="7"), daily, "by hand main is tested as every day")
            with self.assertRaises(subprocess.CalledProcessError):
                outputs("workflow_dispatch", green=parent, ref="refs/heads/change")


if __name__ == "__main__":
    unittest.main()
