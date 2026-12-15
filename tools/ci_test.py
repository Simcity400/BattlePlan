"""Tests for tools/ci.py: python tools/ci_test.py"""

import argparse
import contextlib
import importlib.util
import io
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
SPEC.loader.exec_module(ci)

PIPELINE = """
tiers = ["check", "main"]
[pipeline]
implementation = ["tools/ci.py"]
[group.all]
setup = ["python"]
[toolchain.python]
files = []
[toolchain.rust]
files = ["Cargo.lock"]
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
inputs = ["src/**"]
command = ["slow"]
[[job]]
name = "clippy"
group = "all"
tier = "check"
kind = "crates"
toolchain = "rust"
shared = ["tools/clippy-wrapper.py"]
command = ["cargo", "clippy", "{packages}"]
[[job]]
name = "test"
group = "all"
tier = "check"
kind = "crates"
toolchain = "rust"
command = ["cargo", "test", "{packages}"]
"""


def crates(**deps):
    return {name: ci.Crate(name, f"crates/{name}", frozenset(uses), frozenset(uses)) for name, uses in deps.items()}


def context(changed, tree=None, workspace=None):
    tree = tree or {"src/a.rs", "src/b.rs", "README.md", "tools/scan.py", "Cargo.lock", "crates/core/src/lib.rs",
                    "crates/mid/src/lib.rs", "crates/top/src/lib.rs", "crates/other/src/lib.rs"}
    workspace = workspace or crates(core=[], mid=["core"], top=["mid"], other=[])
    pipeline = ci.load_pipeline(PIPELINE)
    definitions = {job.name: job.definition for job in pipeline.jobs}
    return ci.Context(set(tree), set(changed), workspace, pipeline, definitions, pipeline.frame)


def decide(name, ctx, tier="check"):
    job = next(job for job in ctx.pipeline.jobs if job.name == name)
    return ci.decide(job, ctx, tier)


class Globs(unittest.TestCase):
    def test_double_star_crosses_folders_and_single_star_does_not(self):
        match = ci.matcher(["src/**", "*.md", "tools/**/*.mjs"])
        self.assertTrue(match("src/deep/x.rs"))
        self.assertTrue(match("README.md"))
        self.assertFalse(match("docs/README.md"))
        self.assertTrue(match("tools/x.mjs"))
        self.assertTrue(match("tools/e2e/x.mjs"))
        self.assertFalse(match("tools/x.mjs.bak"))
        self.assertFalse(ci.matcher([])("anything"))
        self.assertFalse(ci.matcher(["Cargo.toml", "Cargo.lock"])("Cargo.toml.bak"))
        self.assertTrue(ci.matcher(["Cargo.toml", "Cargo.lock"])("Cargo.toml"))


class Gates(unittest.TestCase):
    def test_a_job_whose_inputs_did_not_change_is_skipped_not_passed(self):
        self.assertEqual(decide("scan", context(["docs/x.md"])).state, "skipped")
        self.assertEqual(decide("scan", context(["src/a.rs"])).state, "run")

    def test_a_later_tier_runs_the_jobs_of_the_earlier_ones(self):
        self.assertEqual(decide("scan", context(["src/a.rs"]), tier="main").state, "run")

    def test_a_job_of_a_later_tier_that_would_run_is_left_to_it(self):
        self.assertEqual(decide("slow", context(["src/a.rs"])).state, "later")
        self.assertEqual(decide("slow", context(["docs/x"])).state, "skipped")
        self.assertEqual(decide("slow", context(["src/a.rs"]), tier="main").state, "run")

    def test_a_changed_toolchain_file_runs_its_jobs(self):
        self.assertEqual(decide("clippy", context(["Cargo.lock"])).arguments, ["--workspace"])

    def test_a_job_whose_definition_changed_runs(self):
        ctx = context(["docs/x.md"])
        ctx.definitions = dict(ctx.definitions, scan="before")
        self.assertEqual(decide("scan", ctx).state, "run")
        ctx.definitions = None
        self.assertEqual(decide("scan", ctx).state, "run")

    def test_a_pipeline_edit_reaches_only_the_jobs_it_redefines(self):
        listed = PIPELINE.replace('implementation = ["tools/ci.py"]', 'implementation = ["tools/ci.py", "tools/ci.toml"]')
        added = ci.load_pipeline(listed + '[[job]]\nname = "new"\ngroup = "all"\ntier = "check"\ntoolchain = "rust"\nkind = "crates"\ncommand = ["new", "{packages}"]\n')
        ctx = context(["tools/ci.toml"])
        ctx.pipeline = added
        ctx.definitions = {job.name: job.definition for job in ci.load_pipeline(listed).jobs}
        ctx.frame = ci.load_pipeline(listed).frame
        self.assertEqual(ci.decide(next(job for job in added.jobs if job.name == "new"), ctx, "check").arguments, ["--workspace"])
        self.assertEqual(decide("clippy", ctx).state, "skipped", "a job the edit left as it was keeps its own scope")
        self.assertEqual(decide("scan", ctx).state, "skipped")
        ctx.frame = ci.load_pipeline(listed.replace('tiers = ["check", "main"]', 'tiers = ["check", "nightly", "main"]')).frame
        self.assertEqual(decide("clippy", ctx).arguments, ["--workspace"], "an edit outside the jobs reaches every job")
        ctx.frame = None
        self.assertEqual(decide("clippy", ctx).arguments, ["--workspace"], "so does a base whose pipeline cannot be read")
        ctx.pipeline = ci.load_pipeline(PIPELINE)
        ctx.definitions = {job.name: job.definition for job in ctx.pipeline.jobs}
        ctx.frame = ci.load_pipeline(listed).frame
        self.assertEqual(decide("clippy", ctx).arguments, ["--workspace"], "an edit that drops tools/ci.toml from the implementation still reaches every job")
        globbed = ci.load_pipeline(listed.replace('"tools/ci.py", "tools/ci.toml"', '"tools/**"'))
        ctx.pipeline, ctx.frame = globbed, globbed.frame
        ctx.definitions = {job.name: job.definition for job in globbed.jobs}
        self.assertEqual(decide("clippy", ctx).state, "skipped", "an implementation glob covering tools/ci.toml leaves a job-only edit to the jobs it redefines")
        ctx.changed = {"tools/ci.toml", "tools/ci.py"}
        self.assertEqual(decide("clippy", ctx).arguments, ["--workspace"], "and still widens on the rest of the implementation")
        self.assertIsNone(ci.base_pipeline(PIPELINE.replace("[toolchain.python]\nfiles = []\n[toolchain.rust]\nfiles = [\"Cargo.lock\"]\n", "toolchain = []\n")),
                          "a base whose tables have the wrong shape is unreadable, so a change repairing it still plans")

    def test_a_changed_group_redefines_its_jobs(self):
        changed = ci.load_pipeline(PIPELINE.replace('[group.all]\nsetup = ["python"]', '[group.all]\nsetup = ["python", "apt"]'))
        job = next(job for job in changed.jobs if job.name == "scan")
        self.assertEqual(ci.decide(job, context(["docs/x.md"]), "check").state, "run")


class PerFile(unittest.TestCase):
    def test_only_changed_files_run(self):
        self.assertEqual(decide("per-file", context(["src/a.rs", "src/b.rs", "docs/x.md"])).arguments, ["src/a.rs", "src/b.rs"])

    def test_a_changed_shared_input_rescans_every_file(self):
        decision = decide("per-file", context(["tools/scan.py"]))
        self.assertEqual(decision.arguments, ["README.md", "src/a.rs", "src/b.rs"])
        self.assertTrue(decision.whole)
        self.assertFalse(decide("per-file", context(["src/a.rs"])).whole)

    def test_a_deleted_file_is_not_scanned(self):
        self.assertEqual(decide("per-file", context(["src/gone.rs"])).state, "skipped")

    def test_long_file_lists_split_into_command_lines_that_fit(self):
        files = [f"src/{index:05}/{'x' * 90}.rs" for index in range(600)]
        commands = list(ci.batches(["scan", "{files}"], {}, files))
        self.assertGreater(len(commands), 1)
        self.assertTrue(all(sum(len(part) + 1 for part in command) <= ci.COMMAND_LIMIT for command in commands))
        self.assertEqual([file for command in commands for file in command[1:]], files)



