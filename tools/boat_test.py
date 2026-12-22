"""Exercise Boat argument validation and interrupted remote commands without a sandbox."""
import base64
import contextlib
import hashlib
import io
import json
from pathlib import Path
import signal
import subprocess
import tarfile
import tempfile
import types
import unittest
from unittest import mock

import boat as bt
import boat_room as room
import boat_xwin as xwin


class WindowsCommands(unittest.TestCase):
    ROOT = Path(__file__).resolve().parents[1]

    def test_workspace_packages_including_windows_hooks_and_named_tests_can_take_a_sandbox(self):
        for argv, reason in [
            (["clippy", "-p", "no-such-package"], "no-such-package"),
            (["test", "-p", "dataset", "--test", "bank"], "test name"),
            (["test", "-p", "dataset", "--", "--skip", "bank"], "test name"),
            (["build", "--release", "-p", "app-shell", "--workspace"], "--workspace"),
        ]:
            with self.subTest(argv=argv), self.assertRaisesRegex(bt.Refused, reason):
                bt.arguments(argv, self.ROOT)
        self.assertEqual(bt.arguments(["test", "-p", "dataset", "--lib", "--", "banked::day", "--exact"], self.ROOT),
                         ("test", ["test", "-p", "dataset", "--lib", "--", "banked::day", "--exact"], None))
        self.assertIsNone(bt.arguments(["build", "--release", "-p", "app-shell"], self.ROOT)[2])
        dev = ["build", "--profile", "dev-app", "-p", "app-dev", "--features", "link", "--bin", "battleplan-dev"]
        self.assertEqual(bt.arguments(["build", "--offline", *dev[1:], "--out", "target/dev-app"], self.ROOT),
                         ("build", dev, Path("target/dev-app")))
        self.assertEqual(bt.arguments(["test", "--offline", "-p", "dataset", "--", "bank"], self.ROOT)[1],
                         ["test", "-p", "dataset", "--", "bank"])

        for package in ("app-shell", "collector", "recorder"):
            with self.subTest(package=package):
                args = ["build", "--release", "-p", package, "--out", "artifacts"]
                mode, cargo, out = bt.arguments(args, self.ROOT)
                self.assertEqual((mode, out), ("build", Path("artifacts")))
                self.assertEqual(cargo, args[:-2])

    def test_windows_target_and_diagnostic_flags_precede_rustc_arguments(self):
        command = xwin.cargo_command
        target = ["--target", "x86_64-pc-windows-msvc"]
        structured = ["--message-format=json-render-diagnostics"]
        self.assertEqual(command("clippy", ["clippy", "-p", "collector", "--", "-Dwarnings"]),
                         ["cargo", "xwin", "clippy", "-p", "collector", *target, "--", "-Dwarnings"])
        self.assertEqual(command("artifacts", ["build", "--release", "--bin", "battleplan"]),
                         ["cargo", "xwin", "build", "--release", "--bin", "battleplan", *target, *structured])
        self.assertEqual(command("test", ["test", "-p", "dataset", "--", "bank"]),
                         ["cargo", "xwin", "test", "-p", "dataset", "--no-run", *target, *structured])

    def test_windows_artifacts_include_the_executable_dll_and_symbols(self):
        with tempfile.TemporaryDirectory() as temp:
            target = Path(temp) / xwin.TARGET
            release = target / "release"
            release.mkdir(parents=True)
            pdb = release / "battleplan.pdb"
            pdb.touch()
            exe, dll = release / "battleplan.exe", release / "collector.dll"
            event = {"reason": "compiler-artifact", "target": {"kind": ["cdylib"]},
                     "filenames": [exe, dll, release / "build/foreign/0123456789abcdef/out/foreign.dll",
                                   release / "support.rlib", target.parent / "host.exe"]}
            std = Path(temp) / "sysroot" / "std-0123456789abcdef.dll"
            self.assertEqual(list(xwin.windows_outputs(event, target, [std])), [exe, pdb, dll])
            dylib = release / "dev_dylib_base.dll"
            event = {"reason": "compiler-artifact", "target": {"kind": ["dylib"]}, "filenames": [dylib, release / "dev_dylib_base.dll.lib"]}
            self.assertEqual(list(xwin.windows_outputs(event, target, [std])), [std, dylib],
                             "a Rust dylib links the standard library dynamically, so its DLL comes back with it")

    @mock.patch.dict(bt.os.environ, {}, clear=True)
    def test_delivered_windows_build_has_both_pinned_dlls_beside_the_executable(self):
        executable = b"Windows executable"
        stream = io.BytesIO()
        with tarfile.open(fileobj=stream, mode="w:xz") as archive:
            member = tarfile.TarInfo("battleplan.exe")
            member.size = len(executable)
            archive.addfile(member, io.BytesIO(executable))
        bundle = stream.getvalue()
        job = {
            "artifacts": [{"path": member.name, "sha256": hashlib.sha256(executable).hexdigest()}],
            "bundle": {"path": "build.tar.xz", "size": len(bundle), "sha256": hashlib.sha256(bundle).hexdigest()},
        }
        download = (None, [{"stdout": base64.b64encode(bundle).decode("ascii")}])
        with tempfile.TemporaryDirectory() as temp, mock.patch.object(bt, "boat", return_value=download):
            root = Path(temp)
            libraries = {"dxcompiler.dll": b"pinned compiler", "dxil.dll": b"pinned validator"}
            out = root / "artifacts"
            out.mkdir()
            (out / member.name).write_bytes(b"previous build")
            with (
                mock.patch.object(bt.ci.subprocess, "run", return_value=result(1)),
                self.assertRaisesRegex(bt.Failure, "install-shader-compiler.ps1"),
            ):
                bt.deliver("vm", job, out, build_worktree=root)
            self.assertEqual((out / member.name).read_bytes(), b"previous build")

            def install(command, **_):
                self.assertEqual(Path(command[command.index("-File") + 1]), root / "tools/install-shader-compiler.ps1")
                staging = Path(command[command.index("-Destination") + 1])
                for name, contents in libraries.items():
                    (staging / name).write_bytes(contents)
                return result(0)

            with mock.patch.object(bt.ci.subprocess, "run", side_effect=install) as installer:
                for directory in (out, root / "target" / "release"):
                    directory.mkdir(parents=True, exist_ok=True)
                    bt.deliver("vm", job, directory, build_worktree=root)
                    self.assertEqual((directory / member.name).read_bytes(), executable)
                    for name, contents in libraries.items():
                        self.assertEqual((directory / name).read_bytes(), contents)
                installer.assert_called_once()

    def test_named_windows_test_runs_with_the_filter_and_local_package_directory(self):
        source = {"id": {"name": "dataset", "version": "0.1.0", "manifest_path": str(self.ROOT / "crates/dataset/Cargo.toml")}}
        with tempfile.TemporaryDirectory() as temp:
            folder = Path(temp)
            exe = folder / "dataset-test.exe"
            exe.touch()
            event = {"reason": "compiler-artifact", "executable": str(exe), "package_id": "id",
                     "profile": {"test": True}, "target": {"name": "dataset", "kind": ["lib"]}}
            files, tests, bins = xwin.test_programs([event], source, self.ROOT)
            self.assertEqual(files, [str(exe)])
            filters = ["banked::day", "--exact"]
            with mock.patch.object(bt, "run_program", side_effect=[(0, 1), (0, 0)]) as run:
                delivered = {"tests": tests, "binaries": bins}
                self.assertEqual(bt.run_tests(self.ROOT, folder, delivered, filters, True), 0)
                self.assertEqual(bt.run_tests(self.ROOT, folder, delivered, filters, True), 1)
                program, args, cwd, env = run.call_args.args
                self.assertEqual((program, args, cwd, env["CARGO_MANIFEST_DIR"]),
                                 (exe, filters, self.ROOT / "crates/dataset", str(cwd)))

    def test_app_tests_start_the_recorder_that_came_back_with_them_unless_the_caller_named_one(self):
        package = {"name": "app-shell", "version": "0.1.0", "manifest": "crates/app-shell/Cargo.toml", "env": []}
        program = {"package": package, "kind": ["test"]}
        recorder = {"package": "recorder-app", "name": "battleplan-recorder", "executable": "battleplan-recorder.exe"}
        folder = Path("delivered")
        for base, binaries, expected in [({}, [recorder], "delivered"), ({}, [], None), ({bt.ci.RECORDER_DIR_ENV: "named"}, [recorder], "named")]:
            with self.subTest(base=base, binaries=binaries):
                self.assertEqual(bt.test_environment(base, self.ROOT, folder, program, binaries).get(bt.ci.RECORDER_DIR_ENV), expected)

    def test_returned_tests_keep_the_stack_cargo_gives_them_unless_the_caller_set_one(self):
        program = {"package": {"name": "app-shell", "version": "0.1.0", "manifest": "crates/app-shell/Cargo.toml", "env": []}, "kind": ["test"]}
        for base, expected in [({}, "33554432"), ({"RUST_MIN_STACK": "1"}, "1")]:
            with self.subTest(base=base):
                self.assertEqual(bt.test_environment(base, self.ROOT, Path("delivered"), program, [])["RUST_MIN_STACK"], expected)


