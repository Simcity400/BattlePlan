"""Admission, crash recovery and routing for the machine-wide Cargo cap."""
from contextlib import ExitStack
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

import cargo
from local import link_release

HERE = Path(__file__).resolve()
ROOT = HERE.parents[1]


def until(ready):
    deadline = time.monotonic() + 30
    while not ready():
        if time.monotonic() >= deadline:
            raise AssertionError("timed out waiting for the slot holder")
        time.sleep(0.02)


def hold(root, name):
    with cargo.admission(root, lambda: False) as slot:
        (root / (name + ".active")).touch()
        if name == "wrapper":
            with mock.patch.object(cargo.shutil, "which", return_value=sys.executable):
                return cargo.run_local([str(HERE), "child", str(root)], slot)
        until((root / (name + ".done")).exists)
    return 0


class Slots(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.configure(1, False)

    def configure(self, cap, boat):
        with cargo.gate(self.root):
            cargo.write_json(self.root / "settings.json", {"cap": cap, "boat": boat})

    def launch(self, name):
        log = self.root / (name + ".log")
        with log.open("w") as stream:
            process = subprocess.Popen([sys.executable, str(HERE), "hold", str(self.root), name], stderr=stream)
        self.addCleanup(process.wait, 30)
        self.addCleanup(process.kill)
        return process

    def wait_line(self, name, ahead):
        log = self.root / (name + ".log")
        until(lambda: f"behind {ahead} queued" in log.read_text())
        self.assertEqual(len(log.read_text().splitlines()), 1)

    def test_fifo_across_processes_survives_a_dead_waiter_and_a_dead_holder(self):
        first = self.launch("first")
        until((self.root / "first.active").exists)
        stale = self.launch("stale")
        self.wait_line("stale", 0)
        second = self.launch("second")
        self.wait_line("second", 1)
        third = self.launch("third")
        self.wait_line("third", 2)
        stale.kill()
        stale.wait(30)
        first.kill()
        first.wait(30)
        until((self.root / "second.active").exists)
        self.assertFalse((self.root / "third.active").exists())
        (self.root / "second.done").touch()
        self.assertEqual(second.wait(30), 0)
        until((self.root / "third.active").exists)
        (self.root / "third.done").touch()
        self.assertEqual(third.wait(30), 0)

    def test_cargo_child_keeps_slot_if_wrapper_is_killed(self):
        wrapper = self.launch("wrapper")
        child = self.root / "child.active"
        until(child.exists)
        try:
            wrapper.kill()
            wrapper.wait(30)
            self.configure(1, True)
            with cargo.admission(self.root, lambda: True) as slot:
                self.assertIsNone(slot)
        finally:
            (self.root / "child.done").touch()
        with cargo.admission(self.root, lambda: False) as slot:
            self.assertIsNotNone(slot)

    @unittest.skipUnless(os.name == "nt", "Windows build artifacts")
    @mock.patch.dict(os.environ, {}, clear=True)
    def test_the_entry_point_downloads_a_spilled_build_and_preserves_local_argv(self):
        args = ["build", "--release", "-p", "collector"]
        shared = self.root / "cargo-slots"
        directories = {"--git-common-dir": self.root, "--show-toplevel": ROOT}
        with (
            mock.patch.object(cargo, "git_directory", side_effect=directories.__getitem__),
            mock.patch.object(Path, "cwd", return_value=ROOT),
        ):
            cargo.main(["config", "cap", "1"])
            cargo.main(["config", "boat", "on"])
            with cargo.admission(shared, lambda: False), mock.patch.object(cargo.subprocess, "call", return_value=7) as call:
                self.assertEqual(cargo.main(["--portable", *args]), 7)
                self.assertEqual(call.call_args.args[0],
                                 [sys.executable, str(ROOT / "tools/boat.py"), *args, "--out", str(ROOT / "target/release")])
                dev = ["build", "--profile", "dev-app", "-p", "app-dev", "--features", "link", "--bin", "battleplan-dev"]
                with mock.patch.object(cargo, "DEV_APP_PATIENCE", 0):
                    self.assertEqual(cargo.main(dev), 7)
                self.assertEqual(call.call_args.args[0],
                                 [sys.executable, str(ROOT / "tools/boat.py"), *dev, "--out", str(ROOT / "target/dev-app")])
            cargo.main(["config", "boat", "off"])
            with mock.patch.object(cargo, "run_local", return_value=3) as local:
                self.assertEqual(cargo.main(args), 3)
                self.assertEqual(local.call_args.args[0], args)

    @unittest.skipUnless(os.name == "nt", "Windows build artifacts")
    @mock.patch.dict(os.environ, {}, clear=True)
    def test_a_dev_build_waits_for_a_local_slot_before_it_overflows(self):
        shared = self.root / "cargo-slots"
        directories = {"--git-common-dir": self.root, "--show-toplevel": ROOT}
        dev = ["build", "--profile", "dev-app", "-p", "app-dev", "--features", "link", "--bin", "battleplan-dev"]
        with (
            mock.patch.object(cargo, "git_directory", side_effect=directories.__getitem__),
            mock.patch.object(Path, "cwd", return_value=ROOT),
            mock.patch.object(cargo, "DEV_APP_PATIENCE", 0.6),
        ):
            cargo.main(["config", "cap", "4"])
            cargo.main(["config", "boat", "on"])
            with (
                cargo.admission(shared, lambda: False, heavy=True),
                ExitStack() as held,
                mock.patch.object(cargo, "time") as clock,
                mock.patch.object(cargo.subprocess, "call", return_value=0) as call,
                mock.patch.object(cargo, "run_local", return_value=0) as local,
            ):
                held.enter_context(cargo.admission(shared, lambda: False, heavy=True))
                clock.monotonic.return_value = 0

                def advance(seconds):
                    self.assertLess(clock.monotonic.return_value, cargo.DEV_APP_PATIENCE)
                    clock.monotonic.return_value += seconds

                clock.sleep.side_effect = advance
                self.assertEqual(cargo.main(["--portable", "build", "--release", "-p", "collector"]), 0)
                clock.sleep.assert_not_called()
                self.assertEqual(call.call_args.args[0][-1], str(ROOT / "target/release"))

                self.assertEqual(cargo.main(dev), 0)
                self.assertGreaterEqual(clock.monotonic.return_value, cargo.DEV_APP_PATIENCE)
                self.assertEqual(call.call_args.args[0][-1], str(ROOT / "target/dev-app"))
                local.assert_not_called()

                def release_slot(_seconds):
                    held.close()
                    clock.sleep.side_effect = AssertionError("a local slot is available")

                call.reset_mock()
                clock.sleep.side_effect = release_slot
                self.assertEqual(cargo.main(dev), 0)
                call.assert_not_called()
                self.assertEqual(local.call_args.args[0], dev)

    @unittest.skipUnless(os.name == "nt", "Windows build artifacts")
    @mock.patch.dict(os.environ, {}, clear=True)
    def test_a_build_boat_could_not_take_waits_for_a_local_slot(self):
        shared = self.root / "cargo-slots"
        directories = {"--git-common-dir": self.root, "--show-toplevel": ROOT}
        args = ["build", "--release", "-p", "collector"]
        with (
            mock.patch.object(cargo, "git_directory", side_effect=directories.__getitem__),
            mock.patch.object(Path, "cwd", return_value=ROOT),
        ):
            cargo.main(["config", "cap", "1"])
            cargo.main(["config", "boat", "on"])
            for unavailable in (2, 75):
                with self.subTest(boat_exit=unavailable):
                    held = cargo.admission(shared, lambda: False)
                    held.__enter__()

                    def boat(_command):
                        held.__exit__(None, None, None)
                        return unavailable

                    with mock.patch.object(cargo.subprocess, "call", side_effect=boat) as call, \
                            mock.patch.object(cargo, "run_local", return_value=5) as local:
                        self.assertEqual(cargo.main(["--portable", *args]), 5)
                    call.assert_called_once()
                    self.assertEqual(local.call_args.args[0], args)

    def test_cap_reduction_counts_existing_holders_until_they_finish(self):
        self.configure(2, True)
        with cargo.admission(self.root, lambda: True) as first:
            self.assertIsNotNone(first)
            with cargo.admission(self.root, lambda: True) as second:
                self.assertIsNotNone(second)
                self.configure(1, True)
            with cargo.admission(self.root, lambda: True) as overflow:
                self.assertIsNone(overflow)
        with cargo.admission(self.root, lambda: True) as released:
            self.assertIsNotNone(released)

    def test_heavy_builds_leave_local_slots_open_for_light_builds(self):
        self.configure(4, True)
        with (
            cargo.admission(self.root, lambda: True, heavy=True) as first_heavy,
            cargo.admission(self.root, lambda: True, heavy=True) as second_heavy,
        ):
            self.assertIsNotNone(first_heavy)
            self.assertIsNotNone(second_heavy)
            with cargo.admission(self.root, lambda: True, heavy=True) as third_heavy:
                self.assertIsNone(third_heavy)
            with cargo.admission(self.root, lambda: True, heavy=False) as light:
                self.assertIsNotNone(light)

    def test_light_builds_use_open_slots_when_heavy_cap_is_full_and_respect_total_cap(self):
        shared = self.root / "cargo-slots"
        directories = {"--git-common-dir": self.root, "--show-toplevel": ROOT}
        with (
            mock.patch.object(cargo, "git_directory", side_effect=directories.__getitem__),
            mock.patch.object(Path, "cwd", return_value=ROOT),
        ):
            self.assertEqual(cargo.settings(shared), {"cap": 4, "boat": False, "boat_heavy": 5, "boat_light": 10})
            cargo.main(["config", "boat", "heavy", "3"])
            cargo.main(["config", "boat", "light", "7"])
            self.assertEqual(cargo.settings(shared), {"cap": 4, "boat": False, "boat_heavy": 3, "boat_light": 7})
            with self.assertRaises(SystemExit):
                cargo.main(["config", "boat", "heavy", "0"])
            cargo.main(["config", "cap", "4"])
            cargo.main(["config", "boat", "off"])
            with (
                cargo.admission(shared, lambda: False, heavy=True),
                cargo.admission(shared, lambda: False, heavy=True),
                mock.patch.object(cargo, "run_local", return_value=0) as local,
            ):
                self.assertEqual(cargo.main(["clippy", "-p", "replay", "--no-deps"]), 0)
                self.assertEqual(local.call_args.args[0], ["clippy", "-p", "replay", "--no-deps"])
                self.assertIsNotNone(local.call_args.args[1], "light commands hold a real slot so total concurrency stays bounded")
            with (
                cargo.admission(shared, lambda: False, heavy=True),
                cargo.admission(shared, lambda: False, heavy=True),
                cargo.admission(shared, lambda: False, heavy=False),
                cargo.admission(shared, lambda: False, heavy=False),
            ):
                cargo.main(["config", "boat", "on"])
                with cargo.admission(shared, lambda: True, heavy=False) as fifth:
                    self.assertIsNone(fifth, "a fifth concurrent command overflows the 4-slot cap")

    def test_heavy_profile_classification(self):
        for args in (
            ["build", "--release", "-p", "app-shell"],
            ["build", "-r", "-p", "collector"],
            ["build", "--profile", "dev-app", "-p", "app-dev"],
            ["build", "--profile=dev-app", "-p", "app-dev"],
            ["build", "--profile=release-lto", "-p", "app-shell"],
        ):
            with self.subTest(heavy=args):
                self.assertTrue(cargo.is_heavy_build(args))
        for args in (
            ["clippy", "-p", "app-shell", "--all-targets", "--no-deps"],
            ["test", "-p", "app-ui", "frame::"],
            ["test", "-p", "replay", "--", "--release"],
            ["build", "-p", "collector"],
        ):
            with self.subTest(light=args):
                self.assertFalse(cargo.is_heavy_build(args))

    def test_config_install_delegates_to_the_shared_scheduler_and_uninstall_removes_it(self):
        shared = self.root / "cargo-slots"
        directories = {"--git-common-dir": self.root, "--show-toplevel": ROOT}
        with (
            mock.patch.object(cargo, "git_directory", side_effect=directories.__getitem__),
            mock.patch.dict(os.environ, {}, clear=False),
        ):
            os.environ.pop("BATTLEPLAN_CARGO_LOCAL", None)
            self.assertIsNone(cargo.load_installed(shared))
            self.assertEqual(cargo.main(["config", "install"]), 0)
            installed = shared / "cargo.py"
            self.assertTrue(installed.is_file())
            loaded = cargo.load_installed(shared)
            self.assertIsNotNone(loaded)
            self.assertEqual(Path(loaded.__file__).resolve(), installed.resolve())
            self.assertEqual(loaded.boat_script(), (shared / "tools" / "boat.py").resolve())
            self.assertTrue((shared / "tools" / "ci.py").is_file())
            self.assertFalse((shared / "tools" / "boat_test.py").exists())
            self.assertEqual(cargo.main(["config", "install"]), 0)
            self.assertEqual(sorted(path.name for path in shared.iterdir() if path.name.startswith("tools")), ["tools"])
            installed.write_text("def main(args):\n    return 42 if args == ['clippy'] else 1\n", encoding="utf-8")
            self.assertEqual(cargo.main(["clippy"]), 42)
            self.assertEqual(cargo.main(["config", "uninstall"]), 0)
            self.assertFalse(installed.exists())
            self.assertFalse((shared / "tools").exists())
            self.assertIsNone(cargo.load_installed(shared))


class Routing(unittest.TestCase):
    @mock.patch.dict(os.environ, {}, clear=True)
    def test_eligible_commands_and_commands_that_need_local_state(self):
        cases = [
            (["clippy", "-p", "collector", "--no-deps"], False, True),
            (["run", "--release", "-p", "app-shell"], True, False),
            (["rustc", "-p", "recorder"], True, False),
            (["test", "-p", "dataset"], True, False),
            (["test", "-p", "dataset", "--", "bank"], False, os.name == "nt"),
            (["test", "-p", "dataset", "--", "bank"], True, os.name == "nt"),
            (["clippy", "-p", "dataset", "--", "-Dwarnings"], False, True),
            (["build", "--release", "-p", "app-shell", "--bin", "battleplan"], False, os.name == "nt"),
            (["build", "--release", "-p", "collector"], True, os.name == "nt"),
            (["build", "-p", "collector"], True, False),
            (["build", "--release", "-p", "collector", "--message-format=json"], True, False),
            (["build", "--profile", "dev-app", "-p", "app-dev", "--features", "link", "--bin", "battleplan-dev"], False, os.name == "nt"),
            (["build", "--offline", "--profile", "dev-app", "-p", "app-dev", "--features", "link", "--bin", "battleplan-dev"], False, os.name == "nt"),
            (["build", "--profile", "dev", "-p", "app-dev", "--bin", "battleplan-dev"], False, False),
        ]
        for args, portable, expected in cases:
            with self.subTest(args=args):
                self.assertEqual(cargo.spillable(args, ROOT, portable), expected)

    def test_a_build_overflows_into_the_folder_cargo_gives_its_profile(self):
        for args, folder in [
            (["build", "-p", "collector"], "debug"),
            (["build", "--release", "-p", "collector"], "release"),
            (["build", "-r", "-p", "collector"], "release"),
            (["build", "--profile", "dev-app", "-p", "app-dev"], "dev-app"),
            (["build", "--profile=release-lto", "-p", "app-shell"], "release-lto"),
            (["build", "--profile", "test", "-p", "app-shell"], "debug"),
            (["build", "-p", "app-shell", "--", "--release"], "debug"),
        ]:
            with self.subTest(args=args):
                self.assertEqual(cargo.profile_folder(args), folder)

    def test_incremental_release_defaults_apply_only_to_local_builds_and_runs(self):
        target = self.enterContext(tempfile.TemporaryDirectory())
        env = {"CARGO_TARGET_DIR": target}
        for command in (["build", "--release"], ["b", "-r"], ["run", "--profile", "release"],
                        ["r", "--profile=release", "--", "--config"]):
            with self.subTest(command=command):
                self.assertEqual(cargo.release_defaults(command, env, windows=False),
                                 {"CARGO_INCREMENTAL": "1", "MBX_SHARED_INCREMENTAL": "1"})
        for command in (["build"], ["build", "--profile", "dev-app"], ["build", "--profile=release-lto"],
                        ["run", "--", "--release"], ["test", "--release"], ["build", "--release", "--config", "local.toml"]):
            with self.subTest(command=command):
                self.assertEqual(cargo.release_defaults(command, env, windows=True), {})
        for name in ("GITHUB_ACTIONS", "CI", "BATTLEPLAN_VERSION", "CARGO_INCREMENTAL", "CARGO_BUILD_INCREMENTAL", "CARGO_PROFILE_RELEASE_INCREMENTAL",
                     "MBX_INCREMENTAL", "MBX_LEARNED_INCREMENTAL", "MBX_EAGER_INCREMENTAL", "MBX_SHARED_INCREMENTAL"):
            with self.subTest(name=name):
                self.assertEqual(cargo.release_defaults(["build", "--release"], {**env, name: "0"}, windows=False), {})

        Path(target, "release").mkdir()
        Path(target, "release", "battleplan-cli.d").touch()
        build = ["build", "--release", "-p", "app-shell"]
        self.assertIn("MBX_SHARED_INCREMENTAL", cargo.release_defaults(build, env, windows=True))
        Path(target, "release", "build", "app-shell").mkdir(parents=True)
        Path(target, "release", "battleplan.d").touch()
        warm = cargo.release_defaults(build, env, windows=True)
        self.assertNotIn("MBX_SHARED_INCREMENTAL", warm)
        self.assertEqual(warm["MBX_EAGER_INCREMENTAL"], "1")
        self.assertEqual(warm["CARGO_INCREMENTAL"], "1")
        self.assertEqual(warm["__CARGO_TEST_FORCE_ARGFILE"], "1")
        self.assertEqual(warm["BATTLEPLAN_LOCAL_RELEASE"], "1")
        for overrides in ({"CARGO_PROFILE_RELEASE_STRIP": "none"}, {"BATTLEPLAN_LOCAL_RELEASE": "0"},
                          {"RUSTFLAGS": "-Cdebuginfo=1"}, {"CI": "true"}, {"BATTLEPLAN_VERSION": "1.0"}):
            self.assertNotIn("BATTLEPLAN_LOCAL_RELEASE", cargo.release_defaults(build, {**env, **overrides}, windows=True))
        custom = {**env, "RUSTFLAGS": "@flags", "CARGO_INCREMENTAL": "0"}
        self.assertEqual(cargo.release_defaults(build, custom, windows=True), {})
        for wrapper in ("RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER"):
            self.assertNotIn("__CARGO_TEST_FORCE_ARGFILE", cargo.release_defaults(build, {**env, wrapper: "custom"}, windows=True))

    def test_release_warmth_follows_the_selected_binaries_and_target(self):
        target = Path(self.enterContext(tempfile.TemporaryDirectory()))
        env = {"CARGO_TARGET_DIR": str(target)}
        triple = "x86_64-pc-windows-msvc"
        build = ["build", "--release", "--bin=battleplan"]
        (target / "release").mkdir()
        (target / "release/battleplan-cli.d").touch()
        for selection in ([], ["--bins"], ["--workspace"], ["--all"], ["--bins", "--bin=battleplan-cli"]):
            with self.subTest(selection=selection):
                defaults = cargo.release_defaults(["build", "--release", *selection], env, windows=False)
                self.assertEqual(defaults, {"CARGO_INCREMENTAL": "1", "MBX_SHARED_INCREMENTAL": "1"})
        self.assertFalse(cargo.release_built(build, env))
        (target / "release/battleplan.d").touch()
        self.assertTrue(cargo.release_built(build, env))
        self.assertFalse(cargo.release_built([*build, "--target", triple], env))
        self.assertFalse(cargo.release_built(build, {**env, "CARGO_BUILD_TARGET": triple}))
        (target / triple / "release").mkdir(parents=True)
        (target / triple / "release/battleplan.d").touch()
        self.assertTrue(cargo.release_built([*build, f"--target={triple}"], env))
        self.assertFalse(cargo.release_built([*build, "--target", triple, "--bin", "battleplan-cli"], env))
        package = ["build", "--release", "-p", "app-shell"]
        (target / "release/.fingerprint/app-shell-tools-0123456789abcdef").mkdir(parents=True)
        self.assertFalse(cargo.release_built(package, env))
        (target / "release/.fingerprint/app-shell-0123456789abcdef").mkdir()
        self.assertTrue(cargo.release_built(package, env))

    def test_incremental_link_is_specific_to_the_local_desktop_target(self):
        build = ["build", "--release", "-p", "app-shell", "--bin", "battleplan"]
        local = ["--local", *build, "--timings"]
        routed = cargo.release_link(local, {})
        self.assertEqual(routed[:-3], ["--local", "rustc", *build[1:], "--timings"])
        self.assertEqual(routed[-3:-1], ["--", "-Clinker-flavor=msvc"])
        self.assertTrue(routed[-1].endswith("link-release.cmd"))
        for other in (build, ["--local", "build", "-r", "--bin=battleplan"], [*local, "--bins"],
                      [*local, "--target=x86_64-unknown-linux-gnu"], [*local, "--bin", "battleplan-cli"],
                      [*local, "--features=link"], [*local, "--lib"]):
            with self.subTest(command=other):
                self.assertEqual(cargo.release_link(other, {}), other)
        for key in ("CARGO_BUILD_TARGET", "CARGO_PROFILE_RELEASE_DEBUG", "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER"):
            self.assertEqual(cargo.release_link(local, {key: "custom"}), local)
        for target in ("gnu", "gnullvm"):
            self.assertEqual(cargo.release_link(local, {"RUSTUP_TOOLCHAIN": f"1.100.1-x86_64-pc-windows-{target}"}), local)
        self.assertEqual(cargo.release_link(local, {"RUSTUP_TOOLCHAIN": "stable-x86_64-pc-windows-msvc"}), routed)

    def test_incremental_link_replaces_only_changed_objects_and_recovers_after_an_interruption(self):
        folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        archive = folder / "libapp_runtime-abcd.rlib"
        sibling = folder / "libapp_ui-1234.rlib"
        inputs = [str(archive), str(sibling)]

        def member(name, data):
            header = f"{name:<16}{'':32}{len(data):<10}\x60\n".encode()
            return header + data + (b"\n" if len(data) % 2 else b"")

        def update(value, second=b"b.rcgu.o", *, both=False):
            names = member("//", b"a.rcgu.o\0" + second + b"\0")
            archive.write_bytes(b"!<arch>\n" + names + member("/0", b"first") + member("/9", value))
            if both:
                sibling.write_bytes(archive.read_bytes())
            return link_release.prepare(inputs, folder)

        self.assertEqual(update(b"old", both=True)[:2], inputs)
        self.assertEqual(update(b"merge", both=True)[:2], inputs)
        self.assertEqual(link_release.prepare(inputs, folder)[:2], inputs)
        first, second = [folder / name for name in update(b"first edit")[:2]]
        self.assertEqual(first.read_bytes(), b"first")
        self.assertEqual(second.read_bytes(), b"first edit")
        os.utime(first, (100, 100))
        stamp = first.stat().st_mtime_ns
        self.assertEqual(update(b"old")[:3], [first.name, second.name, str(sibling)])
        self.assertEqual(first.stat().st_mtime_ns, stamp)
        self.assertEqual(second.read_bytes(), b"old")
        for _ in range(2):
            self.assertEqual(link_release.prepare(inputs, folder)[:3], [first.name, second.name, str(sibling)])

        (folder / "inputs.json").replace(folder / "inputs.pending")
        second.write_bytes(b"incomplete")
        self.assertEqual(link_release.prepare(inputs, folder)[:2], inputs)
        self.assertEqual(update(b"retrying", both=True)[:2], inputs)
        self.assertEqual(update(b"fixed", both=True)[:2], [first.name, second.name])
        self.assertEqual(second.read_bytes(), b"fixed")
        pair = [first.name, second.name, "libapp_ui-1234-0.obj", "libapp_ui-1234-1.obj"]
        self.assertEqual(link_release.prepare(inputs, folder)[:4], pair)
        self.assertEqual(link_release.prepare(inputs, folder)[:2], inputs)
        self.assertEqual(update(b"one")[:3], [first.name, second.name, str(sibling)])
        self.assertEqual(update(b"second edit")[:3], [first.name, second.name, str(sibling)])
        sibling.write_bytes(archive.read_bytes())
        self.assertEqual(link_release.prepare(inputs, folder)[:4], pair)
        self.assertEqual((folder / pair[3]).read_bytes(), b"second edit")
        self.assertEqual(update(b"back to the first")[:4], pair)
        self.assertEqual(update(b"still the first")[:4], pair)
        for _ in range(2):
            self.assertEqual(link_release.prepare(inputs, folder)[:4], pair)
        update(b"both again", both=True)
        for _ in range(2):
            self.assertEqual(link_release.prepare(inputs, folder)[:4], pair)
        self.assertEqual(update(b"another edit")[:2], [first.name, second.name])
        self.assertEqual(update(b"native", b"external.o")[0], str(archive))

    def test_incremental_link_keeps_native_objects_distinct_and_retries_unsupported_inputs(self):
        folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        native = [str(folder / directory / "part.o") for directory in ("a", "b")]
        self.assertEqual(link_release.prepare(native, folder)[:2], native)
        response = folder / "link.rsp"
        response.write_text(f'"/OUT:{folder / "battleplan.exe"}"\n"/DEBUG:NONE"\n"relative.o"\n', encoding="utf-16")
        original = ["@" + str(response)]
        with mock.patch.object(link_release.shutil, "which", return_value="link.exe"), \
                mock.patch.object(link_release.subprocess, "call", return_value=7) as call, \
                mock.patch.object(sys, "stderr"):
            self.assertEqual(link_release.main(original), 7)
            call.assert_called_once_with(["lld-link.exe", *original])

    @mock.patch.dict(os.environ, {}, clear=True)
    def test_release_settings_reach_an_installed_scheduler_for_only_one_command(self):
        seen = []

        def installed(args):
            seen.append((args, os.environ.copy()))
            return 7

        with tempfile.TemporaryDirectory() as folder, \
                mock.patch.object(cargo, "git_directory", return_value=Path(folder)), \
                mock.patch.object(cargo, "load_installed", return_value=mock.Mock(main=installed)):
            os.environ["CARGO_TARGET_DIR"] = folder
            build = ["--local", "build", "-p", "collector", "--release"]
            self.assertEqual(cargo.main(build), 7)
            self.assertEqual(seen[0][0], build)
            self.assertEqual(seen[0][1]["CARGO_INCREMENTAL"], "1")
            self.assertEqual(seen[0][1]["MBX_SHARED_INCREMENTAL"], "1")
            self.assertEqual(dict(os.environ), {"CARGO_TARGET_DIR": folder})

    @mock.patch.dict(os.environ, {}, clear=True)
    def test_only_a_warm_desktop_link_defers_automatic_collection(self):
        target = Path(self.enterContext(tempfile.TemporaryDirectory()))
        os.environ["CARGO_TARGET_DIR"] = str(target)
        command = ["build", "--release", "-p", "app-shell", "--bin", "battleplan"]
        defaults = cargo.release_defaults

        def windows(args, env):
            return defaults(args, env, windows=True)

        with mock.patch.object(cargo, "git_directory", return_value=target), \
                mock.patch.object(cargo, "release_defaults", windows), \
                mock.patch.object(cargo, "schedule", lambda *_: os.environ.get("MBX_GC_AUTO")):
            self.assertIsNone(cargo.main(["--local", *command]))
            (target / "release/build/app-shell").mkdir(parents=True)
            (target / "release/battleplan.d").touch()
            self.assertIsNone(cargo.main(command))
            self.assertEqual(cargo.main(["--local", *command]), "false")
            self.assertNotIn("MBX_GC_AUTO", os.environ)
            os.environ["MBX_GC_AUTO"] = "true"
            self.assertEqual(cargo.main(["--local", *command]), "true")
            self.assertEqual(os.environ["MBX_GC_AUTO"], "true")

    def test_a_local_test_run_gets_the_pinned_shader_compiler_ci_gives_it(self):
        import ci
        named = {ci.SHADER_COMPILER_ENV: "already"}
        with mock.patch.object(ci, "fetch_shader_compiler", return_value=0) as fetch:
            self.assertIsNone(cargo.shader_compiler(["clippy", "-p", "app-shell"], {}))
            self.assertIsNone(cargo.shader_compiler(["test", "-p", "app-shell"], named))
            fetch.assert_not_called()
            staged = cargo.shader_compiler(["test", "-p", "app-shell"], {"CARGO_TARGET_DIR": "somewhere"})
            self.assertEqual(staged, (Path("somewhere") / "shader-compiler").resolve())
            self.assertEqual(fetch.call_args.args[0], staged)
        with mock.patch.object(ci, "fetch_shader_compiler", return_value=3), self.assertRaises(SystemExit):
            cargo.shader_compiler(["test"], {})

    def test_a_local_windows_test_of_app_shell_links_the_dev_dylibs_and_nothing_else_is_rewritten(self):
        plain = ["test", "-p", "app-shell", "--test", "integration", "--", "name"]
        here = Path(cargo.__file__).resolve().parents[1]
        self.assertEqual(cargo.linked_test(plain, environ={}, windows=True, start=here), ["test", *cargo.TEST_LINK, *plain[1:]])
        with tempfile.TemporaryDirectory() as older:
            Path(older, "Cargo.toml").write_text("[workspace]\n", encoding="utf-8")
            self.assertEqual(cargo.linked_test(plain, environ={}, windows=True, start=Path(older)), plain, "a checkout from before the profile is left alone")
        for environ, windows, args in [({}, False, plain), ({"GITHUB_ACTIONS": "true"}, True, plain), ({cargo.STATIC_TESTS_ENV: "1"}, True, plain),
                                       ({}, True, ["test", "-p", "app-shell", "--release"]), ({}, True, ["test", "-p", "dataset"]),
                                       ({}, True, ["nextest", "run", "-p", "app-shell"])]:
            with self.subTest(environ=environ, windows=windows, args=args):
                self.assertEqual(cargo.linked_test(args, environ=environ, windows=windows, start=here), args)

    def test_the_shader_compiler_reaches_an_installed_scheduler_that_knows_nothing_of_it(self):
        import ci
        seen = []
        older = mock.Mock(main=lambda args: seen.append((args, os.environ.get(ci.SHADER_COMPILER_ENV))) or 0)
        with tempfile.TemporaryDirectory() as folder, \
                mock.patch.dict(os.environ, {"CARGO_TARGET_DIR": folder, cargo.STATIC_TESTS_ENV: "1"}), \
                mock.patch.object(ci, "fetch_shader_compiler", return_value=0), \
                mock.patch.object(cargo, "recorder_build", return_value=None), \
                mock.patch.object(cargo, "git_directory", return_value=Path(folder)), \
                mock.patch.object(cargo, "load_installed", return_value=older):
            os.environ.pop(ci.SHADER_COMPILER_ENV, None)
            self.assertEqual(cargo.main(["--local", "test", "-p", "app-shell"]), 0)
            self.assertEqual(seen, [(["--local", "test", "-p", "app-shell"], str((Path(folder) / "shader-compiler").resolve()))])
            os.environ.pop(ci.SHADER_COMPILER_ENV, None)
            seen.clear()
            self.assertEqual(cargo.main(["clippy", "-p", "app-shell"]), 0)
            self.assertEqual(seen, [(["clippy", "-p", "app-shell"], None)])

    def test_a_windows_test_run_of_the_app_builds_the_recorder_its_dev_tools_start(self):
        import ci
        build = list(ci.RECORDER_BUILD[1:])
        target = {"CARGO_TARGET_DIR": "somewhere"}
        debug, release = (Path("somewhere") / "debug").resolve(), (Path("somewhere") / "release").resolve()
        self.assertEqual(cargo.recorder_build(["test", "-p", "app-shell", "--", "dev_finalize"], target, windows=True), (build, debug))
        self.assertEqual(cargo.recorder_build(["test", "--package=app-shell", "--release"], target, windows=True), ([*build, "--profile", "release"], release))
        self.assertEqual(cargo.recorder_build(["test", "--workspace"], target, windows=True), (build, debug))
        self.assertEqual(cargo.recorder_build(["test"], target, windows=True), (build, debug))
        self.assertEqual(cargo.recorder_build(["t", "-p", "app-shell", "a_recorder_stopped"], target, windows=True), (build, debug))
        self.assertEqual(cargo.recorder_build(["nextest", "run", "--profile", "hosted", "-p", "app-shell", "a_recorder_stopped"], target, windows=True),
                         (build, debug), "nextest's --profile picks its runner's settings, not the target folder")
        self.assertEqual(cargo.recorder_build(["nextest", "r", "--cargo-profile", "release", "-p", "app-shell"], target, windows=True),
                         ([*build, "--profile", "release"], release))
        self.assertEqual(cargo.recorder_build(["nextest", "run", "--workspace", "--release"], target, windows=True), ([*build, "--profile", "release"], release))
        self.assertIsNone(cargo.recorder_build(["nextest", "list", "-p", "app-shell"], target, windows=True))
        for args, environ, windows in [(["test", "-p", "app-shell"], target, False), (["test", "-p", "dataset", "--", "-p", "app-shell"], target, True),
                                       (["clippy", "-p", "app-shell"], target, True), (["test", "-p", "app-shell"], {ci.RECORDER_DIR_ENV: "named"}, True)]:
            with self.subTest(args=args, environ=environ, windows=windows):
                self.assertIsNone(cargo.recorder_build(args, environ, windows=windows))

    def test_an_app_test_builds_its_recorder_in_its_own_turn_and_an_older_installed_scheduler_still_gets_one(self):
        import ci
        build = list(ci.RECORDER_BUILD[1:])
        tests = ["test", "-p", "app-shell"]
        real, seen = cargo.recorder_build, []

        def ran(args, *_):
            seen.append((args, os.environ.get(ci.RECORDER_DIR_ENV)))
            return failing if "build" in args else 0

        with tempfile.TemporaryDirectory() as folder, \
                mock.patch.dict(os.environ, {"CARGO_TARGET_DIR": folder, cargo.STATIC_TESTS_ENV: "1"}), \
                mock.patch.object(cargo, "shader_compiler", return_value=None), \
                mock.patch.object(cargo, "recorder_build", lambda args: real(args, windows=True)), \
                mock.patch.object(cargo, "git_directory", return_value=Path(folder)), \
                mock.patch.object(cargo, "run_local", side_effect=ran), \
                mock.patch.object(cargo, "admission", wraps=cargo.admission) as turns, \
                mock.patch.object(cargo, "load_installed") as load:
            debug = str((Path(folder) / "debug").resolve())
            older = mock.Mock(spec=["main"], main=mock.Mock(side_effect=ran))
            for installed, prefix, queued in ((None, [], 1), (cargo, [], 1), (older, ["--local"], 0)):
                load.return_value = installed
                for failing in (0, 7):
                    with self.subTest(installed=installed, failing=failing):
                        os.environ.pop(ci.RECORDER_DIR_ENV, None)
                        seen.clear()
                        turns.reset_mock()
                        self.assertEqual(cargo.main(["--local", *tests]), failing)
                        wanted = [([*prefix, *build], None), ([*prefix, *tests], debug)]
                        self.assertEqual(seen, wanted[:1] if failing else wanted, "the tests do not run without the recorder they start")
                        self.assertEqual(turns.call_count, queued)

    def test_an_app_test_that_overflows_is_compiled_on_boat_without_the_dylibs_and_queues_for_no_recorder(self):
        import ci
        tests = ["test", "-p", "app-shell", "--test", "integration", "--", "name"]
        linked = [tests[0], *cargo.TEST_LINK, *tests[1:]]
        self.assertEqual(cargo.boat_command(linked), tests)
        self.assertEqual(cargo.boat_command(tests), tests)
        with tempfile.TemporaryDirectory() as folder, \
                mock.patch.object(cargo, "git_directory", return_value=ROOT), \
                mock.patch.object(Path, "cwd", return_value=ROOT), \
                mock.patch.object(cargo, "spillable", return_value=True) as spillable, \
                mock.patch.object(cargo, "run_local") as local, \
                mock.patch.object(cargo.subprocess, "call", return_value=0) as call:
            root = Path(folder)
            cargo.write_json(root / "settings.json", {"cap": 1, "boat": True})
            with cargo.admission(root, lambda: False):
                self.assertEqual(cargo.schedule(root, linked, (list(ci.RECORDER_BUILD[1:]), root)), 0)
            self.assertEqual(spillable.call_args.args[0], tests)
            self.assertEqual(call.call_args.args[0][2:], tests)
            local.assert_not_called()

    def test_clippy_changed_expands_only_touched_crates(self):
        with mock.patch.object(cargo, "changed_crates", return_value=["viewer", "widget-bars"]) as changed:
            expanded = cargo.expand_changed_clippy(["clippy", "--changed", "--base", "origin/main", "--", "-D", "warnings"], ROOT)
            changed.assert_called_once_with(ROOT, base="origin/main")
            self.assertEqual(
                expanded,
                ["clippy", "-p", "viewer", "-p", "widget-bars", "--all-targets", "--no-deps", "--", "-D", "warnings"],
            )
        with mock.patch.object(cargo, "changed_crates", return_value=[]) as changed:
            self.assertIsNone(cargo.expand_changed_clippy(["clippy", "--changed"], ROOT))
            changed.assert_called_once_with(ROOT, base="origin/main")
        self.assertEqual(
            cargo.expand_changed_clippy(["clippy", "-p", "viewer", "--no-deps"], ROOT),
            ["clippy", "-p", "viewer", "--no-deps"],
        )

    def test_changed_crates_are_those_of_every_commit_and_of_the_working_tree(self):
        with tempfile.TemporaryDirectory() as folder:
            checkout = Path(folder)

            def git(*arguments):
                subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@localhost", *arguments], cwd=checkout, check=True, capture_output=True)

            git("init", "-q", "-b", "main")
            for crate in ("first", "second", "third", "untouched"):
                (checkout / "crates" / crate).mkdir(parents=True)
                (checkout / "crates" / crate / "Cargo.toml").write_text(f'[package]\nname = "{crate}"\n', encoding="utf-8")
            git("add", "-A")
            git("commit", "-qm", "base")
            git("checkout", "-qb", "work")
            for crate in ("first", "second"):
                (checkout / "crates" / crate / "lib.rs").write_text("", encoding="utf-8")
                git("add", "-A")
                git("commit", "-qm", crate)
            (checkout / "crates" / "third" / "lib.rs").write_text("", encoding="utf-8")
            self.assertEqual(cargo.changed_crates(checkout, "main"), ["first", "second", "third"])


if __name__ == "__main__":
    if sys.argv[1:2] == ["hold"]:
        sys.exit(hold(Path(sys.argv[2]), sys.argv[3]))
    if sys.argv[1:2] == ["child"]:
        root = Path(sys.argv[2])
        (root / "child.active").touch()
        until((root / "child.done").exists)
    else:
        unittest.main()