class Crates(unittest.TestCase):
    def test_a_changed_crate_selects_itself_and_its_direct_dependents_only(self):
        decision = decide("clippy", context(["crates/core/src/lib.rs"]))
        self.assertEqual(decision.state, "run")
        self.assertEqual(decision.arguments, ["-p", "core", "-p", "mid"])


    def test_a_widening_file_runs_the_workspace(self):
        pipeline = PIPELINE.replace('command = ["cargo", "test", "{packages}"]\n', 'command = ["cargo", "test", "{packages}"]\nwiden = [".config/nextest.toml"]\n')
        ctx = context([".config/nextest.toml"])
        ctx.pipeline = ci.load_pipeline(pipeline)
        ctx.definitions = {job.name: job.definition for job in ctx.pipeline.jobs}
        job = next(job for job in ctx.pipeline.jobs if job.name == "test")
        self.assertEqual(ci.decide(job, ctx, "check").arguments, ["--workspace"])

    def test_the_linux_setup_script_alone_runs_the_linux_job_that_uses_it(self):
        ctx = context(["tools/linux-setup.sh"], tree={"tools/linux-setup.sh", "crates/platform/src/lib.rs"}, workspace=crates(platform=[]))
        ctx.pipeline = ci.load_pipeline((ROOT / "tools" / "ci.toml").read_text(encoding="utf-8"))
        ctx.definitions = {job.name: job.definition for job in ctx.pipeline.jobs}
        ctx.frame = ctx.pipeline.frame
        self.assertEqual(decide("rust-linux", ctx).state, "run")

    def test_a_platform_job_takes_only_the_crates_whose_tests_build_there(self):
        pipeline = ci.load_pipeline(PIPELINE.replace('command = ["cargo", "test", "{packages}"]\n', 'command = ["cargo", "test", "{packages}"]\nplatform = "elsewhere"\n')
                                    + '[platform.elsewhere]\nroots = ["t*", "other"]\nexclude = ["host"]\n')
        workspace = crates(core=[], mid=["core"], top=["mid"], other=[], host=["core"], shell=["host"])
        workspace["tested"] = ci.Crate("tested", "crates/tested", frozenset({"core", "host"}), frozenset({"core"}))
        self.assertEqual(ci.platform_crates(workspace, pipeline.platforms["elsewhere"]), {"core", "mid", "top", "other"})
        ctx = context(["crates/core/src/lib.rs"], workspace=workspace)
        ctx.pipeline, ctx.definitions = pipeline, {job.name: job.definition for job in pipeline.jobs}
        job = next(job for job in pipeline.jobs if job.name == "test")
        self.assertEqual(ci.decide(job, ctx, "check").arguments, ["-p", "core", "-p", "mid"])
        ctx.definitions = dict(ctx.definitions, test="before")
        self.assertEqual(ci.decide(job, ctx, "check").arguments, ["-p", "core", "-p", "mid", "-p", "other", "-p", "top"])
        ctx.changed = {"crates/host/src/lib.rs"}
        ctx.definitions = {job.name: job.definition for job in pipeline.jobs}
        self.assertEqual(ci.decide(job, ctx, "check").state, "skipped")
        with self.assertRaises(SystemExit):
            ci.load_pipeline(PIPELINE.replace('command = ["scan"]\n', 'command = ["scan"]\nplatform = "elsewhere"\n', 1)
                             + '[platform.elsewhere]\nroots = ["core"]\n')

    def test_a_platform_job_follows_a_target_dependency_only_where_its_cfg_holds(self):
        platform = ('[platform.elsewhere]\nroots = ["shell", "tool", "core", "plain"]\nexclude = ["host"]\n'
                    'cfg = [\'target_family = "unix"\', \'target_os = "linux"\']\n')
        pipeline = ci.load_pipeline(PIPELINE.replace('command = ["cargo", "test", "{packages}"]\n', 'command = ["cargo", "test", "{packages}"]\nplatform = "elsewhere"\n') + platform)
        manifests = {
            "Cargo.toml": '[workspace]\nmembers = ["crates/*"]\n',
            "crates/core/Cargo.toml": '[package]\nname = "core"\n',
            "crates/host/Cargo.toml": '[package]\nname = "host"\n',
            "crates/shell/Cargo.toml": '[package]\nname = "shell"\n[dependencies]\ncore = { path = "../core" }\n'
                                       '[target.\'cfg(windows)\'.dependencies]\nhost = { path = "../host" }\n'
                                       '[target.\'cfg(not(any(windows, target_os = "macos")))\'.dev-dependencies]\ncore = { path = "../core" }\n',
            "crates/tool/Cargo.toml": '[package]\nname = "tool"\n[target.\'cfg(all(unix, not(windows)))\'.dependencies]\nhost = { path = "../host" }\n',
            "crates/plain/Cargo.toml": '[package]\nname = "plain"\n[dependencies]\nhost = { path = "../host" }\n',
        }
        with tempfile.TemporaryDirectory() as folder:
            for name, text in manifests.items():
                Path(folder, name).parent.mkdir(parents=True, exist_ok=True)
                Path(folder, name).write_text(text, encoding="utf-8")
            workspace = ci.crates_from_manifests(folder)
            self.assertEqual(workspace["shell"].libraries, {"core", "host"}, "a job on no platform still follows every target's edges")
            self.assertEqual(ci.platform_crates(workspace, pipeline.platforms["elsewhere"]), {"core", "shell"},
                             "a cfg(windows) edge to an excluded crate does not drop its user; one that holds there, or an unconditional one, does")
            job = next(job for job in pipeline.jobs if job.name == "test")
            ctx = context(["crates/core/src/lib.rs"], workspace=workspace)
            ctx.pipeline, ctx.definitions = pipeline, {job.name: job.definition for job in pipeline.jobs}
            self.assertEqual(ci.decide(job, ctx, "check").arguments, ["-p", "core", "-p", "shell"])
            ctx.changed = {"crates/host/src/lib.rs"}
            self.assertEqual(ci.decide(job, ctx, "check").state, "skipped", "a crate the platform never builds plans nothing there")
            self.assertEqual(decide("test", context(["crates/host/src/lib.rs"], workspace=workspace)).arguments,
                             ["-p", "host", "-p", "plain", "-p", "shell", "-p", "tool"], "and still plans its users on no platform")
            for target in ('cfg(target_arch = "x86_64")', "x86_64-pc-windows-msvc", "cfg(windows"):
                with self.subTest(target=target):
                    Path(folder, "crates/tool/Cargo.toml").write_text(f'[package]\nname = "tool"\n[target.\'{target}\'.dependencies]\nhost = {{ path = "../host" }}\n', encoding="utf-8")
                    with self.assertRaisesRegex(SystemExit, r"tool.*" + re.escape(target)):
                        ci.platform_crates(ci.crates_from_manifests(folder), pipeline.platforms["elsewhere"])
        with self.assertRaisesRegex(SystemExit, "cfg"):
            ci.load_pipeline(PIPELINE + platform.replace("'target_os = \"linux\"'", "'target_os = linux'"))

    def test_a_changed_crate_job_definition_checks_the_workspace(self):
        ctx = context(["docs/x.md"])
        ctx.definitions = dict(ctx.definitions, clippy="before")
        self.assertEqual(decide("clippy", ctx).arguments, ["--workspace"])

    def test_unlisted_crates_skip_and_a_crate_change_cannot_run(self):
        ctx = context(["docs/x.md"])
        ctx.crates = None
        self.assertEqual(decide("clippy", ctx).state, "skipped")
        ctx.changed = {"crates/core/src/lib.rs"}
        self.assertEqual(decide("clippy", ctx).state, "not run")

    def test_a_job_without_dependents_takes_the_changed_crates_only(self):
        pipeline = ci.load_pipeline(PIPELINE.replace('command = ["cargo", "clippy", "{packages}"]\n', 'command = ["cargo", "clippy", "{packages}"]\ndependents = false\n'))
        ctx = context(["crates/core/src/lib.rs"])
        ctx.pipeline, ctx.definitions = pipeline, {job.name: job.definition for job in pipeline.jobs}
        job = next(job for job in pipeline.jobs if job.name == "clippy")
        self.assertEqual(ci.decide(job, ctx, "check").arguments, ["-p", "core"])
        ctx.transitive = True
        self.assertEqual(ci.decide(job, ctx, "main").arguments, ["-p", "core"])
        ctx.everything = True
        self.assertEqual(ci.decide(job, ctx, "main").arguments, ["--workspace"])

    def test_main_takes_every_crate_above_a_change_and_every_crate_whose_tests_use_one(self):
        workspace = dict(crates(core=[], mid=["core"], top=["mid"], other=[]),
                         probe=ci.Crate("probe", "crates/probe", frozenset({"top"}), frozenset()),
                         outer=ci.Crate("outer", "crates/outer", frozenset({"probe"}), frozenset({"probe"})))
        ctx = context(["crates/core/src/lib.rs"], workspace=workspace)
        self.assertEqual(decide("test", ctx).arguments, ["-p", "core", "-p", "mid"])
        ctx.transitive = True
        decision = decide("test", ctx, tier="main")
        self.assertEqual(decision.arguments, ["-p", "core", "-p", "mid", "-p", "probe", "-p", "top"])
        self.assertEqual(decision.beyond, ["probe", "top"])
        self.assertEqual(decision.detail, "4 crates (2 beyond a pull request's scope)")
        self.assertEqual(decide("test", context(["docs/x.md"], workspace=workspace), tier="main").state, "skipped")


    def test_a_nested_crate_folder_owns_its_files(self):
        workspace = {"outer": ci.Crate("outer", "crates/outer", frozenset()),
                     "inner": ci.Crate("inner", "crates/outer/inner", frozenset())}
        owner = ci.crate_owner(workspace)
        self.assertEqual(owner("crates/outer/inner/src/lib.rs"), "inner")
        self.assertEqual(owner("crates/outer/src/lib.rs"), "outer")
        self.assertIsNone(owner("docs/x.md"))

    def test_manifests_map_path_dependencies_to_workspace_crates(self):
        import tempfile
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            files = {
                "Cargo.toml": '[workspace]\nmembers = ["crates/*"]\nexclude = ["crates/gone"]\n'
                              '[workspace.dependencies]\nshared-core = { path = "crates/core" }\nserde = "1"\n',
                "crates/core/Cargo.toml": '[package]\nname = "core"\n[dependencies]\nserde = { workspace = true }\n',
                "crates/mid/Cargo.toml": '[package]\nname = "mid"\n[dev-dependencies]\nshared-core = { workspace = true }\n',
                "crates/top/Cargo.toml": '[package]\nname = "top"\n[target."cfg(windows)".dependencies]\nm = { package = "mid", path = "../mid" }\n'
                                         '[dependencies]\ntao = { path = "../../vendor/tao" }\n'
                                         '[target.\'cfg(all(windows))\'.dev-dependencies]\nshared-core = { workspace = true, features = ["x"] }\n'
                                         'test-unify = { path = "../test-unify" }\n',
                "crates/test-unify/Cargo.toml": '[package]\nname = "test-unify"\n',
                "crates/gone/Cargo.toml": '[package]\nname = "gone"\n',
                "fuzz/Cargo.toml": '[package]\nname = "fuzz"\n[dependencies]\nt = { package = "top", path = "../crates/top" }\n',
            }
            for name, text in files.items():
                Path(root, name).parent.mkdir(parents=True, exist_ok=True)
                Path(root, name).write_text(text, encoding="utf-8")
            found = ci.crates_from_manifests(root)
            self.assertEqual(sorted(found), ["core", "mid", "test-unify", "top"])
            self.assertEqual(found["mid"].deps, {"core"})
            self.assertEqual(found["mid"].libraries, set())
            self.assertEqual(found["top"].deps, {"mid", "test-unify"})
            self.assertEqual(found["top"].libraries, {"mid"})
            self.assertEqual(found["core"].folder, "crates/core")
            self.assertEqual(ci.manifest_reach(root, "fuzz/Cargo.toml", found), {"top", "mid"})
            self.assertIsNone(ci.manifest_reach(root, "missing/Cargo.toml", found))
        pipeline = ci.load_pipeline(PIPELINE + '[[job]]\nname = "fuzz"\ngroup = "all"\ntier = "check"\ntoolchain = "rust"\n'
                                               'inputs = ["fuzz/**"]\nmanifest = "fuzz/Cargo.toml"\ncommand = ["cargo", "check"]\n')
        ctx = context(["crates/core/src/lib.rs"])
        ctx.pipeline, ctx.definitions = pipeline, {job.name: job.definition for job in pipeline.jobs}
        ctx.reach = {"fuzz": {"mid"}}
        self.assertEqual(decide("fuzz", ctx).state, "skipped")
        ctx.changed = {"crates/mid/src/lib.rs"}
        self.assertEqual(decide("fuzz", ctx).state, "run")
        ctx.reach = {"fuzz": None}
        ctx.changed = {"crates/core/src/lib.rs"}
        self.assertEqual(decide("fuzz", ctx).state, "run")

    def test_a_job_naming_a_package_runs_for_the_crates_its_library_builds_on_only(self):
        pipeline = ci.load_pipeline(PIPELINE + '[[job]]\nname = "shipped"\ngroup = "all"\ntier = "check"\ntoolchain = "rust"\n'
                                               'inputs = ["ui/generated.ts"]\npackage = "mid"\ncommand = ["cargo", "check"]\n')
        job = next(job for job in pipeline.jobs if job.name == "shipped")
        workspace = crates(core=[], mid=["core"], top=["mid"], other=[])
        self.assertEqual(ci.job_reach(ROOT, job, workspace), {"mid", "core"})
        ctx = context(["crates/top/src/lib.rs", "crates/other/src/lib.rs"])
        ctx.pipeline, ctx.definitions = pipeline, {job.name: job.definition for job in pipeline.jobs}
        ctx.reach = {"shipped": ci.job_reach(ROOT, job, workspace)}
        self.assertEqual(decide("shipped", ctx).state, "skipped")
        for path in ("crates/core/src/lib.rs", "crates/mid/src/lib.rs", "ui/generated.ts", "Cargo.lock"):
            ctx.changed = {path}
            self.assertEqual(decide("shipped", ctx).state, "run", path)
        with self.assertRaises(SystemExit):
            ci.job_reach(ROOT, job, crates(core=[]))