class Pool(unittest.TestCase):
    def test_a_free_live_sandbox_saves_a_start_even_when_the_lanes_own_one_is_stopped(self):
        with tempfile.TemporaryDirectory() as folder:
            state = Path(folder)
            group = bt.pool_name(state, bt.SNAPSHOT)
            (state / "lane-default.vm").write_text("stopped")
            machines = [dict(id=key, name=group, state=value, type=size) for key, value, size in [
                ("stopped", "stopped", "default"), ("held", "ready", "default"),
                ("release", "ready", "large"), ("spare", "idle", "default"),
            ]]
            machines.append(dict(id="older", name=bt.pool_name(state, "older-image"), state="ready", type="default"))
            with bt.hold_lock(state / "held.lock"), mock.patch.object(bt, "boat", side_effect=[
                (None, [{"sandboxes": machines}]), (None, []),
            ]) as command:
                vm, lock = bt.select_vm(state, "lane", "default", set(), 10)
                with lock:
                    self.assertEqual(vm, "spare")
                self.assertEqual([call.args[0] for call in command.call_args_list], ["list", "extend"])

    def test_a_stopped_sandbox_boat_will_not_resume_is_passed_over_for_the_next_one(self):
        with tempfile.TemporaryDirectory() as folder:
            state = Path(folder)
            group = bt.pool_name(state, bt.SNAPSHOT)
            machines = [dict(id=key, name=group, state="stopped", type="default") for key in ("bloated", "sound")]
            over = bt.Failure('Boat resume failed (1): {"code":"resume_failed","error":"This sandbox uses 77.2 GB of disk","event":"error","status":409}')
            limits = (None, [dict(canStart=True, nextStartDollars=0, planIncluded=dict(vmHoursRemaining=1), starts={})])
            with mock.patch.object(bt, "boat", side_effect=[(None, [{"sandboxes": machines}]), limits, over, limits, (None, [])]) as command:
                vm, lock = bt.select_vm(state, "lane", "default", set(), 10)
                with lock:
                    self.assertEqual(vm, "sound")
                self.assertEqual([call.args[0] for call in command.call_args_list], ["list", "limits", "resume", "limits", "resume"])
            other = bt.Failure("Boat resume failed (1): the service is down")
            with mock.patch.object(bt, "boat", side_effect=[(None, [{"sandboxes": machines}]), limits, other]):
                with self.assertRaises(bt.Failure):
                    bt.select_vm(state, "lane", "default", set(), 10)

    def test_a_start_runs_on_prepaid_hours_once_the_plans_hours_are_spent_but_never_on_a_charged_start(self):
        def limits(hours, pack, dollars=0):
            return (None, [dict(canStart=True, nextStartDollars=dollars, planIncluded=dict(vmHoursRemaining=hours), packBalanceSeconds=pack, starts={})])
        for hours, pack in [(1, 0), (0, 855137)]:
            with self.subTest(hours=hours, pack=pack), mock.patch.object(bt, "boat", return_value=limits(hours, pack)):
                bt.check_start()
        for case in [limits(0, 0), limits(0, 855137, dollars=0.03)]:
            with self.subTest(case=case), mock.patch.object(bt, "boat", return_value=case), self.assertRaises(bt.Refused):
                bt.check_start()

    def test_a_build_returns_to_its_own_large_sandbox_takes_a_free_one_when_busy_and_waits_at_the_limit(self):
        with tempfile.TemporaryDirectory() as folder:
            state = Path(folder)
            group = bt.pool_name(state, bt.SNAPSHOT)
            (state / "lane-large.vm").write_text("second")
            listing = (None, [{"sandboxes": [dict(id=key, name=group, state=value, type=size) for key, value, size in [
                ("first", "ready", "large"), ("second", "ready", "large"), ("third", "stopped", "large"),
                ("light", "ready", "default"),
            ]]}])
            limits = (None, [dict(canStart=True, nextStartDollars=0, planIncluded=dict(vmHoursRemaining=1), starts={})])
            with mock.patch.object(bt, "boat", side_effect=[listing, (None, [])]):
                vm, lock = bt.select_vm(state, "lane", "large", set(), 5)
                with lock:
                    self.assertEqual(vm, "second")
            with bt.hold_lock(state / "second.lock"), mock.patch.object(bt, "boat", side_effect=[listing, (None, [])]):
                vm, lock = bt.select_vm(state, "lane", "large", set(), 5)
                with lock:
                    self.assertEqual(vm, "first")
            self.assertEqual((state / "lane-large.vm").read_text(), "first")
            with bt.hold_lock(state / "first.lock"), bt.hold_lock(state / "second.lock"):
                with mock.patch.object(bt, "boat", return_value=listing) as command, \
                        mock.patch.object(bt.time, "sleep", side_effect=[None, StopIteration]), mock.patch.object(bt, "say") as said:
                    with self.assertRaises(StopIteration):
                        bt.select_vm(state, "other lane", "large", set(), 2)
                    self.assertEqual({call.args[0] for call in command.call_args_list}, {"list"})
                    said.assert_called_once_with("Waiting for a large sandbox: all 2 are busy")
                with mock.patch.object(bt, "boat", side_effect=[listing, limits, (None, [])]) as command:
                    vm, lock = bt.select_vm(state, "other lane", "large", set(), 3)
                    with lock:
                        self.assertEqual(vm, "third")
                    self.assertEqual([call.args[0] for call in command.call_args_list], ["list", "limits", "resume"])


    def test_a_new_pool_deletes_the_stopped_sandboxes_of_the_pool_it_replaced(self):
        with tempfile.TemporaryDirectory() as folder:
            state = Path(folder)
            group = bt.pool_name(state, bt.SNAPSHOT)
            (state / "pools.json").write_text('["old"]')
            listed = [dict(id="gone", name="old", state="stopped"), dict(id="busy", name="old", state="running"),
                      dict(id="other", name="someone-else", state="stopped"), dict(id="mine", name=group, state="stopped")]
            with mock.patch.object(bt, "boat", return_value=(None, [])) as command:
                bt.retire_old_pools(state, group, listed)
                self.assertEqual([call.args for call in command.call_args_list], [("delete", "gone", "--yes")])
            self.assertEqual(bt.json.loads((state / "pools.json").read_text()), [group, "old"])
            with bt.hold_lock(state / "gone.lock"), mock.patch.object(bt, "boat") as command:
                bt.retire_old_pools(state, group, listed)
                command.assert_not_called()
            self.assertEqual(bt.json.loads((state / "pools.json").read_text()), [group, "old"])
            with mock.patch.object(bt, "boat") as command:
                bt.retire_old_pools(state, group, [listed[2], listed[3]])
                command.assert_not_called()
            self.assertEqual(bt.json.loads((state / "pools.json").read_text()), [group])


