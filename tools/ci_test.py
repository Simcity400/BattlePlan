"""Tests for tools/ci.py: python tools/ci_test.py"""

import argparse
import contextlib
import hashlib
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
runs-on = "ubuntu-24.04"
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
command = ["cargo", "nextest", "run", "{packages}"]
"""


TESTS = 'command = ["cargo", "nextest", "run", "{packages}"]\n'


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
    def test_a_lint_job_takes_the_changed_crates_only_and_the_workspace_on_a_run_of_everything(self):
        ctx = context(["crates/core/src/lib.rs"])
        self.assertEqual(decide("clippy", ctx).arguments, ["-p", "core"])
        self.assertEqual(decide("clippy", ctx, tier="main").arguments, ["-p", "core"])
        ctx.everything = True
        self.assertEqual(decide("clippy", ctx, tier="main").arguments, ["--workspace"])

    def test_a_test_job_takes_each_fixed_selection_a_change_reaches_whole(self):
        workspace = dict(crates(core=[], mid=["core"], top=["mid"], other=[]),
                         probe=ci.Crate("probe", "crates/probe", frozenset({"top"}), frozenset()),
                         plain=ci.Crate("plain", "crates/plain", frozenset({"core"}), frozenset({"core"}), tests=False))
        everything = ["-p", "core", "-p", "mid", "-p", "other", "-p", "probe", "-p", "top"]
        for path in ("crates/core/src/lib.rs", "crates/other/src/lib.rs", "crates/top/src/lib.rs"):
            for tier in ("check", "main"):
                decision = decide("test", context([path], workspace=workspace), tier=tier)
                self.assertEqual((decision.arguments, decision.detail), (everything, "5 crates"), (path, tier))
        self.assertEqual(decide("test", context(["crates/plain/src/lib.rs"], workspace=workspace)).state, "skipped",
                         "a crate without tests that no test builds on runs nothing")
        self.assertEqual(decide("test", context(["docs/x.md"], workspace=workspace), tier="main").state, "skipped")
        alone = ci.load_pipeline(PIPELINE.replace(TESTS, TESTS + 'shards = 1\npartition = { package = "top", count = 2 }\n'))
        job = next(job for job in alone.jobs if job.name == "test")
        rest = ["-p", "core", "-p", "mid", "-p", "other", "-p", "probe"]
        for path, expected in (("crates/core/src/lib.rs", everything), ("crates/top/src/lib.rs", everything),
                               ("crates/other/src/lib.rs", rest), ("crates/probe/src/lib.rs", rest)):
            ctx = context([path], workspace=workspace)
            ctx.pipeline, ctx.definitions = alone, {job.name: job.definition for job in alone.jobs}
            self.assertEqual(ci.decide(job, ctx, "check").arguments, expected, path)
        self.assertEqual(ci.test_shapes(job, workspace, set(workspace)), [["top"], ["core", "mid", "other", "probe"]])

    def test_a_widening_file_runs_every_test(self):
        pipeline = PIPELINE.replace(TESTS, TESTS + 'widen = [".config/nextest.toml"]\n')
        ctx = context([".config/nextest.toml"])
        ctx.pipeline = ci.load_pipeline(pipeline)
        ctx.definitions = {job.name: job.definition for job in ctx.pipeline.jobs}
        job = next(job for job in ctx.pipeline.jobs if job.name == "test")
        decision = ci.decide(job, ctx, "check")
        self.assertEqual((decision.arguments, decision.detail), (["-p", "core", "-p", "mid", "-p", "other", "-p", "top"], "4 crates (workspace-wide)"))

    def test_the_linux_setup_script_alone_runs_the_linux_job_that_uses_it(self):
        ctx = context(["tools/linux-setup.sh"], tree={"tools/linux-setup.sh", "crates/platform/src/lib.rs"}, workspace=crates(platform=[]))
        ctx.pipeline = ci.load_pipeline((ROOT / "tools" / "ci.toml").read_text(encoding="utf-8"))
        ctx.definitions = {job.name: job.definition for job in ctx.pipeline.jobs}
        ctx.frame = ctx.pipeline.frame
        self.assertEqual(decide("rust-linux", ctx).state, "run")

    def test_a_platform_job_takes_only_the_crates_whose_tests_build_there(self):
        pipeline = ci.load_pipeline(PIPELINE.replace(TESTS, TESTS + 'platform = "elsewhere"\n')
                                    + '[platform.elsewhere]\nroots = ["t*", "other"]\nexclude = ["host"]\n')
        workspace = crates(core=[], mid=["core"], top=["mid"], other=[], host=["core"], shell=["host"])
        workspace["tested"] = ci.Crate("tested", "crates/tested", frozenset({"core", "host"}), frozenset({"core"}))
        self.assertEqual(ci.platform_crates(workspace, pipeline.platforms["elsewhere"]), {"core", "mid", "top", "other"})
        ctx = context(["crates/core/src/lib.rs"], workspace=workspace)
        ctx.pipeline, ctx.definitions = pipeline, {job.name: job.definition for job in pipeline.jobs}
        job = next(job for job in pipeline.jobs if job.name == "test")
        self.assertEqual(ci.decide(job, ctx, "check").arguments, ["-p", "core", "-p", "mid", "-p", "other", "-p", "top"])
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
        pipeline = ci.load_pipeline(PIPELINE.replace(TESTS, TESTS + 'platform = "elsewhere"\n') + platform)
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
        manifests.update({f"crates/{name}/src/lib.rs": "" for name in ("core", "host", "shell", "tool", "plain")})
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
                             ["-p", "core", "-p", "host", "-p", "plain", "-p", "shell", "-p", "tool"], "and still plans its users on no platform")
            for target in ('cfg(target_arch = "x86_64")', "x86_64-pc-windows-msvc", "cfg(windows"):
                with self.subTest(target=target):
                    Path(folder, "crates/tool/Cargo.toml").write_text(f'[package]\nname = "tool"\n[target.\'{target}\'.dependencies]\nhost = {{ path = "../host" }}\n', encoding="utf-8")
                    with self.assertRaisesRegex(SystemExit, r"tool.*" + re.escape(target)):
                        ci.platform_crates(ci.crates_from_manifests(folder), pipeline.platforms["elsewhere"])
        with self.assertRaisesRegex(SystemExit, "cfg"):
            ci.load_pipeline(PIPELINE + platform.replace("'target_os = \"linux\"'", "'target_os = linux'"))

    def test_a_declared_run_reaches_the_tests_that_start_its_binary_only_where_its_cfg_holds(self):
        app = '[package]\nname = "app-shell"\n'
        manifests = {
            "Cargo.toml": '[workspace]\nmembers = ["crates/*"]\n',
            "crates/recorder/Cargo.toml": '[package]\nname = "recorder"\n',
            "crates/recorder/src/lib.rs": "",
            "crates/recorder-app/Cargo.toml": '[package]\nname = "recorder-app"\n[dependencies]\nrecorder = { path = "../recorder" }\n',
            "crates/recorder-app/src/main.rs": "",
            "crates/app-shell/Cargo.toml": app + '[package.metadata.battleplan.target.\'cfg(windows)\']\nruns = ["recorder-app"]\n',
            "crates/app-shell/src/lib.rs": "",
        }
        pipeline = ci.load_pipeline(PIPELINE.replace(TESTS, TESTS + 'shards = 1\npartition = { package = "app-shell", count = 2 }\n'))
        job = next(job for job in pipeline.jobs if job.name == "test")
        elsewhere = ci.load_pipeline(PIPELINE.replace(TESTS, TESTS + 'platform = "elsewhere"\n')
                                     + '[platform.elsewhere]\nroots = ["app-shell", "recorder"]\ncfg = [\'target_family = "unix"\', \'target_os = "linux"\']\n')
        with tempfile.TemporaryDirectory() as folder:
            for name, text in manifests.items():
                Path(folder, name).parent.mkdir(parents=True, exist_ok=True)
                Path(folder, name).write_text(text, encoding="utf-8")
            workspace = ci.crates_from_manifests(folder)
            self.assertEqual((workspace["app-shell"].deps, workspace["app-shell"].libraries), ({"recorder-app"}, set()),
                             "the app's tests start the recorder app; its library does not build on it")
            ctx = context(["crates/recorder/src/lib.rs"], workspace=workspace)
            ctx.pipeline, ctx.definitions = pipeline, {job.name: job.definition for job in pipeline.jobs}
            self.assertEqual(ci.decide(job, ctx, "check").arguments, ["-p", "app-shell", "-p", "recorder"], "a change in the recorder runs the app's tests")
            self.assertEqual(ci.platform_crates(workspace, elsewhere.platforms["elsewhere"]), {"app-shell", "recorder"},
                             "where the run's cfg does not hold, the app is planned without the recorder app")
            Path(folder, "crates/app-shell/Cargo.toml").write_text(app, encoding="utf-8")
            ctx.crates = ci.crates_from_manifests(folder)
            self.assertEqual(ci.decide(job, ctx, "check").arguments, ["-p", "recorder"], "without the declared run nothing ties them")
            Path(folder, "crates/app-shell/Cargo.toml").write_text(app + '[package.metadata.battleplan]\nruns = ["recorder-ap"]\n', encoding="utf-8")
            with self.assertRaisesRegex(SystemExit, "recorder-ap"):
                ci.crates_from_manifests(folder)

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
        lines = ci.failure_report(report)
        self.assertEqual(lines[0], "1 passed, 2 failed")
        timed = report.replace("<testsuites>", '<testsuites time="21.5">')
        self.assertEqual(ci.failure_report(timed)[0], "1 passed, 2 failed in 21.5s")
        timed = timed.replace('name="ready"', 'name="ready" time="20.3"').replace('name="ignored"', 'name="ignored" time="40"')
        self.assertIn("Slowest tests: dashboard-base ready (20.3s)", ci.failure_report(timed))
        self.assertIn("--- FAIL dashboard-base needs_tables", lines)
        self.assertIn("BATTLEPLAN_GAME_DIR", lines)
        self.assertIn("--- FAIL consumer::integration lost", lines)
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
        pipeline = PIPELINE.replace(TESTS, TESTS + 'widen = [".config/nextest.toml"]\n')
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
        workflow = yaml.safe_load((ROOT / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8"))
        for name, group in pipeline.groups.items():
            self.assertRegex(group.get("runs-on", ""), r"^(ubuntu|windows)-(latest|\d{2,4}(\.\d+)?)$", name)
        for phase in ci.PHASES:
            self.assertEqual(workflow["jobs"][phase]["runs-on"], "${{ matrix.runs_on }}", phase)
        decisions = [ci.Decision(job, "run", crates=["app-shell", "other"]) if job.kind == "crates" else ci.Decision(job, "run")
                     for job in pipeline.jobs]
        for leg in ci.matrix_legs(pipeline, decisions):
            self.assertEqual(leg["runs_on"], pipeline.groups[leg["group"]]["runs-on"], leg["name"])
        self.assertNotIn("matrix.os", str(workflow))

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

    def test_main_skips_only_files_a_pull_request_of_this_repository_passed_on_the_same_green_parent(self):
        workflow = yaml.safe_load((ROOT / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8"))
        steps = workflow["jobs"]["changes"]["steps"]
        tier = next(step["run"] for step in steps if step.get("id") == "tier")
        self.assertIn("--tested", next(step for step in steps if step.get("id") == "plan")["env"]["TESTED"])
        bash = shutil.which("bash")
        with tempfile.TemporaryDirectory() as folder:
            def git(*args):
                identity = ["-c", "user.name=ci", "-c", "user.email=ci@example.invalid", "-c", "commit.gpgsign=false"]
                return subprocess.run(["git", *identity, *args], cwd=folder, capture_output=True, text=True, check=True).stdout.strip()

            def commit(name):
                Path(folder, name).write_text(name, encoding="utf-8")
                git("add", name)
                git("commit", "--quiet", "--message", name)
                return git("rev-parse", "HEAD")

            def outputs(event, green="", passed="", pr_base=""):
                output = Path(folder, "output")
                output.write_text("", encoding="utf-8")
                gh = """gh() {
                  case "$2" in
                    *artifacts*) echo "$2" >> asked; echo 7 ;;
                    *actions/runs/7) [ "$PASSED" != broken ] && echo $PASSED ;;
                    *head_sha=*) case "$2" in *"head_sha=$GREEN&"*) echo 1 ;; *) echo 0 ;; esac ;;
                    *) echo 1 ;;
                  esac
                }
                """
                env = dict(ci.os.environ, EVENT=event, PR_BASE=pr_base, REPO="o/r", GREEN=green, PASSED=passed, GITHUB_OUTPUT=output.as_posix())
                subprocess.run([bash, "-eo", "pipefail", "-c", gh + tier], cwd=folder, env=env, check=True, capture_output=True)
                return dict(line.split("=", 1) for line in output.read_text(encoding="utf-8").splitlines())

            git("init", "--quiet", "--initial-branch", "main")
            older, parent = commit("older"), commit("parent")
            git("checkout", "--quiet", "-b", "change")
            change = commit("change")
            git("checkout", "--quiet", "--detach", parent)
            git("merge", "--quiet", "--no-ff", "--message", "merge", change)
            mark = outputs("pull_request", pr_base=parent)["mark"]
            self.assertEqual(mark, f"tested-{git('rev-parse', 'HEAD^{tree}')}-on-{parent}")
            git("checkout", "--quiet", "main")
            git("merge", "--quiet", "--squash", change)
            git("commit", "--quiet", "--message", "squashed")
            self.assertEqual(outputs("push", green=parent, passed="7")["tested"], "7")
            self.assertIn(f"name={mark}&", Path(folder, "asked").read_text(encoding="utf-8"), "main asks for the mark the pull request leaves")
            for name, found in (("the run did not pass", outputs("push", green=parent)), ("GitHub did not answer", outputs("push", green=parent, passed="broken")),
                                ("the parent is not green", outputs("push", green=older, passed="7")), ("nightly", outputs("schedule", green=parent, passed="7"))):
                self.assertNotIn("tested", found, name)
        lookup = tier[tier.index("actions/artifacts"):]
        for condition in (".head_repository_id == .repository_id", '.event == "pull_request"', '.conclusion == "success"', '.path == ".github/workflows/ci.yml"'):
            self.assertIn(condition, lookup)
        marked = workflow["jobs"]["check"]["steps"][2]
        self.assertEqual((marked["if"], marked["with"]["name"]), ("needs.changes.outputs.mark != ''", "${{ needs.changes.outputs.mark }}"),
                         "only a check that passed leaves the mark")


class Sharding(unittest.TestCase):
    WORKSPACE = crates(hub=[], mid=["hub"], app=["mid", "hub"], tool=["hub"], leaf=[], other=["leaf"])

    def sharded(self, changed, tier="check", everything=False):
        pipeline = PIPELINE.replace(TESTS, TESTS + 'shards = 1\npartition = { package = "app", count = 2 }\n')
        tree = {f"crates/{name}/src/lib.rs" for name in self.WORKSPACE}
        ctx = context(changed, tree=tree, workspace=self.WORKSPACE)
        ctx.pipeline = ci.load_pipeline(pipeline)
        ctx.definitions = {job.name: job.definition for job in ctx.pipeline.jobs}
        ctx.everything = everything
        return ctx, [ci.decide(job, ctx, tier) for job in ctx.pipeline.jobs]

    def test_the_partitioned_package_builds_alone_on_each_of_its_runners_and_the_rest_on_one(self):
        pipeline = ci.load_pipeline(ci.PIPELINE.read_text(encoding="utf-8"))
        jobs = {job.name: job for job in pipeline.jobs}

        def commands(name, names):
            decision = ci.Decision(jobs[name], "run", crates=names)
            result = []
            for leg in ci.matrix_legs(pipeline, [decision]):
                cut, refused = ci.take_shard([decision], leg["shard"])
                self.assertFalse(refused)
                result.append(cut[0].arguments)
            return result

        count = jobs["rust-test"].partition.count
        alone = [["--partition", f"count:{at}/{count}"] for at in range(1, count + 1)]
        self.assertGreater(count, 1)
        self.assertEqual(commands("rust-test", ["app-shell"]), [["-p", "app-shell"], *alone],
                         "the package builds alone once and each of its runners runs its share of the archive")
        self.assertEqual(commands("rust-test", ["a", "b"]), [["-p", "a", "-p", "b"], []])
        self.assertEqual(commands("rust-test", ["a", "app-shell", "b"]), [["-p", "app-shell"], ["-p", "a", "-p", "b"], *alone, []])
        self.assertEqual(jobs["rust-linux"].partition.count, 1)
        self.assertEqual(commands("rust-linux", ["a", "app-shell", "b"]), [["-p", "app-shell"], ["-p", "a", "-p", "b"]],
                         "a count of one builds the package alone and runs every test of it")

    def test_changes_and_each_runner_split_a_job_alike(self):
        ctx, decisions = self.sharded(["crates/hub/src/lib.rs"])
        legs = ci.matrix_legs(ctx.pipeline, decisions)
        tests = [leg for leg in legs if leg["jobs"] == "test"]
        self.assertEqual([leg["shard"].rsplit("/", 1)[0] for leg in tests], ["1/3", "2/3", "3/3"])
        self.assertEqual([leg["name"] for leg in tests], ["test 1/3", "test 2/3", "test 3/3"])
        self.assertTrue(all(leg["needs_python"] for leg in legs))
        self.assertIn("clippy", next(leg for leg in legs if leg["shard"] == "")["jobs"].split())
        self.assertEqual({leg["name"]: leg["cache"] for leg in legs},
                         {"all": "group-all", "test 1/3": "test", "test 2/3": "test", "test 3/3": "test"})
        taken = []
        for leg in tests:
            cut, refused = ci.take_shard([d for d in decisions if d.job.name == "test"], leg["shard"])
            self.assertEqual(refused, [])
            taken.append(cut[0].arguments)
        self.assertEqual(taken, [["-p", "app", "--partition", "count:1/2"], ["-p", "app", "--partition", "count:2/2"],
                                 ["-p", "hub", "-p", "leaf", "-p", "mid", "-p", "other", "-p", "tool"]])

    def test_a_draft_holds_the_suites_back_and_says_so_to_the_check(self):
        ctx, decisions = self.sharded(["crates/hub/src/lib.rs"])
        for draft, held in ((False, "false"), (True, "true")):
            with tempfile.TemporaryDirectory() as folder:
                output = Path(folder) / "output"
                args = argparse.Namespace(tier="check", base="base", exact_base=False, everything=False, draft=draft, tested=False, github_output=output)
                with patch.object(ci, "plan", return_value=(ctx, {}, decisions, "base")), \
                        patch.object(ci, "DRAFT_SKIPS", {"test"}), contextlib.redirect_stdout(io.StringIO()):
                    self.assertEqual(ci.changes(args), 0)
                lines = dict(line.split("=", 1) for line in output.read_text(encoding="utf-8").splitlines())
            jobs = {job for phase in ci.PHASES for leg in ci.json.loads(lines[phase]) for job in leg["jobs"].split()}
            self.assertEqual((lines["held"], "test" in jobs, "clippy" in jobs), (held, not draft, True), draft)

    def test_a_runner_that_would_split_otherwise_fails_its_leg(self):
        ctx, decisions = self.sharded(["crates/hub/src/lib.rs"])
        mine = [d for d in decisions if d.job.name == "test"]
        legs = [leg for leg in ci.matrix_legs(ctx.pipeline, decisions) if leg["jobs"] == "test"]
        digest = legs[0]["shard"].rsplit("/", 1)[1]
        for shard in (f"4/4/{digest}", f"1/1/{digest}", "1/3/000000000000", "1/3", "x"):
            _, refused = ci.take_shard(mine, shard)
            self.assertEqual([o.state for o in refused], ["fail"], shard)
        _, elsewhere = self.sharded(["crates/leaf/src/lib.rs"])
        _, refused = ci.take_shard([d for d in elsewhere if d.job.name == "test"], legs[0]["shard"])
        self.assertEqual([o.state for o in refused], ["fail"], "a runner that sees another change plans other runners")

    def test_everything_runs_every_test_whatever_changed(self):
        every = [arg for name in sorted(self.WORKSPACE) for arg in ("-p", name)]
        for changed in (["crates/leaf/src/lib.rs"], ["docs/x.md"]):
            _, decisions = self.sharded(changed, tier="main", everything=True)
            decision = next(d for d in decisions if d.job.name == "test")
            self.assertEqual((decision.state, decision.arguments, decision.detail), ("run", every, "6 crates (workspace-wide)"))
            self.assertEqual(next(d for d in decisions if d.job.name == "scan").state, "run")
        _, decisions = self.sharded(["crates/leaf/src/lib.rs"], tier="main")
        self.assertEqual(next(d for d in decisions if d.job.name == "test").arguments,
                         ["-p", "hub", "-p", "leaf", "-p", "mid", "-p", "other", "-p", "tool"])

    def test_a_sharded_command_gets_its_own_legs_and_runner_argument(self):
        ctx = context(["src/a.rs"])
        ctx.pipeline = ci.load_pipeline(PIPELINE.replace('command = ["scan"]\n',
                                                        'command = ["scan", "--shard", "{shard}"]\nshards = 4\n'))
        decisions = [ci.decide(job, ctx, "check") for job in ctx.pipeline.jobs]
        legs = ci.matrix_legs(ctx.pipeline, decisions)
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
                cut, refused = ci.take_shard(mine, leg["shard"])
                self.assertEqual(refused, [])
                with patch.object(runner, "execute", side_effect=lambda _, log: log.touch() or 0) as execute:
                    self.assertEqual(runner.run(cut[0]).state, "pass")
                    self.assertEqual(execute.call_args.args[0], ["scan", "--shard", leg["shard"]])
        for invalid in ("0/4", "5/4", "1/3", "1/4/extra"):
            _, refused = ci.take_shard(mine, invalid)
            self.assertEqual([outcome.state for outcome in refused], ["fail"])

    def test_files_jobs_cannot_shard_or_warm_and_unsharded_crates_cannot_warm(self):
        with self.assertRaises(SystemExit):
            ci.load_pipeline(PIPELINE.replace('command = ["scan"]\n', 'command = ["scan"]\nshards = 2\n'))
        with self.assertRaises(SystemExit):
            ci.load_pipeline(PIPELINE.replace('command = ["scan", "{files}"]\n', 'command = ["scan", "{files}"]\nshards = 2\n'))
        with self.assertRaises(SystemExit):
            ci.load_pipeline(PIPELINE.replace(TESTS, TESTS + 'warm = ["cargo"]\n'))
        with self.assertRaises(SystemExit):
            ci.load_pipeline(PIPELINE.replace(TESTS, TESTS + 'shards = 2\n'))
        with self.assertRaises(SystemExit):
            ci.load_pipeline(PIPELINE.replace(TESTS, TESTS + 'shards = 1\npartition = { package = "app", count = 0 }\n'))
        with self.assertRaises(SystemExit):
            ci.load_pipeline(PIPELINE.replace('command = ["scan", "{files}"]\n', 'command = ["scan", "{files}"]\nwarm = ["cargo"]\n'))
        warmed = ci.load_pipeline(PIPELINE.replace('command = ["scan"]\n', 'command = ["scan"]\nwarm = ["cargo"]\n'))
        self.assertEqual(next(job for job in warmed.jobs if job.name == "scan").warm, ("cargo",))


class Archives(unittest.TestCase):
    WARM = 'warm = ["cargo", "test", "--no-run", "{packages}"]'
    ARCHIVED = PIPELINE.replace(TESTS, 'command = ["cargo", "nextest", "run", "--archive-file", "{archive}", "{packages}"]\n'
                                       'archive = ["cargo", "nextest", "archive", "--archive-file", "{archive}", "{packages}"]\n'
                                       'build = "elsewhere"\nshards = 1\npartition = { package = "app", count = 2 }\n' + WARM + '\n'
                                ) + '[group.elsewhere]\nsetup = ["rust", "cross"]\nruns-on = "ubuntu-24.04"\n'

    def planned(self, changed, text=None):
        tree = {f"crates/{name}/src/lib.rs" for name in Sharding.WORKSPACE}
        ctx = context(changed, tree=tree, workspace=Sharding.WORKSPACE)
        ctx.pipeline = ci.load_pipeline(text or self.ARCHIVED)
        ctx.definitions = {job.name: job.definition for job in ctx.pipeline.jobs}
        return ctx, [ci.decide(job, ctx, "check") for job in ctx.pipeline.jobs]

    def test_a_job_that_builds_elsewhere_builds_each_selection_once_and_its_test_legs_compile_nothing(self):
        ctx, decisions = self.planned(["crates/hub/src/lib.rs"])
        legs = [leg for leg in ci.matrix_legs(ctx.pipeline, decisions) if leg["jobs"] == "test"]
        self.assertEqual([(leg["phase"], leg["group"], leg["runs_on"], leg["name"], leg["cache"], leg["archive"]) for leg in legs], [
            ("build", "elsewhere", "ubuntu-24.04", "test build app", "test-elsewhere", "test-app"),
            ("build_rest", "elsewhere", "ubuntu-24.04", "test build others", "test-elsewhere", "test-others"),
            ("test", "all", "ubuntu-24.04", "test app 1/2", "", "test-app"),
            ("test", "all", "ubuntu-24.04", "test app 2/2", "", "test-app"),
            ("test_rest", "all", "ubuntu-24.04", "test others", "", "test-others")])
        self.assertTrue(all(leg["needs_rust"] and leg["needs_cross"] for leg in legs if leg["phase"].startswith("build")))
        self.assertEqual([sorted(key for key in leg if key.startswith("needs_")) for leg in legs if leg["phase"].startswith("test")],
                         [["needs_nextest"]] * 3, "a leg that runs an archive installs no toolchain and restores no target folder")
        mine = [d for d in decisions if d.job.name == "test"]
        taken = []
        for leg in legs:
            cut, refused = ci.take_shard(mine, leg["shard"], group=leg["group"])
            self.assertEqual(refused, [])
            taken.append((cut[0].phase, cut[0].archive, cut[0].arguments))
            _, refused = ci.take_shard(mine, leg["shard"], group="all" if leg["group"] == "elsewhere" else "elsewhere")
            self.assertEqual([outcome.state for outcome in refused], ["fail"], "a leg on the other group's runner fails")
        self.assertEqual(taken, [
            ("build", "test-app", ["-p", "app"]),
            ("build", "test-others", ["-p", "hub", "-p", "leaf", "-p", "mid", "-p", "other", "-p", "tool"]),
            ("test", "test-app", ["--partition", "count:1/2"]),
            ("test", "test-app", ["--partition", "count:2/2"]),
            ("test", "test-others", [])])
        _, elsewhere = self.planned(["crates/leaf/src/lib.rs"])
        _, refused = ci.take_shard([d for d in elsewhere if d.job.name == "test"], legs[0]["shard"])
        self.assertEqual([outcome.state for outcome in refused], ["fail"], "a build leg that sees another change plans other legs")

    def test_a_build_leg_writes_the_archive_its_test_legs_run_and_neither_runs_otherwise(self):
        ctx, decisions = self.planned(["crates/hub/src/lib.rs"])
        mine = [d for d in decisions if d.job.name == "test"]
        legs = [leg for leg in ci.matrix_legs(ctx.pipeline, decisions) if leg["jobs"] == "test"]
        with tempfile.TemporaryDirectory() as folder:
            archives = Path(folder, "archives")
            runner = ci.Runner(Path(folder), {}, ctx.crates, archives=archives)
            seen = []
            with patch.object(runner, "execute", side_effect=lambda command, log, extra_env=None: seen.append(command) or log.touch() or 0):
                for leg in (legs[0], legs[2]):
                    cut, _ = ci.take_shard(mine, leg["shard"])
                    self.assertEqual(runner.run(cut[0]).state, "pass")
                self.assertEqual(runner.run(mine[0]).state, "not run", "a job that builds elsewhere never runs whole")
            archive = str(archives / "test-app.tar.zst")
            self.assertEqual(seen, [["cargo", "nextest", "archive", "--archive-file", archive, "-p", "app"],
                                    ["cargo", "nextest", "run", "--archive-file", archive, "--partition", "count:1/2"]])
            self.assertEqual(ci.Runner(Path(folder), {}, ctx.crates).run(cut[0]).state, "not run", "nor without an archives folder")

    def test_a_job_builds_elsewhere_only_as_a_sharded_nextest_job_whose_commands_name_its_archive(self):
        self.assertEqual(next(job for job in ci.load_pipeline(self.ARCHIVED).jobs if job.name == "test").build, "elsewhere")
        archive = 'archive = ["cargo", "nextest", "archive", "--archive-file", "{archive}", "{packages}"]\n'
        for broken in (self.ARCHIVED.replace('build = "elsewhere"\n', ""), self.ARCHIVED.replace('build = "elsewhere"', 'build = "nowhere"'),
                       self.ARCHIVED.replace('"run", "--archive-file", "{archive}", ', '"run", '), self.ARCHIVED.replace(archive, ""),
                       self.ARCHIVED.replace(archive, archive.replace('"--archive-file", "{archive}", ', "")),
                       self.ARCHIVED.replace("shards = 1\npartition = { package = \"app\", count = 2 }\n", "")):
            with self.subTest(broken=broken), self.assertRaisesRegex(SystemExit, "build or archive"):
                ci.load_pipeline(broken)

    def test_changes_writes_each_phase_and_a_draft_holds_back_a_suite_built_elsewhere(self):
        ctx, decisions = self.planned(["crates/hub/src/lib.rs"])
        for draft in (False, True):
            with tempfile.TemporaryDirectory() as folder:
                output = Path(folder) / "output"
                args = argparse.Namespace(tier="check", base="base", exact_base=False, everything=False, draft=draft, tested=False, github_output=output)
                with patch.object(ci, "plan", return_value=(ctx, {}, decisions, "base")), \
                        patch.object(ci, "DRAFT_SKIPS", {"test"}), contextlib.redirect_stdout(io.StringIO()):
                    self.assertEqual(ci.changes(args), 0)
                lines = dict(line.split("=", 1) for line in output.read_text(encoding="utf-8").splitlines())
            self.assertEqual({phase: [leg["phase"] for leg in ci.json.loads(lines[phase])] for phase in ci.PHASES},
                             {"build": [] if draft else ["build"], "run": ["run"], "test": [] if draft else ["test"] * 2,
                              "build_rest": [] if draft else ["build_rest"], "test_rest": [] if draft else ["test_rest"]}, draft)
            self.assertEqual(lines["held"], "true" if draft else "false")

    def test_files_a_pull_request_passed_run_only_a_later_tiers_jobs(self):
        ctx, decisions = self.planned(["crates/hub/src/lib.rs"])
        later = ci.replace(next(d for d in decisions if d.job.name == "test"), job=ci.replace(next(job for job in ctx.pipeline.jobs if job.name == "test"), tier="main"))
        for planned, expected in ((decisions, set()), ([d for d in decisions if d.job.name != "test"] + [later], {"build", "test", "build_rest", "test_rest"})):
            with tempfile.TemporaryDirectory() as folder:
                output = Path(folder) / "output"
                args = argparse.Namespace(tier="main", base="base", exact_base=True, everything=False, draft=False, tested=True, github_output=output)
                with patch.object(ci, "plan", return_value=(ctx, {}, planned, "base")), contextlib.redirect_stdout(io.StringIO()):
                    self.assertEqual(ci.changes(args), 0)
                lines = dict(line.split("=", 1) for line in output.read_text(encoding="utf-8").splitlines())
            self.assertEqual({phase for phase in ci.PHASES if lines[phase] != "[]"}, expected)

    def test_the_cache_warms_exactly_what_the_build_legs_build(self):
        original = ci.PIPELINE
        with tempfile.TemporaryDirectory() as folder:
            seen = Path(folder, "seen")
            record = [sys.executable, "-c", f"import sys; open({str(seen)!r}, 'a').write(' '.join(sys.argv[1:-1]) + chr(10))", "{packages}"]
            text = self.ARCHIVED.replace(self.WARM, "warm = " + ci.json.dumps(record))
            Path(folder, "ci.toml").write_text(text, encoding="utf-8")
            ci.PIPELINE = Path(folder, "ci.toml")
            try:
                Path(folder, "target", "debug").mkdir(parents=True)
                with patch.object(ci, "crates_from_manifests", return_value=Sharding.WORKSPACE), contextlib.redirect_stdout(io.StringIO()):
                    ci.warm("test-elsewhere", Path(folder, "target"))
            finally:
                ci.PIPELINE = original
            warmed = seen.read_text(encoding="utf-8").splitlines()
        ctx, decisions = self.planned(["Cargo.lock"], text)
        cut = [next(d for d in ci.take_shard(decisions, leg["shard"])[0] if d.job.name == "test")
               for leg in ci.matrix_legs(ctx.pipeline, decisions) if leg["phase"].startswith("build")]
        built = [" ".join(decision.arguments) for decision in cut]
        self.assertEqual(built, warmed, "a build leg selects the packages a warmed build selected, so Cargo resolves the same features")
        job = next(job for job in ci.load_pipeline(ci.PIPELINE.read_text(encoding="utf-8")).jobs if job.build)
        archive = list(job.archive)
        del archive[archive.index("--archive-file"):archive.index("--archive-file") + 2]
        self.assertEqual((archive[:3], list(job.warm[:3])), (["cargo", "nextest", "archive"], ["cargo", "test", "--no-run"]))
        self.assertEqual(archive[3:], list(job.warm[3:]), "nextest archives what `cargo test --no-run` builds with the same options, so the cache warms what is archived")

    def test_each_phase_is_a_job_and_a_test_leg_runs_the_archive_its_build_leg_kept(self):
        jobs = yaml.safe_load((ROOT / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8"))["jobs"]
        for phase in ci.PHASES:
            self.assertEqual(jobs["changes"]["outputs"][phase], f"${{{{ steps.plan.outputs.{phase} }}}}")
            self.assertEqual(jobs[phase]["strategy"]["matrix"]["include"], f"${{{{ fromJSON(needs.changes.outputs.{phase}) }}}}")
            self.assertEqual(jobs[phase]["if"], f"needs.changes.outputs.{phase} != '[]'")
        self.assertEqual((jobs["test"]["needs"], jobs["test_rest"]["needs"]), (["changes", "build"], ["changes", "build_rest"]), "an archive's tests wait for its build alone")
        self.assertEqual((jobs["build"]["steps"], jobs["test"]["steps"]), (jobs["build_rest"]["steps"], jobs["test_rest"]["steps"]))
        self.assertEqual(sorted(jobs["check"]["needs"]), sorted(["changes", *ci.PHASES]))
        step = lambda job, action: next(step for step in jobs[job]["steps"] if str(step.get("uses", "")).startswith(action))
        folder = lambda job: next(step["env"]["ARCHIVES"] for step in jobs[job]["steps"] if "tools/ci.py job" in step.get("run", ""))
        upload, download = step("build", "actions/upload-artifact")["with"], step("test", "actions/download-artifact")["with"]
        self.assertEqual((upload["name"], download["name"]), ("${{ matrix.archive }}", "${{ matrix.archive }}"))
        self.assertEqual((upload["path"], download["path"]), (folder("build") + "/${{ matrix.archive }}.tar.zst", folder("test")))
        self.assertEqual(folder("build"), folder("test"))
        uses = [str(step.get("uses", "")) for step in jobs["test"]["steps"]]
        self.assertEqual([use for use in uses if use.startswith("actions/cache") or "xwin" in use], [], "a test leg restores no target folder")
        self.assertNotIn("rustup", " ".join(step.get("run", "") for step in jobs["test"]["steps"]), "and installs no toolchain")

    def test_the_check_fails_unless_every_planned_phase_passed(self):
        script = yaml.safe_load((ROOT / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8"))["jobs"]["check"]["steps"][0]["run"]
        bash = shutil.which("bash")
        self.assertIsNotNone(bash)

        def check(changes="success", held="false", **phases):
            env = dict(os.environ, CHANGES=changes, HELD=held)
            for phase in ci.PHASES:
                env[f"{phase.upper()}_LEGS"], env[phase.upper()] = phases.get(phase, ("[]", "skipped"))
            return subprocess.run([bash, "-e", "-c", script], env=env, capture_output=True).returncode

        leg = '[{"name":"x"}]'
        self.assertEqual(check(), 0)
        self.assertEqual(check(run=(leg, "success")), 0)
        self.assertEqual(check(build=(leg, "success"), run=(leg, "success"), test=(leg, "success")), 0)
        self.assertEqual(check(build=(leg, "success"), test=(leg, "skipped")), 1, "a planned test leg cannot pass by being skipped")
        self.assertEqual(check(build=(leg, "failure"), test=(leg, "skipped")), 1)
        self.assertEqual(check(build=(leg, "skipped"), test=(leg, "skipped")), 1)
        self.assertEqual(check(run=("[]", "success")), 1)
        self.assertEqual(check(test=("", "skipped")), 1)
        self.assertEqual(check(held="true"), 1)
        self.assertEqual(check(changes="failure"), 1)


class RestoredTarget(unittest.TestCase):
    def test_a_test_job_warms_exactly_the_selections_its_runners_build(self):
        workspace = dict(crates(hub=[], app=["hub"], tool=["hub"]),
                         plain=ci.Crate("plain", "crates/plain", frozenset({"hub"}), frozenset({"hub"}), tests=False))
        original = ci.PIPELINE
        with tempfile.TemporaryDirectory() as folder:
            seen = Path(folder, "seen")
            record = [sys.executable, "-c", f"import sys; open({str(seen)!r}, 'a').write(' '.join(sys.argv[1:-1]) + chr(10))", "{packages}"]
            text = PIPELINE.replace(TESTS, TESTS + 'shards = 1\npartition = { package = "app", count = 2 }\nwarm = ' + ci.json.dumps(record) + "\n")
            Path(folder, "ci.toml").write_text(text, encoding="utf-8")
            ci.PIPELINE = Path(folder, "ci.toml")
            try:
                Path(folder, "target", "debug").mkdir(parents=True)
                with patch.object(ci, "crates_from_manifests", return_value=workspace), contextlib.redirect_stdout(io.StringIO()):
                    ci.warm("test", Path(folder, "target"))
            finally:
                ci.PIPELINE = original
            warmed = seen.read_text(encoding="utf-8").splitlines()
        self.assertEqual(warmed, ["-p app", "-p hub -p tool"])
        pipeline = ci.load_pipeline(text)
        ctx = context(["Cargo.lock"], tree={"Cargo.lock"}, workspace=workspace)
        ctx.pipeline, ctx.definitions = pipeline, {job.name: job.definition for job in pipeline.jobs}
        decision = ci.decide(next(job for job in pipeline.jobs if job.name == "test"), ctx, "check")
        built = set()
        for leg in ci.matrix_legs(pipeline, [decision]):
            cut, _ = ci.take_shard([decision], leg["shard"])
            built.add(" ".join(cut[0].arguments).split(" --partition")[0])
        self.assertEqual(built, set(warmed), "a runner selects the packages a warmed build selected, so Cargo resolves the same features")

    def test_the_windows_test_cache_holds_the_recorder_its_app_shell_legs_build_first(self):
        original = ci.PIPELINE
        with tempfile.TemporaryDirectory() as folder:
            seen = Path(folder, "seen")
            record = lambda *tail: [sys.executable, "-c", f"import sys; open({str(seen)!r}, 'a').write(' '.join(sys.argv[1:-1]) + chr(10))", *tail]
            text = PIPELINE.replace('name = "test"', 'name = "rust-test"').replace(
                TESTS, TESTS + 'shards = 1\npartition = { package = "app-shell", count = 2 }\nwarm = ' + ci.json.dumps(record("{packages}")) + "\n")
            Path(folder, "ci.toml").write_text(text, encoding="utf-8")
            ci.PIPELINE = Path(folder, "ci.toml")
            try:
                for index, (workspace, expected) in enumerate([(crates(**{"app-shell": [], "hub": []}), ["-p app-shell", "-p hub", "recorder"]), (crates(hub=[]), ["-p hub"])]):
                    seen.unlink(missing_ok=True)
                    target = Path(folder, f"target-{index}")
                    Path(target, "debug").mkdir(parents=True)
                    with self.subTest(expected=expected), patch.object(ci, "crates_from_manifests", return_value=workspace), \
                            patch.object(ci, "RECORDER_BUILD", tuple(record("recorder"))), \
                            patch.object(ci, "fetch_shader_compiler", return_value=0), contextlib.redirect_stdout(io.StringIO()):
                        ci.warm("rust-test", target)
                        self.assertEqual(seen.read_text(encoding="utf-8").splitlines(), expected)
            finally:
                ci.PIPELINE = original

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
                pipeline.write_text(PIPELINE.replace(TESTS, TESTS + 'shards = 1\nwarm = '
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
                crossed = Path(folder, "target", "x86_64-pc-windows-msvc", "debug", "build", "c", stale)
                for package, unit in (("a", "a" * 16), ("b", "b" * 16), ("c", stale)):
                    Path(units, package, unit).mkdir(parents=True)
                crossed.mkdir(parents=True)
                self.assertEqual(run(build("b", code=1)), "save=false\n")
                self.assertEqual(len(list(units.iterdir())), 3)
                self.assertTrue(crossed.is_dir())
                self.assertEqual(run(build("b")), "save=true\n")
                self.assertEqual(sorted(path.relative_to(units).as_posix() for path in units.glob("*/*")), [f"a/{'a' * 16}", f"b/{'b' * 16}"])
                self.assertFalse(crossed.exists(), "a cross build's profile, a folder deeper, is pruned too")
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
                   "recorder-oracle", "recorder-platform", "recorder-replay", "recorder-sizes",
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
        warms, warms_default = re.search(r"fromJSON\('(\{.*?\})'\)\[matrix\.cache\] \|\| '([\w.-]+)'", warm["runs-on"]).groups()
        warms = ci.json.loads(warms)
        for job in builds:
            with self.subTest(cache=ci.leg_cache(job)):
                self.assertEqual(warms.get(ci.leg_cache(job), warms_default), pipeline.groups[job.build or job.group]["runs-on"],
                                 "a cache is warmed on the runner its legs restore it on")
        cross = [step for step in warm["steps"] if step.get("uses") == "./.github/actions/xwin"]
        self.assertEqual([(step["if"], step["with"]["export-env"]) for step in cross], [("endsWith(matrix.cache, '-cross')", "true")])
        self.assertEqual({ci.leg_cache(job) for job in builds if "cross" in pipeline.groups[job.build or job.group].get("setup", [])},
                         {cache for cache in ci.caches(pipeline) if cache.endswith("-cross")},
                         "a cache is warmed with the cross-compilation environment exactly when its legs build with it")
        steps = [step["with"] for step in [*warm["steps"], *ci_workflow["jobs"]["build"]["steps"], *ci_workflow["jobs"]["run"]["steps"]]
                 if str(step.get("uses", "")).startswith("actions/cache/")]
        self.assertEqual(len(steps), 4)
        self.assertEqual(len({step["path"] for step in steps}), 1)
        self.assertEqual(len({step["key"] for step in steps}), 1)
        self.assertIn("matrix.cache", steps[0]["key"])
        self.assertEqual(len({step["restore-keys"] for step in steps if "restore-keys" in step}), 1)

    def test_an_unknown_tier_is_refused(self):
        with self.assertRaises(SystemExit):
            ci.load_pipeline(re.sub(r'(name = "scan"\ngroup = "all"\ntier = )"check"', r'\1"weekly"', PIPELINE))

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

    def test_a_download_that_fails_for_a_moment_is_tried_again_and_one_that_keeps_failing_is_given_up(self):
        for failures, expected in ((len(ci.DOWNLOAD_RETRY_SECONDS), 0), (len(ci.DOWNLOAD_RETRY_SECONDS) + 1, 1)):
            with self.subTest(failures=failures), tempfile.TemporaryDirectory() as folder:
                answers = [OSError("HTTP Error 504: Gateway Time-out")] * failures + [io.BytesIO(b"mesa")]
                archive, out = Path(folder) / "mesa.7z", io.BytesIO()
                with patch("urllib.request.urlopen", side_effect=answers), patch.object(ci.time, "sleep") as slept:
                    self.assertEqual(ci.download_pinned("Mesa", "https://example.invalid", hashlib.sha256(b"mesa").hexdigest(), archive, out), expected)
                self.assertEqual([call.args[0] for call in slept.call_args_list], list(ci.DOWNLOAD_RETRY_SECONDS))
                self.assertEqual(out.getvalue().count(b"504"), failures)

    def test_only_a_windows_leg_that_runs_the_app_shell_archive_draws_with_software_vulkan(self):
        workspace = crates(**{"app-shell": [], "other": []})
        pipeline = ci.load_pipeline(PIPELINE.replace('name = "test"', 'name = "rust-test"'))
        job = next(job for job in pipeline.jobs if job.name == "rust-test")
        with tempfile.TemporaryDirectory() as folder:
            seen = []
            def ran(command, log, extra_env=None):
                Path(log).touch()
                seen.append((extra_env or {}).get("WGPU_BACKEND"))
                return 0

            for platform, wanted, crate, phase, expected in (("win32", True, "app-shell", "test", "vulkan"), ("win32", False, "app-shell", "test", None),
                                                             ("win32", True, "other", "test", None), ("linux", True, "app-shell", "test", None)):
                with self.subTest(platform=platform, wanted=wanted, crate=crate), patch.object(ci.sys, "platform", platform), \
                        patch.object(ci, "install_software_vulkan", return_value=0) as install:
                    runner = ci.Runner(Path(folder), {}, workspace, software_vulkan=wanted)
                    seen.clear()
                    with patch.object(runner, "execute", side_effect=ran):
                        self.assertEqual(runner.run(ci.Decision(job, "run", crates=[crate], phase=phase)).state, "pass")
                    self.assertEqual((seen, install.called), ([expected], expected is not None))
            with patch.object(ci.sys, "platform", "win32"), patch.object(ci, "install_software_vulkan", return_value=1):
                runner = ci.Runner(Path(folder), {}, workspace, software_vulkan=True)
                with patch.object(runner, "execute", side_effect=ran):
                    self.assertEqual(runner.run(ci.Decision(job, "run", crates=["app-shell"], phase="test")).state, "fail")

    def test_the_leg_that_builds_the_app_shell_tests_builds_the_recorder_they_start_first(self):
        workspace = crates(**{"app-shell": [], "other": []})
        pipeline = ci.load_pipeline(PIPELINE.replace('name = "test"', 'name = "rust-test"'))
        job = next(job for job in pipeline.jobs if job.name == "rust-test")
        build, tests = list(ci.RECORDER_BUILD), ["cargo", "nextest", "run"]
        with tempfile.TemporaryDirectory() as folder:
            runner = ci.Runner(Path(folder), {}, workspace)
            seen, failing = [], set()
            def ran(command, log, extra_env=None):
                Path(log).touch()
                seen.append(command)
                return 1 if tuple(command) in failing else 0

            with patch.object(runner, "execute", side_effect=ran):
                for shard, expected in [(["app-shell"], [build, tests]), (["other"], [tests])]:
                    with self.subTest(shard=shard):
                        seen.clear()
                        self.assertEqual(runner.run(ci.Decision(job, "run", crates=shard)).state, "pass")
                        self.assertEqual(seen, expected)
                seen.clear()
                self.assertEqual(runner.run(ci.Decision(job, "run", crates=["app-shell"], phase="test")).state, "pass")
                self.assertEqual(seen, [tests], "a leg that only runs a built archive compiles nothing")
                seen.clear()
                failing.add(ci.RECORDER_BUILD)
                outcome = runner.run(ci.Decision(job, "run", crates=["app-shell"]))
                self.assertEqual((outcome.state, seen), ("fail", [build]), "the tests do not run without the recorder they start")
                self.assertIn("battleplan-recorder.exe", outcome.detail)
        self.assertEqual(ci.recorder_build(["cargo", "nextest", "archive", "--target", "some-target", "{packages}"]), [*build, "--target", "some-target"],
                         "it is built for the target the tests are built for, so it lands beside the app in the archive")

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
        legs = ci.matrix_legs(pipeline, decisions)
        for leg in legs:
            jobs = leg["jobs"].split()
            wants = any(name in ("rust-test", "rust-linux") for name in jobs)
            self.assertEqual(bool(leg.get("needs_nextest")), wants, leg["name"])

    def test_checks_share_their_platforms_lint_runner_only_when_both_are_needed(self):
        pipeline = ci.load_pipeline(ci.PIPELINE.read_text(encoding="utf-8"))
        for group, check, lint in [("linux", "docs", "rust-linux-clippy"), ("windows", "tool-tests", "rust-clippy")]:
            with self.subTest(group=group):
                checks = [ci.Decision(job, "run") for job in pipeline.jobs if job.name == check]
                linting = [ci.Decision(job, "run", crates=["app-shell"]) for job in pipeline.jobs if job.name == lint]
                alone, = ci.matrix_legs(pipeline, checks)
                self.assertEqual(alone["group"], group)
                self.assertNotIn("needs_rust", alone)
                shared, = ci.matrix_legs(pipeline, checks + linting)
                self.assertEqual(sorted(shared["jobs"].split()), sorted([check, lint]))
                self.assertTrue(shared["needs_rust"] and shared["needs_python"])
                self.assertEqual(shared["cache"], lint)
                cut, refused = ci.take_shard(checks + linting, shared["shard"])
                self.assertFalse(refused)
                self.assertEqual([d.job.name for d in cut], [check, lint])


if __name__ == "__main__":
    unittest.main()