class Verdict(unittest.TestCase):
    def outcomes(self, *states):
        return [ci.Outcome(f"job{index}", state) for index, state in enumerate(states)]

    def test_a_job_that_could_not_run_is_never_a_success(self):
        self.assertEqual(ci.verdict(self.outcomes("pass", "not run", "skipped")), "error")
        self.assertEqual(ci.verdict(self.outcomes("pass", "not run", "fail")), "failure")
        self.assertEqual(ci.verdict(self.outcomes("pass", "skipped", "later", "ci only")), "success")

    def test_a_part_a_job_could_not_run_here_is_named_in_its_detail(self):
        log = "$ check\ntree: 3 files\nnot run here: installation comparison (no game installation)\n0 finding(s)\n"
        self.assertEqual(ci.not_run_here(log), ["not run here: installation comparison (no game installation)"])
        self.assertEqual(ci.not_run_here("  not run here: indented output is not a note\n"), [])

    def test_runner_surfaces_not_run_here_notes_for_both_pass_and_fail_outcomes(self):
        job = next(item for item in ci.load_pipeline(PIPELINE).jobs if item.name == "scan")
        cases = [
            ("current", 0, "installation comparison: 2 game and mod folders, 1 files\n", "pass", "success", []),
            ("no-install", 0, "not run here: installation comparison (no game installation)\n", "pass", "success",
             ["not run here: installation comparison (no game installation)"]),
            ("tree-only", 0, "not run here: installation comparison (--tree-only)\n", "pass", "success",
             ["not run here: installation comparison (--tree-only)"]),
            ("no-index", 1, "not run here: installation comparison (no index at /tmp/index.sqlite3; run python tools/check-game-content.py)\n",
             "fail", "failure", ["not run here: installation comparison (no index at /tmp/index.sqlite3; run python tools/check-game-content.py)", "exit 1"]),
            ("stale-mod", 1, "not run here: installation comparison for mod extra (index out of date; run python tools/check-game-content.py)\n",
             "fail", "failure", ["not run here: installation comparison for mod extra (index out of date; run python tools/check-game-content.py)", "exit 1"]),
        ]
        with tempfile.TemporaryDirectory() as folder:
            runner = ci.Runner(Path(folder), {}, {}, local=True)
            for label, code, output, state, expected_verdict, snippets in cases:
                with self.subTest(case=label):
                    def ran(_command, log, text=output, exit_code=code):
                        Path(log).write_text(text, encoding="utf-8")
                        return exit_code
                    with patch.object(runner, "execute", side_effect=ran):
                        outcome = runner.run(ci.Decision(job, "run"))
                    self.assertEqual(outcome.state, state)
                    self.assertEqual(ci.verdict([outcome]), expected_verdict)
                    for snippet in snippets:
                        self.assertIn(snippet, outcome.detail)
                    if not snippets:
                        self.assertEqual(outcome.detail, "")

    def test_every_junit_failure_is_reported_with_its_output(self):
        report = """<testsuites><testsuite name="dashboard-base">
            <testcase name="ready"/><testcase name="ignored"><skipped/></testcase>
            <testcase name="needs_tables"><failure type="test failure with exit code 101"/>
            <system-err>thread 'needs_tables' panicked at test.rs:1:1:
BATTLEPLAN_GAME_DIR</system-err></testcase></testsuite>
            <testsuite name="consumer::integration"><testcase name="lost"><error message="interrupted"/></testcase>
            </testsuite></testsuites>"""
        lines = ci.failure_report(report, {"consumer"})
        self.assertEqual(lines[0], "1 passed, 2 failed")
        timed = report.replace("<testsuites>", '<testsuites time="21.5">')
        self.assertEqual(ci.failure_report(timed)[0], "1 passed, 2 failed in 21.5s")
        timed = timed.replace('name="ready"', 'name="ready" time="20.3"').replace('name="ignored"', 'name="ignored" time="40"')
        self.assertIn("Slowest tests: dashboard-base ready (20.3s)", ci.failure_report(timed))
        self.assertIn("--- FAIL dashboard-base needs_tables", lines)
        self.assertIn("BATTLEPLAN_GAME_DIR", lines)
        self.assertIn("--- FAIL consumer::integration lost (beyond a pull request's scope)", lines)
        self.assertTrue(any("interrupted" in line for line in lines))
        self.assertIsNone(ci.failure_report("not XML"))

    def test_every_compiler_error_of_a_log_is_reported_once_with_its_message(self):
        mismatch = ["error[E0308]: mismatched types", "  --> crates/a/src/lib.rs:7:9", "   |", " 7 |     row",
                    "   |     ^^^ expected `u32`, found `usize`", ""]
        log = ["   Compiling a v0.1.0 (crates/a)", "warning: unused import: `x`", " --> crates/a/src/lib.rs:1:5", *mismatch,
               "error: could not compile `a` (lib) due to 1 previous error", "   Compiling b v0.1.0 (crates/b)", *mismatch,
               "warning: build failed, waiting for other jobs to finish..."]
        errors = ci.compile_errors(log)
        self.assertEqual(errors, ["\n".join(mismatch[:-1]), "error: could not compile `a` (lib) due to 1 previous error"])
        self.assertEqual(ci.compile_errors(["warning: unused", "   Compiling a v1"]), [])