class Room(unittest.TestCase):
    def test_the_shared_compile_cache_is_budgeted_from_the_machines_disk(self):
        gib = room.GIB
        self.assertEqual(room.cache_budget_gib(79 * gib), 63)
        self.assertEqual(room.cache_budget_gib(147 * gib), 117)
        self.assertEqual(room.cache_budget_gib(12 * gib), 10)

    GIB = 2 ** 30

    def machine(self, root, sizes, base):
        ages = {"target/release-lto": 1, "target/debug": 2, "target-linux/release": 3, "target-linux/shader-compiler": 4,
                "target/dev-app": 5, "target/release": 6}
        for name, age in ages.items():
            for path in ([root / name, root / "target" / room.WINDOWS / Path(name).name] if name.startswith("target/") else [root / name]):
                path.mkdir(parents=True, exist_ok=True)
                bt.os.utime(path, (1_700_000_000 + age, 1_700_000_000 + age))
        (root / "target-test" / "debug").mkdir(parents=True)
        (root / "target" / "CACHEDIR.TAG").write_text("tag")
        freed, said = [], []

        def remove(path):
            freed.append(path.relative_to(root).as_posix())
            bt.shutil.rmtree(path)

        def free():
            return (base + sum(sizes.get(name, 0) for name in freed)) * self.GIB

        return freed, said, remove, free

    def test_a_job_frees_stale_trees_then_the_oldest_other_profiles_then_its_whole_tree_before_it_refuses(self):
        sizes = {"target-test": 5, "target/release-lto": 1, f"target/{room.WINDOWS}/release-lto": 1,
                 "target/debug": 1, "target-linux/release": 4, f"target/{room.WINDOWS}/dev-app": 9, "target": 30}
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            freed, said, remove, free = self.machine(root, sizes, 3)
            self.assertEqual(room.job_tree("artifacts", ["build", "--profile", "dev-app", "-p", "app-dev"]), ("target", "dev-app"))
            self.assertEqual(room.job_tree("build", ["build", "--release", "-p", "app-shell"]), ("target", "release"))
            self.assertEqual(room.job_tree("test", ["test", "-p", "dataset", "--", "bank"]), ("target", "debug"))
            self.assertEqual(room.job_tree("headless", ["--script", "a.json"]), ("target-linux", "release"))
            self.assertTrue(room.make_room(root, 15 * self.GIB, "target", "release", free=free, remove=remove, say=said.append))
            self.assertEqual(freed, ["target-test", "target/release-lto", f"target/{room.WINDOWS}/release-lto",
                                     "target/debug", f"target/{room.WINDOWS}/debug", "target-linux/release"])
            self.assertTrue((root / "target" / room.WINDOWS / "release").is_dir(), "the job's own profile stays warm")
            self.assertTrue(said and all("GiB free" in line for line in said))
            self.assertIn("target-test", said[0])

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            freed, said, remove, free = self.machine(root, sizes, 3)
            self.assertFalse(room.make_room(root, 80 * self.GIB, "target", "release", free=free, remove=remove, say=said.append))
            self.assertEqual(freed[-1], "target", "the job's whole tree goes last")
            self.assertFalse((root / "target").exists())
            self.assertIn("80", said[-1])

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            freed, said, remove, free = self.machine(root, sizes, 40)
            self.assertTrue(room.make_room(root, 15 * self.GIB, "target", "release", free=free, remove=remove, say=said.append))
            self.assertEqual((freed, said), ([], []), "a machine with room frees nothing")

    def test_linked_build_folders_do_not_supply_cache_cleanup_candidates(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            tree = root / "target"
            twin = tree / room.WINDOWS
            for base in (tree, twin):
                (base / "debug").mkdir(parents=True)
            for linked in (tree, twin):
                with mock.patch.object(Path, "is_symlink", lambda path: path == linked):
                    candidates = room.candidates(root, "target-linux", "release")
                    self.assertFalse(any(path.is_relative_to(linked) for group in candidates for path in group))

    def test_builds_take_a_large_machine_and_checks_and_tests_a_default_one(self):
        sizes = []

        def select(state, lane, size, passed, limit):
            sizes.append(size)
            raise bt.Failure("no machine in this test")

        with tempfile.TemporaryDirectory() as folder, \
                mock.patch.dict(bt.os.environ, {"BOAT_STATE_DIR": folder}), \
                mock.patch.multiple(bt, select_vm=mock.Mock(side_effect=select), source_manifest=mock.Mock(return_value={}),
                                    protected_folders=mock.Mock(return_value=[]), sandbox_limit=mock.Mock(return_value=1)):
            for argv, size in [
                (["build", "--release", "-p", "app-shell", "--bin", "battleplan"], "large"),
                (["build", "--profile", "dev-app", "-p", "app-dev", "--features", "link", "--bin", "battleplan-dev"], "large"),
                (["clippy", "-p", "dataset"], "default"),
                (["test", "-p", "dataset", "--", "bank"], "default"),
            ]:
                with self.subTest(argv=argv), self.assertRaises(bt.Failure):
                    bt.run(argv)
                self.assertEqual(sizes[-1], size)

    def test_a_machine_without_room_is_passed_over_and_named_when_none_has_any(self):
        import contextlib
        import zlib
        acquired = base64.b64encode(zlib.compress(b"{}")).decode()
        chosen = []

        def select(state, lane, size, passed, limit):
            chosen.append(set(passed))
            return f"vm{len(passed)}", contextlib.nullcontext()

        with tempfile.TemporaryDirectory() as folder, \
                mock.patch.dict(bt.os.environ, {"BOAT_STATE_DIR": folder}), \
                mock.patch.multiple(bt, select_vm=mock.Mock(side_effect=select), wait_ready=mock.DEFAULT,
                                    install_runner=mock.DEFAULT, Lease=mock.DEFAULT, send_source=mock.DEFAULT,
                                    source_manifest=mock.Mock(return_value={}), protected_folders=mock.Mock(return_value=[]),
                                    sandbox_limit=mock.Mock(return_value=1),
                                    quick=mock.Mock(return_value=(0, acquired)), say=mock.DEFAULT,
                                    remote=mock.Mock(side_effect=[(room.NO_ROOM, "a"), (0, "b")])):
            self.assertEqual(bt.run(["clippy", "-p", "dataset"]), 0)
            self.assertEqual(chosen, [set(), {"vm0"}])
            bt.remote.side_effect = [(room.NO_ROOM, job) for job in "cde"]
            chosen.clear()
            with self.assertRaisesRegex(bt.Failure, "room.*vm0.*vm1.*vm2"):
                bt.run(["clippy", "-p", "dataset"])


TLS = '{"error":"could not reach the Boat API at https://boat.dev: error sending request for url (https://boat.dev/api/boat/sandboxes): client error (Connect): tls handshake eof","event":"error"}'
NOT_READY = '{"code":"sandbox_not_ready","error":"Sandbox a is not ready (state: updating)","event":"error"}'
LOST = '{"error":"could not reach the Boat API at https://boat.dev: error sending request for url (https://boat.dev/api/boat/sandboxes): connection closed before message completed","event":"error"}'

def result(returncode=0, stdout=""):
    return types.SimpleNamespace(returncode=returncode, stdout=stdout, stderr="")

class Attach:
    """A fake `boat exec --attach` process that prints the given JSON frames, then optionally raises."""

    def __init__(self, frames, returncode, interrupt=False):
        self.lines = [json.dumps(frame) + "\n" for frame in frames]
        self.returncode, self.interrupt, self.killed = returncode, interrupt, False

    @property
    def stdout(self):
        yield from self.lines
        if self.interrupt:
            raise KeyboardInterrupt

    def poll(self):
        return None if self.interrupt and not self.killed else self.returncode

    def kill(self):
        self.killed = True

    def wait(self):
        return self.returncode

class Transport(unittest.TestCase):
    def setUp(self):
        self.saved = {name: getattr(bt, name) for name in ("subprocess", "RETRY_SECONDS", "OUTCOME_SECONDS", "say")}
        bt.RETRY_SECONDS = (0, 0, 0)
        bt.OUTCOME_SECONDS = 0
        self.runs = []
        self.attaches = []
        self.said = []
        bt.say = self.said.append

    def tearDown(self):
        for name, value in self.saved.items():
            setattr(bt, name, value)

    def fake(self, results, attaches=()):
        results, attaches = list(results), list(attaches)

        def run(command, **_):
            self.runs.append(command)
            outcome = results.pop(0)
            return outcome(command) if callable(outcome) else outcome

        def popen(command, **_):
            self.attaches.append(command)
            return attaches.pop(0)

        bt.subprocess = types.SimpleNamespace(run=run, Popen=popen, PIPE=subprocess.PIPE, STDOUT=subprocess.STDOUT, CREATE_NEW_PROCESS_GROUP=getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0x200))

    def transient(self, returncode, stdout, command):
        return bt.transient(result(returncode, stdout), command in bt.IDEMPOTENT)

    def test_a_full_sandbox_can_be_passed_over_only_during_acquire(self):
        full = json.dumps({"exitCode": 1, "stderr": "OSError: [Errno 28] No space left on device: 'claim'"})
        denied = json.dumps({"exitCode": 1, "stderr": "Permission denied"})
        self.fake([result(0, full), result(0, full), result(0, denied)])
        self.assertEqual(bt.quick("vm", "acquire", "token")[0], bt.UNAVAILABLE)
        self.assertEqual(bt.quick("vm", "release", "token")[0], 1)
        self.assertEqual(bt.quick("vm", "acquire", "token")[0], 1)

    def test_only_calls_that_never_ran_or_repeat_safely_are_transient(self):
        self.assertTrue(self.transient(1, TLS, "list"))
        self.assertTrue(self.transient(bt.LAUNCH_FAILED, "", "resume"))
        self.assertTrue(self.transient(-1073741502, "", "exec"))
        self.assertTrue(self.transient(1, LOST, "info"))
        self.assertTrue(self.transient(1, '{"event":"error","status":503}', "extend"))
        self.assertTrue(self.transient(1, NOT_READY, "info"))
        self.assertFalse(self.transient(1, NOT_READY, "resume"))
        for command in ("new", "resume", "exec", "snapshot"):
            self.assertFalse(self.transient(1, TLS, command), command)
        self.assertFalse(self.transient(1, '{"code":"snapshot_not_found","event":"error","status":404}', "info"))

    def test_never_repeats_a_create_whatever_it_reported(self):
        for stdout in (TLS, '{"event":"created","id":"bx_1"}\n' + TLS, '{"event":"crea\n' + TLS):
            self.runs.clear()
            self.fake([result(1, stdout)])
            outcome, _ = bt.boat("new", "--from", bt.SNAPSHOT, check=False)
            self.assertEqual((outcome.returncode, len(self.runs)), (1, 1), stdout)

    def test_retries_a_dropped_connection_then_succeeds(self):
        self.fake([result(1, TLS), result(1, TLS), result(0, '{"sandboxes":[]}')])
        outcome, events = bt.boat("list", "--all")
        self.assertEqual((outcome.returncode, events, len(self.runs)), (0, [{"sandboxes": []}], 3))

    def test_never_repeats_a_create_whose_reply_was_lost(self):
        self.fake([result(1, LOST)])
        with self.assertRaises(bt.Failure):
            bt.boat("new", "--from", bt.SNAPSHOT)
        self.assertEqual(len(self.runs), 1)

    def test_gives_up_after_the_last_wait(self):
        self.fake([result(1, TLS)] * (len(bt.RETRY_SECONDS) + 1))
        with self.assertRaises(bt.Failure):
            bt.boat("info", "a")
        self.assertEqual(len(self.runs), len(bt.RETRY_SECONDS) + 1)

    def test_reattaching_after_a_drop_neither_repeats_nor_loses_output(self):
        first = Attach([{"type": "attached"}, {"type": "stdout", "data": "one\n", "nextOffset": 4}, {"type": "stderr", "data": "\u00e9\n", "nextOffset": 3}], 1)
        second = Attach([
            {"type": "attached"},
            {"type": "stdout", "data": "one\ntwo\n", "nextOffset": 8},
            {"type": "stderr", "data": "\u00e9\nx\n", "nextOffset": 5},
            {"type": "exit", "exitCode": 7, "signal": None, "status": "exited"},
        ], 7)
        self.fake([result(0, '{"pid":42,"processId":42}')], [first, second])
        shown, errors = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(shown), contextlib.redirect_stderr(errors):
            self.assertEqual(bt.remote("a", "check", "t")[0], 7)
        self.assertEqual((shown.getvalue(), errors.getvalue()), ("one\ntwo\n", "\u00e9\nx\n"))
        self.assertIn("--detach", self.runs[0])
        self.assertEqual([command[-1] for command in self.attaches], ["42", "42"])

    def test_undecodable_output_is_kept_whole_and_never_cut(self):
        lossy = {"type": "stdout", "data": "AB\ufffdCD\n", "nextOffset": 6}
        exit = {"type": "exit", "exitCode": 0, "signal": None, "status": "exited"}
        self.fake([result(0, '{"pid":1}')], [Attach([{"type": "attached"}, lossy, exit], 0)])
        shown = io.StringIO()
        with contextlib.redirect_stdout(shown):
            self.assertEqual(bt.remote("a", "check", "t")[0], 0)
        self.assertEqual(shown.getvalue(), "AB\ufffdCD\n")
        first = Attach([{"type": "attached"}, {"type": "stdout", "data": "AB", "nextOffset": 2}], 1)
        self.fake([result(0, '{"pid":2}')], [first, Attach([{"type": "attached"}, lossy, exit], 0)])
        shown = io.StringIO()
        with contextlib.redirect_stdout(shown):
            self.assertEqual(bt.remote("a", "check", "t")[0], 0)
        self.assertEqual(shown.getvalue(), "ABAB\ufffdCD\n")
        self.assertTrue(any("repeat" in line for line in self.said))

    def test_interrupting_stops_the_remote_job(self):
        self.fake([result(0, '{"pid":42}'), result(0), result(0, '{"pid":42,"running":false}')], [Attach([{"type": "attached"}], None, interrupt=True)])
        with self.assertRaises(KeyboardInterrupt):
            bt.remote("a", "check", "t")
        self.assertIn(["--kill", "42"], [command[-2:] for command in self.runs])
        self.assertTrue(self.attaches and self.runs[-1][-2:] == ["--status", "42"])
        self.assertFalse(any("may still be running" in line for line in self.said))

    def test_a_stop_that_cannot_run_keeps_the_interrupt(self):
        def unlaunchable(command):
            raise OSError("insufficient system resources")

        self.fake([result(0, '{"pid":42}'), unlaunchable], [Attach([{"type": "attached"}], None, interrupt=True)])
        with self.assertRaises(KeyboardInterrupt):
            bt.remote("a", "check", "t")
        self.assertTrue(any("could not stop Boat job 42" in line for line in self.said))

    def test_a_status_error_is_not_taken_as_stopped(self):
        error = result(1, '{"event":"error","error":"could not reach the Boat API"}')
        self.fake([result(0, '{"pid":42}'), result(0)] + [error] * 16, [Attach([{"type": "attached"}], None, interrupt=True)])
        with self.assertRaises(KeyboardInterrupt):
            bt.remote("a", "check", "t")
        self.assertTrue(any("may still be running" in line for line in self.said))

    def test_ctrl_c_while_the_job_starts_still_stops_it(self):
        def started(command):
            signal.raise_signal(signal.SIGINT)
            return result(0, '{"pid":42}')

        self.fake([started, result(0), result(0, '{"pid":42,"running":false}')])
        with self.assertRaises(KeyboardInterrupt):
            bt.remote("a", "check", "t")
        self.assertEqual([command[-2:] for command in self.runs[1:]], [["--kill", "42"], ["--status", "42"]])
        self.assertEqual(self.attaches, [])

    def test_ctrl_c_is_kept_when_the_start_fails_or_names_no_job(self):
        for reply in (result(1, '{"event":"error","error":"refused"}'), result(0, "{}")):
            def started(command, reply=reply):
                signal.raise_signal(signal.SIGINT)
                return reply

            self.runs.clear()
            self.said.clear()
            self.fake([started])
            with self.assertRaises(KeyboardInterrupt):
                bt.remote("a", "check", "t")
            self.assertEqual(len(self.runs), 1)
            self.assertTrue(any("interrupted while starting" in line for line in self.said))

    def test_ctrl_c_is_kept_when_boat_exe_cannot_start(self):
        def started(command):
            signal.raise_signal(signal.SIGINT)
            raise OSError("insufficient system resources")

        self.fake([started])
        with self.assertRaises(KeyboardInterrupt):
            bt.remote("a", "check", "t")
        self.assertTrue(any("interrupted while starting" in line for line in self.said))

    def test_a_reconnect_within_one_pass_shows_the_whole_output(self):
        frames = [{"type": "attached"}, {"type": "stdout", "data": "ab", "nextOffset": 2}, {"type": "attached", "stdoutOffset": 2, "stderrOffset": 0}, {"type": "stdout", "data": "cd", "nextOffset": 4}, {"type": "exit", "exitCode": 0}]
        self.fake([result(0, '{"pid":6}')], [Attach(frames, 0)])
        shown = io.StringIO()
        with contextlib.redirect_stdout(shown):
            self.assertEqual(bt.remote("a", "check", "t")[0], 0)
        self.assertEqual(shown.getvalue(), "abcd")

    def test_a_job_boat_loses_is_waited_for_and_its_outcome_read_from_the_vm(self):
        lost = Attach([{"type": "attached"}, {"type": "exit", "exitCode": None, "signal": None, "status": "lost"}], 0)
        starting = result(0, json.dumps({"exitCode": bt.NOT_STARTED, "stdout": "", "stderr": ""}))
        running = result(0, json.dumps({"exitCode": bt.STILL_RUNNING, "stdout": "", "stderr": ""}))
        done = result(0, json.dumps({"exitCode": 0, "stdout": json.dumps({"exit": 7}), "stderr": ""}))
        self.fake([result(0, '{"pid":42}'), starting, running, done], [lost])
        code, job = bt.remote("a", "build", "t")
        self.assertEqual((code, self.runs[0][-1]), (7, job))
        self.assertEqual(len(self.attaches), 1)
        self.assertEqual([command[-2:] for command in self.runs[1:]], [["outcome", job]] * 3)

    def test_a_job_that_never_starts_leaves_no_outcome(self):
        starting = result(0, json.dumps({"exitCode": bt.NOT_STARTED, "stdout": "", "stderr": "The job has not started"}))
        lost = Attach([{"type": "attached"}, {"type": "exit", "exitCode": None, "signal": None, "status": "lost"}], 0)
        self.fake([result(0, '{"pid":42}')] + [starting] * (len(bt.RETRY_SECONDS) + 1), [lost])
        with self.assertRaises(bt.Failure):
            bt.remote("a", "check", "t")
        self.assertEqual(len(self.runs), len(bt.RETRY_SECONDS) + 2)

    def test_a_job_that_never_reports_an_exit_nor_leaves_an_outcome_fails_closed(self):
        gone = result(0, json.dumps({"exitCode": 1, "stdout": "", "stderr": "The job ended without leaving its outcome"}))
        self.fake([result(0, '{"pid":42}'), gone], [Attach([{"type": "attached"}], 1) for _ in range(len(bt.RETRY_SECONDS) + 1)])
        with self.assertRaises(bt.Failure):
            bt.remote("a", "check", "t")
        self.assertEqual(len(self.attaches), len(bt.RETRY_SECONDS) + 1)
        self.assertEqual(self.runs[-1][-2:], ["outcome", self.runs[0][-1]])

if __name__ == "__main__":
    unittest.main()