class ReviewOfFourteen(unittest.TestCase):
    def test_a_planned_job_the_runner_would_skip_fails_the_leg(self):
        ctx = context(["src/a.rs"])
        decisions = [decide(name, ctx) for name in ("scan", "ratchet")]
        skipped = [decide("scan", context(["docs/x.md"])), decisions[1]]
        self.assertEqual(ci.unplanned_outcomes(["scan", "ratchet"], decisions), [])
        failures = ci.unplanned_outcomes(["scan", "ratchet", "gone"], skipped)
        self.assertEqual([(o.name, o.state) for o in failures], [("scan", "fail"), ("gone", "fail")])
        self.assertEqual(ci.verdict(failures), "failure")

    def test_a_change_to_the_pipeline_implementation_runs_every_job(self):
        ctx = context(["tools/ci.py"])
        for name in ("scan", "ratchet", "per-file", "clippy"):
            self.assertEqual(decide(name, ctx).state, "run", name)
        self.assertEqual(decide("clippy", ctx).arguments, ["--workspace"])

    def test_a_change_to_a_jobs_implementation_script_runs_it(self):
        self.assertEqual(decide("clippy", context(["tools/clippy-wrapper.py"])).arguments, ["--workspace"])
        self.assertEqual(decide("clippy", context(["tools/scan.py"])).state, "skipped")

    def test_an_unreadable_crate_graph_never_skips_a_widened_job(self):
        pipeline = PIPELINE.replace('command = ["cargo", "test", "{packages}"]\n', 'command = ["cargo", "test", "{packages}"]\nwiden = [".config/nextest.toml"]\n')
        ctx = context([".config/nextest.toml"])
        ctx.pipeline = ci.load_pipeline(pipeline)
        ctx.definitions = {job.name: job.definition for job in ctx.pipeline.jobs}
        ctx.crates = None
        job = next(job for job in ctx.pipeline.jobs if job.name == "test")
        self.assertEqual(ci.decide(job, ctx, "check").state, "not run")

    def test_a_tree_base_ratchets_against_heads_first_parent(self):
        empty_tree = ci.git("hash-object", "-t", "tree", "--stdin", data=b"").strip()
        parent = ci.git("rev-parse", "HEAD^1").strip()
        self.assertEqual(ci.ratchet_base(empty_tree), parent)
        self.assertEqual(ci.ratchet_base(parent), parent)

    def test_a_rolled_back_tip_ratchets_against_the_shared_history(self):
        original = ci.git
        answers = {("cat-file", "-t", "replaced-tip"): "commit", ("merge-base", "HEAD", "replaced-tip"): "head"}
        ci.git = lambda *args, check=True, data=None: answers.get(args, "")
        try:
            self.assertEqual(ci.ratchet_base("replaced-tip"), "head")
        finally:
            ci.git = original
        parent = ci.git("rev-parse", "HEAD^1").strip()
        self.assertEqual(ci.ratchet_base(parent), parent)

    def test_every_group_runs_on_a_fixed_github_hosted_label(self):
        pipeline = ci.load_pipeline((ROOT / "tools" / "ci.toml").read_text(encoding="utf-8"))
        workflow = (ROOT / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8")
        found = re.search(r"runs-on: \$\{\{ fromJSON\('(\{.*?\})'\)\[matrix\.group\] \}\}", workflow)
        self.assertIsNotNone(found)
        labels = ci.json.loads(found.group(1))
        self.assertEqual(sorted(labels), sorted(pipeline.groups))
        for label in labels.values():
            self.assertRegex(label, r"^(ubuntu|windows)-(latest|\d{2,4}(\.\d+)?)$")
        self.assertNotIn("matrix.os", workflow)

    def test_a_pull_request_compares_with_the_commit_it_was_merged_into(self):
        workflow = yaml.safe_load((ROOT / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8"))
        tier = next(step["run"] for step in workflow["jobs"]["changes"]["steps"] if step.get("id") == "tier")
        bash = shutil.which("bash")
        self.assertIsNotNone(bash)
        with tempfile.TemporaryDirectory() as folder:
            def git(*args):
                identity = ["-c", "user.name=ci", "-c", "user.email=ci@example.invalid", "-c", "commit.gpgsign=false"]
                return subprocess.run(["git", *identity, *args], cwd=folder, capture_output=True, text=True, check=True).stdout.strip()

            def commit(name):
                Path(folder, name).write_text(name, encoding="utf-8")
                git("add", name)
                git("commit", "--quiet", "--message", name)
                return git("rev-parse", "HEAD")

            def base(event_base):
                output = Path(folder, "output")
                output.write_text("", encoding="utf-8")
                env = dict(ci.os.environ, EVENT="pull_request", PR_BASE=event_base, GITHUB_OUTPUT=output.as_posix())
                subprocess.run([bash, "-e", "-c", tier], cwd=folder, env=env, check=True, capture_output=True)
                return dict(line.split("=", 1) for line in output.read_text(encoding="utf-8").splitlines())["base"]

            git("init", "--quiet", "--initial-branch", "main")
            opened = commit("opened")
            git("checkout", "--quiet", "-b", "change")
            change = commit("change")
            self.assertEqual(base(opened), opened)
            git("checkout", "--quiet", "main")
            merged_into = commit("merged-since")
            git("merge", "--quiet", "--no-ff", "--message", "merge", change)
            self.assertEqual(base(opened), merged_into)


class Sharding(unittest.TestCase):
    WORKSPACE = crates(hub=[], mid=["hub"], app=["mid", "hub"], tool=["hub"], leaf=[], other=["leaf"])
    COSTS = {"hub": (600, 900), "mid": (300, 600), "app": (300, 1200), "tool": (100, 900), "leaf": (500, 300), "other": (50, 100)}

    @staticmethod
    def table(costs):
        return ci.json.dumps({"crates": {name: {"build": build, "test": test} for name, (build, test) in costs.items()}})

    @staticmethod
    def split_at(workspace, names, costs, dirty, count):
        load, split = ci.split_options(workspace, names, costs, dirty, count)[count - 1]
        return [packages for packages, _ in split], load

    def sharded(self, changed, tier="check", shards=2, everything=False):
        pipeline = PIPELINE.replace('command = ["cargo", "test", "{packages}"]\n', f'command = ["cargo", "test", "{{packages}}"]\nshards = {shards}\n')
        tree = {f"crates/{name}/src/lib.rs" for name in self.WORKSPACE}
        ctx = context(changed, tree=tree, workspace=self.WORKSPACE)
        ctx.pipeline = ci.load_pipeline(pipeline)
        ctx.definitions = {job.name: job.definition for job in ctx.pipeline.jobs}
        ctx.everything, ctx.transitive = everything, tier != "check"
        return ctx, [ci.decide(job, ctx, tier) for job in ctx.pipeline.jobs], self.table(self.COSTS)

    def test_every_crate_runs_once_and_a_dependent_joins_the_runner_building_its_dependencies(self):
        everything = frozenset(self.WORKSPACE)
        split, _ = self.split_at(self.WORKSPACE, sorted(self.WORKSPACE), self.COSTS, everything, 2)
        self.assertEqual(sorted(name for shard in split for name in shard), sorted(self.WORKSPACE))
        self.assertEqual(split, self.split_at(self.WORKSPACE, list(reversed(sorted(self.WORKSPACE))), self.COSTS, everything, 2)[0])
        clusters = crates(hub=[], app=["hub"], leaf=[], other=["leaf"])
        costs = {"hub": (500, 0), "app": (0, 100), "leaf": (500, 0), "other": (0, 100)}
        split, load = self.split_at(clusters, sorted(clusters), costs, frozenset(clusters), 2)
        self.assertEqual((sorted(split), load), ([["app", "hub"], ["leaf", "other"]], 600))

    def test_a_library_the_restored_cache_holds_costs_nothing(self):
        _, load = self.split_at(self.WORKSPACE, ["app"], self.COSTS, frozenset(self.WORKSPACE), 1)
        self.assertEqual(load, 1200 + 300 + 300 + 600)
        _, load = self.split_at(self.WORKSPACE, ["app"], self.COSTS, frozenset({"app"}), 1)
        self.assertEqual(load, 1200 + 300)
        _, decisions, _ = self.sharded(["crates/mid/src/lib.rs"])
        self.assertEqual(next(d for d in decisions if d.job.name == "test").dirty, {"mid", "app"})
        _, decisions, _ = self.sharded(["crates/mid/src/lib.rs", "Cargo.lock"])
        self.assertEqual(next(d for d in decisions if d.job.name == "test").dirty, set(self.WORKSPACE))
        tested_only = dict(self.WORKSPACE, app=ci.Crate("app", "crates/app", frozenset({"mid", "hub"}), frozenset({"hub"})))
        self.assertEqual(ci.dependents_closure(tested_only, {"mid"}), {"mid"})
        _, load = self.split_at(tested_only, ["app", "tool"], self.COSTS, frozenset(tested_only), 1)
        self.assertEqual(load, 1200 + 900 + 300 + 300 + 100 + 600)
        tested_only["mid"] = ci.Crate("mid", "crates/mid", frozenset({"leaf"}), frozenset())
        _, load = self.split_at(tested_only, ["app"], self.COSTS, frozenset(tested_only), 1)
        self.assertEqual(load, 1200 + 300 + 300 + 600, "a dependency's own dev-dependencies never build")

    def test_duplicate_builds_fit_beside_a_longer_unrelated_test(self):
        graph = crates(large=[], shared=[], a=["shared"], b=["shared"], c=[])
        costs = {"large": (0, 1000), "shared": (500, 0), "a": (0, 200), "b": (0, 200), "c": (0, 600)}
        split, load = self.split_at(graph, ["large", "a", "b", "c"], costs, frozenset(graph), 3)
        self.assertEqual((sorted(split), load), ([["a", "b"], ["c"], ["large"]], 1000))

    def test_slow_nextest_package_uses_complete_disjoint_partitions_inside_the_runner_budget(self):
        pipeline = ci.load_pipeline(ci.PIPELINE.read_text(encoding="utf-8"))
        job = next(j for j in pipeline.jobs if j.name == "rust-test")
        workspace = crates(**{"app-shell": [], "a": [], "b": [], "c": []})
        table = self.table({"app-shell": (10, 200), "a": (10, 10), "b": (10, 600), "c": (10, 900)})

        def commands(names):
            decision = ci.Decision(job, "run", crates=names)
            legs = ci.matrix_legs(pipeline, [decision], workspace, table)
            self.assertLessEqual(len(legs), job.shards)
            result = []
            for leg in legs:
                cut, refused = ci.take_shard(pipeline, [decision], leg["shard"], workspace, table)
                self.assertFalse(refused)
                result.append(cut[0].arguments)
            return result

        self.assertEqual(commands(["app-shell"]), [["-p", "app-shell", "--partition", f"count:{i}/3"] for i in range(1, 4)])
        self.assertEqual(commands(["a"]), [["-p", "a"]])
        self.assertIn(["-p", "a"], commands(["app-shell", "a"]), "a small neighbour builds only once")
        mixed = commands(sorted(workspace))
        self.assertEqual(mixed, commands(sorted(workspace, reverse=True)))
        whole = []
        partitions = {}
        for args in mixed:
            if "--partition" in args:
                self.assertEqual(args[-2], "--partition")
                partitions.setdefault(tuple(args[:-2]), []).append(args[-1])
            else:
                whole.extend(args[1::2])
        self.assertEqual(len(partitions), 1)
        for packages, pieces in partitions.items():
            self.assertEqual(packages, ("-p", "app-shell"))
            self.assertEqual(pieces, [f"count:{i}/{len(pieces)}" for i in range(1, len(pieces) + 1)])
            whole.extend(packages[1::2])
        self.assertEqual(sorted(whole), sorted(workspace))

    def test_a_runner_is_added_only_while_it_saves_more_than_the_slack(self):
        pair = crates(a=[], b=[])
        pipeline = ci.load_pipeline(ci.PIPELINE.read_text(encoding="utf-8"))
        job = next(job for job in pipeline.jobs if job.name == "rust-linux")

        def split(names, costs):
            decision = ci.Decision(job, "run", crates=names, dirty=frozenset(pair))
            return list(ci.plan_shards(pipeline, [decision], pair, self.table(costs))[job.name].values())

        small = {"a": (0, ci.LEG_SLACK / 2), "b": (0, ci.LEG_SLACK / 2)}
        self.assertEqual(split(["a", "b"], small), [(["a", "b"], "")])
        large = {"a": (0, 4 * ci.LEG_SLACK), "b": (0, 4 * ci.LEG_SLACK)}
        self.assertEqual(split(["a", "b"], large), [(["a"], ""), (["b"], "")])
        self.assertEqual(split(["a"], large), [(["a"], "")])

    def test_a_second_platform_can_use_fewer_runners_while_the_first_is_busy(self):
        pipeline = ci.load_pipeline(ci.PIPELINE.read_text(encoding="utf-8"))
        jobs = {job.name: job for job in pipeline.jobs}
        workspace = crates(heavy=[], a=[], b=[])
        table = self.table({"heavy": (0, 1100), "a": (0, 500), "b": (0, 500)})
        windows = ci.Decision(jobs["rust-test"], "run", crates=["heavy"])
        linux = ci.Decision(jobs["rust-linux"], "run", crates=["a", "b"])
        alone = ci.matrix_legs(pipeline, [linux], workspace, table)
        self.assertEqual(len(alone), 2)
        both = ci.matrix_legs(pipeline, [windows, linux], workspace, table)
        self.assertEqual(len(both), 2)
        leg = next(leg for leg in both if leg["jobs"] == "rust-linux")
        cut, refused = ci.take_shard(pipeline, [windows, linux], leg["shard"], workspace, table, planned=["rust-linux"])
        self.assertFalse(refused)
        self.assertEqual([d.crates for d in cut], [["a", "b"]])
        _, refused = ci.take_shard(pipeline, [linux], leg["shard"], workspace, table)
        self.assertEqual([outcome.state for outcome in refused], ["fail"])

    def test_a_crate_the_table_lacks_takes_the_median_and_no_table_weighs_all_alike(self):
        weights = ci.load_weights(crates(a=[], b=[], c=[], new=[]), self.table({"a": (1, 10), "b": (2, 20), "c": (3, 30), "gone": (9, 90)}))
        self.assertEqual(weights, {"a": (1, 10), "b": (2, 20), "c": (3, 30), "new": (2, 20)})
        self.assertEqual(ci.load_weights(crates(a=[]), ""), {"a": (1, 1)})
        for broken in ("not json", '{"crates": {"a": {"build": 1}}}', '{"crates": {"a": {"build": "x", "test": 1}}}',
                       '{"crates": {"a": {"build": -1, "test": 1}}}', '{"crates": []}'):
            with self.assertRaises(SystemExit, msg=broken):
                ci.load_weights({}, broken)


    def test_a_cold_runs_timings_and_test_report_give_each_crate_its_build_and_test(self):
        units = [{"name": "app", "target": "", "duration": 10}, {"name": "app", "target": " build-script (run)", "duration": 1},
                 {"name": "app", "target": ' app "lib" (test)', "duration": 20}, {"name": "app", "target": ' x "bin" (test)', "duration": 5},
                 {"name": "app", "target": ' e "example"', "duration": 2}, {"name": "serde", "target": "", "duration": 99}]
        timings = f"<script>const UNIT_DATA = {ci.json.dumps(units)};\nconst CONCURRENCY_DATA = [];</script>"
        report = ('<testsuites><testsuite name="app"><testcase name="a" time="1.5"/></testsuite>'
                  '<testsuite name="app::bin/x"><testcase name="b" time="0.5"/></testsuite></testsuites>')
        with tempfile.TemporaryDirectory() as folder:
            html, xml, weights = (Path(folder) / name for name in ("timings.html", "junit.xml", "weights.json"))
            html.write_text(timings, encoding="utf-8")
            xml.write_text(report, encoding="utf-8")
            weights.write_text(ci.json.dumps({"crates": {"gone": {"build": 1.0, "test": 1.0}}}), encoding="utf-8")
            with patch.object(ci, "crates_from_manifests", return_value=crates(app=[])):
                ci.write_weights(html, xml, weights)
            self.assertEqual(ci.json.loads(weights.read_text(encoding="utf-8")),
                             {"crates": {"app": {"build": 11.0, "test": 29.0}}})

    def test_changes_and_each_runner_split_a_job_alike(self):
        ctx, decisions, table = self.sharded(["crates/hub/src/lib.rs"])
        legs = ci.matrix_legs(ctx.pipeline, decisions, ctx.crates, table)
        tests = [leg for leg in legs if leg["jobs"] == "test"]
        self.assertEqual([leg["shard"].rsplit("/", 1)[0] for leg in tests], ["1/2", "2/2"])
        self.assertEqual([leg["name"] for leg in tests], ["test 1/2", "test 2/2"])
        self.assertTrue(all(leg["needs_python"] for leg in legs))
        self.assertIn("clippy", next(leg for leg in legs if leg["shard"] == "")["jobs"].split())
        self.assertEqual({leg["name"]: leg["cache"] for leg in legs}, {"all": "group-all", "test 1/2": "test", "test 2/2": "test"})
        taken = []
        for leg in tests:
            cut, refused = ci.take_shard(ctx.pipeline, [d for d in decisions if d.job.name == "test"], leg["shard"], ctx.crates, table)
            self.assertEqual(refused, [])
            taken += cut[0].arguments[1::2]
        self.assertEqual(sorted(taken), ["app", "hub", "mid", "tool"])

    def test_a_draft_holds_the_suites_back_and_says_so_to_the_check(self):
        ctx, decisions, table = self.sharded(["crates/hub/src/lib.rs"])
        for draft, held in ((False, "false"), (True, "true")):
            with tempfile.TemporaryDirectory() as folder:
                output = Path(folder) / "output"
                args = argparse.Namespace(tier="check", base="base", exact_base=False, everything=False, draft=draft, github_output=output)
                with patch.object(ci, "plan", return_value=(ctx, {}, decisions, "base")), patch.object(ci, "committed_weights", return_value=table), \
                        patch.object(ci, "DRAFT_SKIPS", {"test"}), contextlib.redirect_stdout(io.StringIO()):
                    self.assertEqual(ci.changes(args), 0)
                lines = dict(line.split("=", 1) for line in output.read_text(encoding="utf-8").splitlines())
            jobs = {job for leg in ci.json.loads(lines["matrix"]) for job in leg["jobs"].split()}
            self.assertEqual((lines["held"], "test" in jobs, "clippy" in jobs), (held, not draft, True), draft)

    def test_a_runner_that_would_split_otherwise_fails_its_leg(self):
        ctx, decisions, table = self.sharded(["crates/hub/src/lib.rs"])
        mine = [d for d in decisions if d.job.name == "test"]
        legs = [leg for leg in ci.matrix_legs(ctx.pipeline, decisions, ctx.crates, table) if leg["jobs"] == "test"]
        digest = legs[0]["shard"].rsplit("/", 1)[1]
        for shard in (f"3/3/{digest}", f"1/1/{digest}", "1/2/000000000000", "1/2", "x"):
            _, refused = ci.take_shard(ctx.pipeline, mine, shard, ctx.crates, table)
            self.assertEqual([o.state for o in refused], ["fail"], shard)
        moved = self.table(dict(self.COSTS, tool=(100, 5000)))
        _, refused = ci.take_shard(ctx.pipeline, mine, legs[0]["shard"], ctx.crates, moved)
        self.assertEqual([o.state for o in refused], ["fail"])

    def test_everything_tests_the_workspace_and_names_what_lies_beyond_a_pull_requests_scope(self):
        _, decisions, _ = self.sharded(["crates/leaf/src/lib.rs"], tier="main", everything=True)
        decision = next(d for d in decisions if d.job.name == "test")
        self.assertEqual(decision.arguments, ["--workspace"])
        self.assertEqual(decision.beyond, ["app", "hub", "mid", "tool"])
        self.assertIn("workspace-wide; 4 beyond a pull request's scope", decision.detail)
        _, decisions, _ = self.sharded(["crates/leaf/src/lib.rs"], tier="main")
        self.assertEqual(next(d for d in decisions if d.job.name == "test").arguments, ["-p", "leaf", "-p", "other"])
        _, decisions, _ = self.sharded(["docs/x.md"], tier="main", everything=True)
        decision = next(d for d in decisions if d.job.name == "test")
        self.assertEqual((decision.state, decision.arguments), ("run", ["--workspace"]))
        self.assertEqual(len(decision.beyond), len(self.WORKSPACE))
        self.assertEqual(next(d for d in decisions if d.job.name == "scan").state, "run")


    def test_a_sharded_command_gets_its_own_legs_and_runner_argument(self):
        ctx = context(["src/a.rs"])
        ctx.pipeline = ci.load_pipeline(PIPELINE.replace('command = ["scan"]\n',
                                                        'command = ["scan", "--shard", "{shard}"]\nshards = 4\n'))
        decisions = [ci.decide(job, ctx, "check") for job in ctx.pipeline.jobs]
        legs = ci.matrix_legs(ctx.pipeline, decisions, ctx.crates, "")
        shards = [leg for leg in legs if leg["jobs"] == "scan"]
        self.assertEqual([leg["name"] for leg in shards], [f"scan {at}/4" for at in range(1, 5)])
        self.assertEqual([leg["shard"] for leg in shards], [f"{at}/4" for at in range(1, 5)])
        self.assertTrue(all("scan" not in leg["jobs"].split() for leg in legs if not leg["shard"]))
        scan = next(job for job in ctx.pipeline.jobs if job.name == "scan")
        self.assertTrue(all({key for key in leg if key.startswith("needs_")} == {f"needs_{scan.toolchain}"} for leg in shards))
        mine = [decision for decision in decisions if decision.job.name == "scan"]
        with tempfile.TemporaryDirectory() as folder:
            runner = ci.Runner(Path(folder), {}, ctx.crates)
            for leg in shards:
                cut, refused = ci.take_shard(ctx.pipeline, mine, leg["shard"], ctx.crates, "")
                self.assertEqual(refused, [])
                with patch.object(runner, "execute", side_effect=lambda _, log: log.touch() or 0) as execute:
                    self.assertEqual(runner.run(cut[0]).state, "pass")
                    self.assertEqual(execute.call_args.args[0], ["scan", "--shard", leg["shard"]])
        for invalid in ("0/4", "5/4", "1/3", "1/4/extra"):
            _, refused = ci.take_shard(ctx.pipeline, mine, invalid, ctx.crates, "")
            self.assertEqual([outcome.state for outcome in refused], ["fail"])

    def test_files_jobs_cannot_shard_or_warm_and_unsharded_crates_cannot_warm(self):
        with self.assertRaises(SystemExit):
            ci.load_pipeline(PIPELINE.replace('command = ["scan"]\n', 'command = ["scan"]\nshards = 2\n'))
        with self.assertRaises(SystemExit):
            ci.load_pipeline(PIPELINE.replace('command = ["scan", "{files}"]\n', 'command = ["scan", "{files}"]\nshards = 2\n'))
        with self.assertRaises(SystemExit):
            ci.load_pipeline(PIPELINE.replace('kind = "crates"\ntoolchain = "rust"\ncommand = ["cargo", "test"', 'kind = "crates"\ntoolchain = "rust"\nwarm = ["cargo"]\ncommand = ["cargo", "test"'))
        with self.assertRaises(SystemExit):
            ci.load_pipeline(PIPELINE.replace('command = ["scan", "{files}"]\n', 'command = ["scan", "{files}"]\nwarm = ["cargo"]\n'))
        warmed = ci.load_pipeline(PIPELINE.replace('command = ["scan"]\n', 'command = ["scan"]\nwarm = ["cargo"]\n'))
        self.assertEqual(next(job for job in warmed.jobs if job.name == "scan").warm, ("cargo",))


class RestoredTarget(unittest.TestCase):
    def test_warming_builds_shared_dependencies_and_each_roots_private_test_dependencies(self):
        def package(name, tests=True):
            return {"name": name, "id": name, "targets": [{"test": tests}]}

        def node(name, normal=(), dev=()):
            deps = [{"pkg": dep, "dep_kinds": [{"kind": kind}]}
                    for kind, packages in ((None, normal), ("dev", dev)) for dep in packages]
            return {"id": name, "deps": deps}

        packages = [package("app"), package("core"), package("small"), package("disabled", False), package("other")]
        nodes = [node("app", ["core", "small"]), node("core", ["serde"], ["proptest"]),
                 node("small", ["serde"]), node("disabled", ["app", "proptest"]),
                 node("other", ["app", "proptest"]), node("serde"), node("proptest")]
        meta = {"packages": packages, "workspace_members": [p["id"] for p in packages], "resolve": {"nodes": nodes}}
        self.assertEqual(ci.warm_packages(meta, {"app", "core", "small", "disabled"}), ["app", "core"])
        self.assertEqual(ci.warm_packages(meta, {"app", "small"}), ["app"])
        self.assertEqual(ci.warm_packages(meta, {"disabled"}), ["disabled"])

    TRACKED = ["crates/a/src/lib.rs", "crates/a/src/x.rs", "crates/b/src/lib.rs", "Cargo.lock"]

    def test_a_changed_path_and_every_folder_above_it_are_newer(self):
        self.assertEqual(ci.newer_paths([("M", "crates/a/src/x.rs"), ("M", "Cargo.lock")], self.TRACKED),
                         {"crates", "crates/a", "crates/a/src", "crates/a/src/x.rs", "Cargo.lock"})

    def test_a_file_added_or_removed_makes_its_whole_crate_newer(self):
        for status in ("A", "D"):
            newer = ci.newer_paths([(status, "crates/a/src/native.rs")], self.TRACKED)
            self.assertLessEqual({"crates/a/src/lib.rs", "crates/a/src/x.rs", "crates/a/src/native.rs"}, newer, status)
            self.assertNotIn("crates/b/src/lib.rs", newer, status)

    def test_pruning_keeps_the_units_the_build_used_and_no_executables(self):
        import tempfile
        used, unused, script, ran, test = "0123456789abcdef", "fedcba9876543210", "1111222233334444", "5555666677778888", "9999aaaabbbbcccc"
        binary, dylib, copy = "aaaabbbbccccdddd", "eeeeffff00001111", "2222333344445555"
        with tempfile.TemporaryDirectory() as folder:
            profile = Path(folder)
            for path in (f"build/a/{used}/out/liba-{used}.rlib", f"build/a/{used}/fingerprint/lib-a", f"build/a/{unused}/out/liba-{unused}.rlib",
                         f"build/a/{script}/out/build_script_build.exe", f"build/a/{script}/out/build_script_build.pdb",
                         f"build/a/{script}/out/build_script_build", f"build/a/{ran}/out/generated", f"build/dy/{dylib}/out/libdy.so",
                         f"build/a/{test}/out/a-{test}", f"build/a/{binary}/out/a", ".cargo-lock", "examples/demo", "examples/demo.exe", "examples/demo.pdb",
                         f"build/a/{ran}/run/output", f"build/a/{ran}/out/generated.exe", f"build/a/{test}/out/a-{test}.exe", f"build/a/{test}/out/a-{test}.pdb",
                         f"build/a/{binary}/out/a.exe", f"build/a/{binary}/fingerprint/bin-a", f"build/a/{copy}/out/a.exe", f"build/dy/{dylib}/out/dy.dll",
                         f"build/gone/{unused}/out/libgone-{unused}.rlib", f"build/old-{used}/out/x", f"deps/liba-{used}.rlib", f".fingerprint/a-{used}/lib-a"):
                Path(profile, path).parent.mkdir(parents=True, exist_ok=True)
                Path(profile, path).write_text("x", encoding="utf-8")
            for unit, uplifted in ((f"build/a/{used}/out/liba-{used}.rlib", "liba.rlib"), (f"build/a/{binary}/out/a.exe", "a.exe"), (f"build/a/{binary}/out/a", "a"),
                                   (f"build/dy/{dylib}/out/dy.dll", "dy.dll")):
                os.link(profile / unit, profile / uplifted)
            messages = "\n".join([
                ci.json.dumps({"reason": "compiler-artifact", "filenames": [str(profile / "liba.rlib")]}),
                ci.json.dumps({"reason": "compiler-artifact", "filenames": [str(profile / f"build/a/{script}/out/build_script_build.exe")]}),
                ci.json.dumps({"reason": "build-script-executed", "out_dir": str(profile / f"build/a/{ran}/out")}),
                ci.json.dumps({"reason": "compiler-artifact", "filenames": [str(profile / f"build/a/{test}/out/a-{test}.exe")]}),
                ci.json.dumps({"reason": "compiler-artifact", "filenames": [str(profile / "a.exe"), str(profile / "a.pdb")]}),
                ci.json.dumps({"reason": "compiler-artifact", "filenames": [str(profile / "dy.dll")]}),
                "not json"])
            live = ci.live_units(messages)
            self.assertEqual(live, {used, script, ran, test, binary, dylib}, "a copy Cargo hard-linked up names the unit it came from")
            ci.prune(profile, live)
            left = sorted(path.relative_to(profile).as_posix() for path in profile.rglob("*") if path.is_file())
            packages = sorted(path.name for path in profile.iterdir()), sorted(path.name for path in (profile / "build").iterdir())
        self.assertEqual(left, sorted([
            f"build/a/{used}/out/liba-{used}.rlib", f"build/a/{used}/fingerprint/lib-a", f"build/a/{script}/out/build_script_build.exe",
            f"build/a/{script}/out/build_script_build", f"build/a/{ran}/out/generated", f"build/dy/{dylib}/out/libdy.so", ".cargo-lock",
            f"build/a/{script}/out/build_script_build.pdb", f"build/a/{ran}/run/output", f"build/a/{ran}/out/generated.exe",
            f"build/a/{binary}/fingerprint/bin-a", f"build/dy/{dylib}/out/dy.dll", "liba.rlib", "dy.dll"]))
        self.assertEqual(packages, ([".cargo-lock", "build", "dy.dll", "examples", "liba.rlib"], ["a", "dy"]), "the folders of Cargo before 1.97 and emptied packages go")

    def test_a_changed_job_definition_warms_again_though_no_rust_input_changed(self):
        import tempfile
        original = ci.PIPELINE
        head = ci.git("rev-parse", "HEAD").strip()
        committed = ci.git("show", "HEAD:tools/ci.toml")
        with tempfile.TemporaryDirectory() as folder:
            def saved(text):
                pipeline, output = Path(folder, "ci.toml"), Path(folder, "output")
                pipeline.write_text(text, encoding="utf-8")
                output.write_text("", encoding="utf-8")
                ci.PIPELINE = pipeline
                ci.warm("group-rust", Path(folder, "target"), output)
                return output.read_text(encoding="utf-8").strip()
            try:
                Path(folder, "target").mkdir()
                Path(folder, "target", ci.BUILT_FROM).write_text(head + "\n", encoding="utf-8")
                self.assertEqual(saved(committed), "save=false")
                changed = re.sub(r"^warm = \[.*\]$", lambda _: "warm = " + ci.json.dumps([sys.executable, "-c", "pass"]), committed, flags=re.M)
                self.assertNotEqual(changed, committed)
                self.assertEqual(saved(changed), "save=true")
            finally:
                ci.PIPELINE = original

    def test_only_a_build_that_succeeded_names_the_commit(self):
        import tempfile
        original = ci.PIPELINE
        with tempfile.TemporaryDirectory() as folder:
            def run(code):
                pipeline = Path(folder, "ci.toml")
                pipeline.write_text(PIPELINE.replace('command = ["cargo", "test", "{packages}"]\n',
                                                     'command = ["cargo", "test", "{packages}"]\nshards = 2\nwarm = '
                                                     + ci.json.dumps([sys.executable, "-c", f"import sys; sys.exit({code})"]) + "\n"), encoding="utf-8")
                ci.PIPELINE = pipeline
                output = Path(folder, f"output-{code}")
                ci.warm("test", Path(folder, "target"), github_output=output)
                return Path(folder, "target", ci.BUILT_FROM), output.read_text(encoding="utf-8")
            try:
                Path(folder, "target", "debug").mkdir(parents=True)
                named, output = run(1)
                self.assertFalse(named.exists())
                self.assertEqual(output, "save=false\n")
                named, output = run(0)
                self.assertEqual(named.read_text(encoding="utf-8").strip(), ci.git("rev-parse", "HEAD").strip())
                self.assertEqual(output, "save=true\n")
            finally:
                ci.PIPELINE = original

    def test_a_groups_cache_holds_every_build_its_jobs_warm_and_none_when_one_fails(self):
        stale = "fedcba9876543210"
        original = ci.PIPELINE
        with tempfile.TemporaryDirectory() as folder:
            def build(unit, code=0):
                message = ci.json.dumps({"reason": "compiler-artifact", "filenames": [f"t/debug/build/{unit}/{unit * 16}/out/lib{unit}-{unit * 16}.rlib"]})
                return ci.json.dumps([sys.executable, "-c", f"import sys; print({message!r}); sys.exit({code})"])

            def run(second):
                pipeline = Path(folder, "ci.toml")
                pipeline.write_text(PIPELINE.replace('command = ["scan"]\n', f'command = ["scan"]\nwarm = {build("a")}\n')
                                    .replace('command = ["slow"]\n', f'command = ["slow"]\nwarm = {second}\n'), encoding="utf-8")
                ci.PIPELINE = pipeline
                output = Path(folder, "output")
                output.write_text("", encoding="utf-8")
                ci.warm("group-all", Path(folder, "target"), github_output=output)
                return output.read_text(encoding="utf-8")

            try:
                units = Path(folder, "target", "debug", "build")
                for package, unit in (("a", "a" * 16), ("b", "b" * 16), ("c", stale)):
                    Path(units, package, unit).mkdir(parents=True)
                self.assertEqual(run(build("b", code=1)), "save=false\n")
                self.assertEqual(len(list(units.iterdir())), 3)
                self.assertEqual(run(build("b")), "save=true\n")
                self.assertEqual(sorted(path.relative_to(units).as_posix() for path in units.glob("*/*")), [f"a/{'a' * 16}", f"b/{'b' * 16}"])
            finally:
                ci.PIPELINE = original



class Local(unittest.TestCase):
    def test_local_builds_take_a_slot_including_cargo_after_a_wrapper(self):
        for prefix in ([], ["python", "tools/check-clippy.py", "--"]):
            command = [*prefix, "cargo", "clippy", "-p", "test-support"]
            with patch.dict(ci.os.environ, {}, clear=True):
                self.assertEqual(ci.scheduled_command(command),
                                 [*prefix, sys.executable, str(ROOT / "tools/cargo.py"), "--local", *command[len(prefix) + 1:]])
            with patch.dict(ci.os.environ, {"GITHUB_ACTIONS": "true"}):
                self.assertEqual(ci.scheduled_command(command), command)

    def test_every_job_that_compiles_or_tests_is_left_to_ci(self):
        ctx = context([])
        ctx.pipeline = ci.load_pipeline((ROOT / "tools" / "ci.toml").read_text(encoding="utf-8"))
        sent = []
        originals = ci.plan, ci.run_all, ci.report
        ci.plan = lambda tier, base: (ctx, {}, [ci.Decision(job, "run") for job in ctx.pipeline.jobs], "HEAD")
        ci.run_all = lambda runner, decisions: sent.extend(decisions) or []
        ci.report = lambda outcomes, label: 0
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                ci.check(argparse.Namespace(base="HEAD"))
        finally:
            ci.plan, ci.run_all, ci.report = originals
        runs_here = [decision.job for decision in sent]
        self.assertTrue(runs_here)
        self.assertFalse([job.name for job in runs_here if job.kind == "crates" or re.search(r"(^|-)tests?$", job.name)], [job.name for job in runs_here])
        compiles = [job.name for job in runs_here if "cargo" in job.command]
        self.assertEqual(compiles, [])

    def test_write_snapshot_records_tree_and_diff_and_runner_passes_env(self):
        ctx = context(["src/a.rs"])
        ctx.tracked = {"src/a.rs", "src/b.rs"}
        ctx.untracked = {"new.rs"}
        ctx.diff_no_renames = {"src/a.rs"}
        job = next(j for j in ctx.pipeline.jobs if j.name == "scan")
        with tempfile.TemporaryDirectory() as folder:
            snap = ci.write_snapshot(Path(folder), ctx, {"base": "abc"}, [ci.Decision(job, "run")], "abc")
            self.assertIsNotNone(snap)
            data = ci.json.loads(snap.read_text(encoding="utf-8"))
            self.assertEqual(data["tracked"], ["src/a.rs", "src/b.rs"])
            self.assertEqual(data["untracked"], ["new.rs"])
            self.assertEqual(data["changed_no_renames"], ["src/a.rs"])
            self.assertEqual(data["ratchet_base"], "abc")
            runner = ci.Runner(Path(folder), {}, {}, local=True, snapshot=snap)
            seen = {}
            def fake_run(cmd, **kwargs):
                seen["env"] = kwargs["env"]
                return subprocess.CompletedProcess(cmd, 0)
            with patch.object(ci.subprocess, "run", side_effect=fake_run):
                self.assertEqual(runner.execute(["echo"], Path(folder) / "out.log"), 0)
            self.assertEqual(seen["env"][ci.check_support.SNAPSHOT_ENV], str(snap))


class Pipeline(unittest.TestCase):
    def test_the_pipeline_loads_and_runs_every_repo_check(self):
        pipeline = ci.load_pipeline((ROOT / "tools" / "ci.toml").read_text(encoding="utf-8"))
        commands = " ".join(part for job in pipeline.jobs for part in job.command)
        scripts = sorted(path.name for path in (ROOT / "tools").glob("check-*.py"))
        self.assertTrue(scripts)
        self.assertEqual([script for script in scripts if f"tools/{script}" not in commands], [])

    def test_visual_source_and_registry_changes_run_the_visual_checks(self):
        spec = importlib.util.spec_from_file_location("check_widget_literals", ROOT / "tools" / "check-widget-literals.py")
        wl = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(wl)
        pipeline = ci.load_pipeline((ROOT / "tools" / "ci.toml").read_text(encoding="utf-8"))
        definitions = {job.name: job.definition for job in pipeline.jobs}
        for path in [*wl.LEGACY_CHROME, *(f"crates/{name}/src/new_panel.rs" for name in wl.visual_crates(ROOT)), "Cargo.toml"]:
            with self.subTest(path=path):
                ctx = context([path], tree={path})
                ctx.pipeline, ctx.definitions, ctx.frame = pipeline, definitions, pipeline.frame
                self.assertEqual(decide("widget-literals", ctx).state, "run")
                self.assertEqual(decide("visual-drawing", ctx).state, "run")
                if path == "Cargo.toml":
                    self.assertEqual(decide("build-dependencies", ctx).state, "run")

    def test_linux_builds_tests_and_lints_the_shell_and_never_the_windows_recording_crates(self):
        pipeline = ci.load_pipeline((ROOT / "tools" / "ci.toml").read_text(encoding="utf-8"))
        workspace = ci.crates_from_manifests(ROOT)
        linux = pipeline.platforms["linux"]
        planned = ci.platform_crates(workspace, linux)
        self.assertEqual(sorted({name for name in workspace if ci.matcher(linux["roots"])(name)} - planned), [],
                         "every crate the Linux roots name is planned there")
        windows = {"inputshim", "recorder", "recorder-app", "recorder-derived", "recorder-metrics", "recorder-movement-oracle",
                   "recorder-oracle", "recorder-platform", "recorder-replay", "recorder-sizes", "recorder-test-support",
                   "engine-decisions", "engine-dlc", "engine-focus","engine-governance-tests", "engine-map-air", "engine-mutations", "engine-raid-inputs", "engine-visibility"}
        windows |= {name for name in workspace if name.startswith(("collector", "recorder-oracle-"))}
        self.assertEqual(sorted(windows - set(workspace)), [], "the Windows crates named are workspace crates")
        self.assertEqual(sorted(windows & planned), [])
        jobs = [job for job in pipeline.jobs if job.platform == "linux"]
        definitions = {job.name: job.definition for job in pipeline.jobs}
        for path, expected in (("crates/app-shell/src/instance.rs", ["app-shell"]), ("crates/recorder-app/src/main.rs", None)):
            ctx = ci.Context({path}, {path}, workspace, pipeline, definitions, pipeline.frame)
            for job in jobs:
                with self.subTest(path=path, job=job.name):
                    decision = ci.decide(job, ctx, "check")
                    self.assertEqual(decision.crates if decision.state == "run" else None, expected)
        self.assertEqual(sorted(job.name for job in jobs if "clippy" in job.command), ["rust-linux-clippy"])
        xvfb = next(part for job in jobs if "xvfb-run" in job.command for part in job.command if part.startswith("--server-args="))
        self.assertIn("-noreset", xvfb.split(), "the virtual display outlives its last window, so a window opening as another closes is not refused mid-reset")

    def test_the_cache_workflow_warms_every_rust_legs_cache_and_restores_what_ci_restores(self):
        pipeline = ci.load_pipeline((ROOT / "tools" / "ci.toml").read_text(encoding="utf-8"))
        cache = yaml.safe_load((ROOT / ".github" / "workflows" / "rust-cache.yml").read_text(encoding="utf-8"))
        ci_workflow = yaml.safe_load((ROOT / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8"))
        warm = cache["jobs"]["warm"]
        self.assertEqual(sorted(warm["strategy"]["matrix"]["cache"]), ci.caches(pipeline))
        builds = [job for job in pipeline.jobs if job.toolchain == "rust"]
        self.assertEqual([job.name for job in builds if not job.warm], [])
        labels = lambda text: re.search(r"fromJSON\('(\{.*?\})'\)\[matrix\.(?:group|cache)\](?: \|\| '([\w.-]+)')?", text).groups()
        legs, legs_default = labels(ci_workflow["jobs"]["run"]["runs-on"])
        warms, warms_default = labels(warm["runs-on"])
        legs, warms = ci.json.loads(legs), ci.json.loads(warms)
        for job in builds:
            with self.subTest(cache=ci.leg_cache(job)):
                self.assertEqual(warms.get(ci.leg_cache(job), warms_default), legs.get(job.group, legs_default),
                                 "a cache is warmed on the runner its legs restore it on")
        steps = [step["with"] for step in [*warm["steps"], *ci_workflow["jobs"]["run"]["steps"]] if str(step.get("uses", "")).startswith("actions/cache/")]
        self.assertEqual(len(steps), 3)
        self.assertEqual(len({step["path"] for step in steps}), 1)
        self.assertEqual(len({step["key"] for step in steps}), 1)
        self.assertIn("matrix.cache", steps[0]["key"])
        self.assertEqual(len({step["restore-keys"] for step in steps if "restore-keys" in step}), 1)

    def test_an_unknown_tier_is_refused(self):
        with self.assertRaises(SystemExit):
            ci.load_pipeline(re.sub(r'(name = "scan"\ngroup = "all"\ntier = )"check"', r'\1"weekly"', PIPELINE))

    def test_the_test_jobs_list_their_binaries_as_they_build_them_without_running_any(self):
        pipeline = ci.load_pipeline((ROOT / "tools" / "ci.toml").read_text(encoding="utf-8"))
        for name in ci.SHADER_COMPILER_JOB.values():
            job = next(job for job in pipeline.jobs if job.name == name)
            with self.subTest(job=name):
                self.assertEqual(ci.nextest_list_command(ci.expand(job.command, {"packages": ["-p", "viewer"]})),
                                 ["cargo", "nextest", "list", "--profile", "hosted", "-p", "viewer",
                                  "--list-type", "binaries-only", "--message-format", "json"])

    def test_stage_shader_compiler_places_cached_dlls_in_each_folder(self):
        import tempfile
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            cache = root / "target" / "shader-compiler"
            cache.mkdir(parents=True)
            for name in ci.SHADER_COMPILER:
                (cache / name).write_bytes(name.encode("ascii"))
            log = root / "stage.log"
            import hashlib
            pinned = ci.LINUX_SHADER_COMPILER[:3] + (hashlib.sha256(b"libdxcompiler.so").hexdigest(),)
            units = [root / "target" / "debug" / "build" / crate / "0123" / "out" for crate in ("viewer", "dashboard-base")]
            (units[0] / ci.SHADER_COMPILER[0]).parent.mkdir(parents=True)
            (units[0] / ci.SHADER_COMPILER[0]).write_bytes(b"stale")
            with patch.object(ci, "LINUX_SHADER_COMPILER", pinned):
                code = ci.stage_shader_compiler(units, log, root=root, env={})
            self.assertEqual(code, 0)
            for unit in units:
                for name in ci.SHADER_COMPILER:
                    self.assertEqual((unit / name).read_bytes(), name.encode("ascii"))

    def test_a_cached_linux_compiler_is_staged_only_with_the_pinned_digest(self):
        import hashlib
        import tempfile
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            cache = root / "target" / "shader-compiler"
            cache.mkdir(parents=True)
            unit = root / "target" / "debug" / "build" / "viewer" / "0123" / "out"
            pinned = ci.LINUX_SHADER_COMPILER[:3] + (hashlib.sha256(b"pinned library").hexdigest(),)
            for cached, installed, code in [(b"pinned library", 0, 0), (b"another library", 1, 1)]:
                (cache / "libdxcompiler.so").write_bytes(cached)
                (unit / "libdxcompiler.so").unlink(missing_ok=True)
                with patch.object(sys, "platform", "linux"), patch.object(ci, "SHADER_COMPILER", ("libdxcompiler.so",)), \
                        patch.object(ci, "LINUX_SHADER_COMPILER", pinned), \
                        patch.object(ci, "install_linux_shader_compiler", return_value=installed) as install:
                    self.assertEqual(ci.stage_shader_compiler([unit], root / "stage.log", root=root, env={}), code)
                self.assertEqual(install.called, code != 0, cached)
                self.assertEqual((unit / "libdxcompiler.so").exists(), code == 0, cached)
            self.assertIn(b"SHA256", (root / "stage.log").read_bytes())

    def test_the_linux_compiler_is_the_pinned_archives_library_or_nothing(self):
        import hashlib
        import tarfile
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            archive = root / "dxc.tar.gz"
            with tarfile.open(archive, "w:gz") as tar:
                body = b"shared object"
                info = tarfile.TarInfo("dxc/lib/libdxcompiler.so")
                info.size = len(body)
                tar.addfile(info, io.BytesIO(body))
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            url = archive.as_uri()
            out = io.BytesIO()
            self.assertEqual(ci.install_linux_shader_compiler(root / "bad", out, (url, "0" * 64, "dxc/lib/libdxcompiler.so")), 1)
            self.assertIn(b"SHA256 mismatch", out.getvalue())
            self.assertFalse((root / "bad" / "libdxcompiler.so").exists())
            self.assertEqual(ci.install_linux_shader_compiler(root / "missing", out, (url, digest, "dxc/lib/other.so")), 1)
            self.assertEqual(ci.install_linux_shader_compiler(root / "cache", out, (url, digest, "dxc/lib/libdxcompiler.so")), 0)
            self.assertEqual((root / "cache" / "libdxcompiler.so").read_bytes(), b"shared object")

    def test_windows_sets_dxc_dir_env_for_shards_that_load_it_without_listing(self):
        workspace = crates(**{"shader-pipeline": [], "renderer": ["shader-pipeline"], "consumer": ["fixture"], "other": []})
        workspace["fixture"] = ci.Crate("fixture", "crates/fixture", frozenset({"renderer"}), frozenset())
        pipeline = ci.load_pipeline(PIPELINE.replace('name = "test"', 'name = "rust-test"'))
        job = next(job for job in pipeline.jobs if job.name == "rust-test")
        with tempfile.TemporaryDirectory() as folder, patch.object(ci.sys, "platform", "win32"):
            runner = ci.Runner(Path(folder), {}, workspace)
            seen = []
            def ran(command, log, extra_env=None):
                Path(log).touch()
                seen.append((command, extra_env))
                return 0

            with patch.object(ci, "fetch_shader_compiler", return_value=0) as fetch, patch.object(runner, "execute", side_effect=ran):
                for shard, expects_dxc in [(["shader-pipeline"], True), (["other", "fixture"], True), (["consumer"], False)]:
                    with self.subTest(shard=shard):
                        fetch.reset_mock()
                        seen.clear()
                        self.assertEqual(runner.run(ci.Decision(job, "run", crates=shard)).state, "pass")
                        self.assertEqual(len(seen), 1, "runs nextest once without a binaries-only listing pass")
                        self.assertEqual(fetch.called, expects_dxc)
                        if expects_dxc:
                            self.assertIn(ci.SHADER_COMPILER_ENV, seen[0][1])
                        else:
                            self.assertIsNone(seen[0][1])

    def test_windows_and_linux_cover_every_workspace_crate_without_duplicating_portable_ones(self):
        pipeline = ci.load_pipeline((ROOT / "tools" / "ci.toml").read_text(encoding="utf-8"))
        workspace = ci.crates_from_manifests(ROOT)
        os_specific = ci.os_specific_crates(ROOT, workspace)
        linux = ci.platform_crates(workspace, pipeline.platforms["linux"], pipeline.platforms, os_specific)
        windows = ci.platform_crates(workspace, pipeline.platforms["windows"], pipeline.platforms, os_specific)
        self.assertEqual(linux | windows, set(workspace), "every workspace crate is covered by Linux or Windows")
        self.assertEqual(linux & windows, linux & os_specific, "only OS-conditional Linux crates run on both platforms")
        self.assertGreater(len(linux - windows), 100, "pure OS-agnostic Linux crates are not duplicated on Windows")
        self.assertIn("app-shell", linux & windows)
        self.assertIn("platform", linux & windows)
        self.assertIn("collector-capture", windows - linux)

    def test_matrix_legs_sets_needs_nextest_only_for_nextest_jobs(self):
        pipeline = ci.load_pipeline((ROOT / "tools" / "ci.toml").read_text(encoding="utf-8"))
        decisions = [ci.Decision(job, "run", crates=["app-shell"]) if job.kind == "crates" else ci.Decision(job, "run")
                     for job in pipeline.jobs]
        workspace = ci.crates_from_manifests(ROOT)
        legs = ci.matrix_legs(pipeline, decisions, workspace, ci.committed_weights())
        for leg in legs:
            jobs = leg["jobs"].split()
            wants = any(name in ("rust-test", "rust-linux") for name in jobs)
            self.assertEqual(bool(leg.get("needs_nextest")), wants, leg["name"])

    def test_checks_share_their_platforms_lint_runner_only_when_both_are_needed(self):
        pipeline = ci.load_pipeline(ci.PIPELINE.read_text(encoding="utf-8"))
        workspace = crates(**{"app-shell": []})
        for group, check, lint in [("linux", "docs", "rust-linux-clippy"), ("windows", "tool-tests", "rust-clippy")]:
            with self.subTest(group=group):
                checks = [ci.Decision(job, "run") for job in pipeline.jobs if job.name == check]
                linting = [ci.Decision(job, "run", crates=["app-shell"]) for job in pipeline.jobs if job.name == lint]
                alone, = ci.matrix_legs(pipeline, checks, workspace, "")
                self.assertEqual(alone["group"], group)
                self.assertNotIn("needs_rust", alone)
                shared, = ci.matrix_legs(pipeline, checks + linting, workspace, "")
                self.assertEqual(sorted(shared["jobs"].split()), sorted([check, lint]))
                self.assertTrue(shared["needs_rust"] and shared["needs_python"])
                self.assertEqual(shared["cache"], lint)
                cut, refused = ci.take_shard(pipeline, checks + linting, shared["shard"], workspace, "")
                self.assertFalse(refused)
                self.assertEqual([d.job.name for d in cut], [check, lint])


if __name__ == "__main__":
    unittest.main()
