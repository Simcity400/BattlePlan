"""Tickets across processes and crashes, and what tools/blood.py runs and refuses: python tools/blood_test.py"""
import contextlib
import io
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import time
import types
import unittest
from unittest import mock

import blood
import accept
import machine
import tickets

HERE = Path(__file__).resolve()
ROOM = {"heavy": 1, "card": 2, "game": 1}
state, held, dead, gate = machine.game_lock, machine.GameLock, tickets.dead, tickets.gate


def until(ready):
    deadline = time.monotonic() + 120
    while not ready():
        if time.monotonic() >= deadline:
            raise AssertionError("timed out")
        time.sleep(0.02)


def deleted(path):
    """Whether a file could be deleted, which Windows refuses while a program has it open."""
    with contextlib.suppress(PermissionError):
        path.unlink()
        return True


def take(folder, kinds, name):
    return tickets.ticket(folder, kinds, name, f"job of {name}", ROOM, folder / "QUIET")


def hold(folder, name, kinds):
    """Another process: holds a ticket until NAME.done exists, or as `wrapper` runs a command that does."""
    with take(folder, kinds.split(","), name):
        if name == "wrapper":
            return tickets.run([sys.executable, str(HERE), "child", str(folder)], dict(os.environ))
        (folder / f"{name}.active").touch()
        until((folder / f"{name}.done").exists)
    return 0


def child(folder):
    (folder / "child.active").touch()
    until((folder / "child.done").exists)
    return 0


class Shared(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name).resolve()
        self.enterContext(mock.patch.dict(os.environ))
        os.environ.pop(tickets.HELD, None)


class Tickets(Shared):
    def launch(self, name, kinds="heavy"):
        with (self.folder / f"{name}.log").open("w") as log:
            process = subprocess.Popen([sys.executable, str(HERE), "hold", str(self.folder), name, kinds], stderr=log)
        self.addCleanup(process.wait, 30)
        self.addCleanup(process.kill)
        return process

    def holds(self, name):
        until((self.folder / f"{name}.active").exists)

    def waits(self, name, *reasons):
        until(lambda: all(reason in self.said(name) for reason in reasons))
        self.assertFalse((self.folder / f"{name}.active").exists())

    def said(self, name):
        return (self.folder / f"{name}.log").read_text()

    def done(self, name, process):
        (self.folder / f"{name}.done").touch()
        self.assertEqual(process.wait(30), 0)

    def test_the_queue_is_fair_and_outlives_a_dead_waiter_and_a_dead_holder(self):
        first = self.launch("first")
        self.holds("first")
        stale = self.launch("stale")
        self.waits("stale", "first holds heavy since", "`job of first`", f"pid {first.pid}")
        second = self.launch("second")
        self.waits("second", "stale waits for heavy")
        third = self.launch("third")
        self.waits("third", "second waits for heavy")
        for process in (stale, first):
            process.kill()
            process.wait(30)
        self.holds("second")
        self.assertFalse((self.folder / "third.active").exists())
        self.done("second", second)
        self.holds("third")
        self.done("third", third)
        self.assertEqual(list(self.folder.glob("*.ticket")), [])

    def test_a_command_keeps_the_ticket_when_the_tool_is_killed(self):
        wrapper = self.launch("wrapper")
        self.holds("child")
        wrapper.kill()
        wrapper.wait(30)
        after = self.launch("after")
        self.waits("after", "wrapper holds heavy")
        (self.folder / "child.done").touch()
        self.holds("after")
        self.done("after", after)

    def test_timing_has_the_computer_to_itself_and_the_next_come_after_it(self):
        light = self.launch("light", "light")
        self.holds("light")
        timing = self.launch("timing", "timing")
        self.waits("timing", "light holds light")
        late = self.launch("late", "light")
        self.waits("late", "timing waits for timing")
        self.assertFalse((self.folder / "QUIET").exists())
        self.done("light", light)
        self.holds("timing")
        self.assertIn("timing ticket of timing for `job of timing`", (self.folder / "QUIET").read_text())
        self.assertFalse((self.folder / "late.active").exists())
        self.done("timing", timing)
        self.holds("late")
        self.assertFalse((self.folder / "QUIET").exists())
        self.done("late", late)

    def test_a_quiet_file_a_dead_timing_ticket_left_is_removed(self):
        timing = self.launch("timing", "timing")
        self.holds("timing")
        timing.kill()
        timing.wait(30)
        self.assertTrue((self.folder / "QUIET").exists())
        with take(self.folder, ["light"], "next"):
            self.assertFalse((self.folder / "QUIET").exists())

    def test_a_quiet_file_made_by_hand_stops_everybody_and_stays(self):
        (self.folder / "QUIET").write_text("the lead times the drag")
        waiting = {}
        for kind in ("light", "timing"):
            waiting[kind] = self.launch(kind, kind)
            self.waits(kind, "QUIET exists (the lead times the drag)")
        self.assertTrue((self.folder / "QUIET").exists())
        (self.folder / "QUIET").unlink()
        for kind, process in waiting.items():
            self.holds(kind)
            self.done(kind, process)

    def test_a_finished_ticket_is_gone_before_anybody_else_looks(self):
        left = []

        @contextlib.contextmanager
        def watched(folder):
            with gate(folder):
                yield
                left.append(len(list(folder.glob("*.ticket"))))

        with mock.patch.object(tickets, "gate", watched), take(self.folder, ["light"], "K7"):
            self.assertEqual(left[-1], 1)
        self.assertEqual(left[-1], 0)

    def test_a_ticket_that_goes_while_it_is_read_is_finished(self):
        def goes(path):
            path.unlink()
            tickets.dead = dead
            return False

        (self.folder / "7.ticket").write_text("deleted outside the gate by an older copy of the tool")
        with mock.patch.object(tickets, "dead", goes):
            self.assertEqual(tickets.requests(self.folder), {})

    def test_a_long_wait_is_told_again(self):
        said = io.StringIO()
        with mock.patch.object(tickets.time, "monotonic", side_effect=[0, 0, 30, 61, 90, 125]), contextlib.redirect_stderr(said):
            waiting = tickets.Waiting("a card ticket")
            for _ in range(5):
                waiting.say(["K7 holds card"])
        self.assertEqual(said.getvalue().splitlines(), ["Waiting for a card ticket: K7 holds card", "Waiting for a card ticket (1 min so far): K7 holds card",
                                                        "Waiting for a card ticket (2 min so far): K7 holds card"])

    def test_kinds_have_their_own_room(self):
        def request(state, *kinds):
            return {"kinds": kinds, "state": state}

        def blocked(number, kinds, others):
            return list(tickets.in_the_way(number, kinds, others, ROOM))

        self.assertEqual(blocked(3, ["card"], {1: request("holds", "heavy"), 2: request("holds", "card")}), [])
        self.assertEqual(blocked(3, ["card"], {1: request("holds", "card"), 2: request("holds", "card")}), [1, 2])
        self.assertEqual(blocked(3, ["card", "heavy"], {1: request("holds", "heavy"), 2: request("holds", "card")}), [1])
        self.assertEqual(blocked(2, ["card"], {1: request("waits", "card", "heavy"), 3: request("waits", "card")}), [1])
        self.assertEqual(blocked(2, ["light"], {1: request("holds", "light"), 3: request("waits", "timing")}), [])

    def test_a_ticket_covers_what_runs_inside_and_refuses_a_second_one(self):
        with take(self.folder, ["card"], "outer"):
            with take(self.folder, ["light"], "inner"), take(self.folder, ["card"], "inner"):
                self.assertEqual(len(list(self.folder.glob("*.ticket"))), 1)
            with self.assertRaisesRegex(tickets.Refused, "ticket card,heavy --"), take(self.folder, ["heavy"], "inner"):
                pass
        self.assertEqual(tickets.held(), set())
        with take(self.folder, ["timing"], "outer"), take(self.folder, ["heavy", "card"], "inner"):
            self.assertTrue((self.folder / "QUIET").exists())
            (self.folder / "QUIET").write_text("the lead goes on timing")
        self.assertTrue((self.folder / "QUIET").exists(), "somebody else's file is not the ticket's to remove")

    def test_a_long_job_pauses_between_its_steps_while_a_quiet_file_made_by_hand_is_there(self):
        quiet = self.folder / "QUIET"
        with take(self.folder, ["heavy"], "ci"):
            quiet.write_text("the lead times the drag")
            with mock.patch.object(tickets.time, "sleep", side_effect=lambda _: quiet.unlink()) as slept, contextlib.redirect_stderr(io.StringIO()) as said:
                with take(self.folder, ["light"], "step"):
                    slept.assert_called_once()
        self.assertIn("Waiting for the quiet to end: ", said.getvalue())


class Tool(Shared):
    def setUp(self):
        super().setUp()
        self.tree = self.folder / "checkout" / "blood"
        (self.tree / "toolchain").mkdir(parents=True)
        for name in ("shared", "ROOT", "TREE"):
            value = {"shared": lambda: self.folder / "shared", "ROOT": self.tree.parent, "TREE": self.tree}[name]
            self.enterContext(mock.patch.object(blood, name, value))
        for name in [name for name in os.environ if name.startswith(("BATTLEPLAN_BLOOD_", "BLOOD_"))]:
            del os.environ[name]

    def write(self, path, text=""):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        return path

    def pin(self):
        """A made-up toolchain, pinned."""
        source = self.folder / "made"
        for name in ("blood-new", "build.py", "first.py", "new_side.py", "packages.py", "std/std.pack", "plain/tests.c", "win/tests.c", "stages/old"):
            self.write(source / name, name)
        self.write(self.tree / "toolchain" / "pin.toml", f'[release]\ntoolchain = "{blood.fingerprint(source)}"\n'
                                                         f'compiler = "{blood.sha256(source / "blood-new")}"\n')
        return source

    def refusal(self, *command):
        said = io.StringIO()
        with contextlib.redirect_stderr(said), contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(blood.main(list(command)), 2)
        return said.getvalue()

    def test_only_the_pinned_toolchain_is_installed_and_run(self):
        source = self.pin()
        self.assertIn("is not installed: python tools/blood.py setup", self.refusal("check"))
        self.write(source / "std" / "std.pack", "another library")
        with self.assertRaisesRegex(blood.Refused, f"holds toolchain {blood.fingerprint(source)} with compiler .*, but .* names {blood.pinned()[0]['toolchain']}"):
            blood.install(source)
        self.write(source / "std" / "std.pack", "std/std.pack")
        installed = blood.install(source)
        self.assertEqual(blood.toolchain(), installed)
        self.assertEqual(sorted(path.name for path in installed.iterdir()), sorted(blood.PARTS))
        self.assertEqual(blood.install(None), installed, "a second checkout needs no source")
        self.write(installed / "blood-new", "another compiler")
        self.assertIn("is not the pinned compiler", self.refusal("check"))

    def test_a_toolchain_from_an_address_is_held_against_the_same_pin(self):
        source, pin = self.pin(), self.tree / "toolchain" / "pin.toml"
        with self.assertRaisesRegex(blood.Refused, "Name the folder"):
            blood.install("")
        for name, held in (("other.tar.gz", "another library"), ("empty.tar.gz", None), ("right.tar.xz", "std/std.pack")):
            self.write(source / "std" / "std.pack", held or "std/std.pack")
            with tarfile.open(self.folder / name, "w:" + name.rpartition(".")[2]) as files:
                files.add(source if held else source / "stages", "toolchain-1")
        pinned = pin.read_text(encoding="utf-8")
        for name, why in (("other.tar.gz", "holds toolchain"), ("empty.tar.gz", "holds no blood")):
            pin.write_text(f'{pinned}address = "{(self.folder / name).as_uri()}"\n', encoding="utf-8")
            with self.subTest(name), self.assertRaisesRegex(blood.Refused, why):
                blood.install("")
        pin.write_text(f'{pinned}address = "{(self.folder / "right.tar.xz").as_uri()}"\n', encoding="utf-8")
        self.assertEqual(blood.install(""), blood.toolchain())

    def test_offline_setup_checks_the_archive_and_every_installed_component(self):
        source = self.pin()
        before = blood.fingerprint(source)
        executables = {"front/blood-new": "checker", "lint": "launcher", "lint-front": "reader", "blood-lint": "rules"}
        for name, content in executables.items():
            self.write(source / name, content).chmod(0o755)
        pin = self.tree / "toolchain" / "pin.toml"
        self.write(pin, pin.read_text(encoding="utf-8").replace(before, blood.fingerprint(source)))
        archive = self.folder / "kit.tar.gz"
        with tarfile.open(archive, "w:gz") as files:
            files.add(source, "kit")
        with pin.open("a") as file:
            file.write(f'archive = "kit.tar.gz"\nsha256 = "{blood.sha256(archive)}"\n')
        data = archive.read_bytes()
        archive.write_bytes(data + b"changed")
        with mock.patch("urllib.request.urlopen", side_effect=AssertionError("network")):
            with self.assertRaisesRegex(blood.Refused, "SHA-256"):
                blood.install(self.folder, offline=True)
            archive.write_bytes(data)
            installed = blood.install(self.folder, offline=True)
            self.assertEqual(installed, blood.toolchain())
            for name, content in executables.items():
                with self.subTest(name):
                    program = installed / name
                    self.assertTrue(os.access(program, os.X_OK))
                    program.write_bytes(b"changed")
                    with self.assertRaisesRegex(blood.Refused, "toolchain"):
                        blood.install("", offline=True)
                    program.write_bytes(content.encode())
            self.write(installed / "pkgs/ffi-symbols/generated", "summary")
            self.assertEqual(blood.install("", offline=True), installed)
            extra = self.write(installed / "pkgs/changed/source.blood")
            with self.assertRaisesRegex(blood.Refused, "toolchain"):
                blood.install("", offline=True)
            extra.unlink()
            (installed / "std" / "std.pack").write_bytes(b"changed")
            with self.assertRaisesRegex(blood.Refused, "toolchain"):
                blood.install(self.folder, offline=True)

    def test_the_archive_standard_library_is_also_verified_for_the_checker(self):
        source = self.pin()
        before = blood.fingerprint(source)
        self.write(source / "front/std/std.pack", "std/std.pack")
        pin = self.tree / "toolchain" / "pin.toml"
        self.write(pin, pin.read_text(encoding="utf-8").replace(before, blood.fingerprint(source)))
        archive = self.folder / "kit.tar.gz"
        with tarfile.open(archive, "w:gz") as files:
            files.add(source, "kit", filter=lambda item: None if item.name == "kit/front/std" else item)
            alias = tarfile.TarInfo("kit/front/std")
            alias.type = tarfile.SYMTYPE
            alias.linkname = "../std"
            files.addfile(alias)
        with pin.open("a") as file:
            file.write(f'archive = "kit.tar.gz"\nsha256 = "{blood.sha256(archive)}"\n')
        installed = blood.install(self.folder, offline=True)
        copy = installed / "front/std/std.pack"
        self.assertEqual(copy.read_bytes(), (installed / "std/std.pack").read_bytes())
        copy.write_bytes(b"changed")
        with self.assertRaisesRegex(blood.Refused, "toolchain"):
            blood.install("", offline=True)

    def test_a_runner_can_supply_the_archive_address_but_never_replace_the_pin(self):
        source = self.pin()
        archive = self.folder / "runner.tar.gz"
        os.environ["BATTLEPLAN_BLOOD_ARCHIVE"] = archive.as_uri()
        for content in ("wrong", "std/std.pack"):
            self.write(source / "std" / "std.pack", content)
            with tarfile.open(archive, "w:gz") as files:
                files.add(source, "toolchain")
            if content == "wrong":
                with self.assertRaisesRegex(blood.Refused, "holds toolchain"):
                    blood.install("")
            else:
                self.assertEqual(blood.install(""), blood.toolchain())

    def test_the_compiler_runs_in_the_tree_inside_its_limits_and_its_answer_is_passed_on(self):
        installed = blood.install(self.pin())
        self.write(self.tree / "pkg" / "game" / "number.blood")
        with mock.patch.object(tickets, "run", return_value=0xC0000005) as run, contextlib.chdir(self.tree.parent):
            self.assertEqual(blood.main(["test", "pkg/game", "-k", "sums"]), 0xC0000005 - 2 ** 32)
        (command, env), options = run.call_args
        self.assertEqual(command, [*blood.driver(installed), "test", "pkg/game", "-k", "sums"])
        self.assertEqual(options, {"cwd": self.tree})
        self.assertEqual(env["NEW_THREADS"], "4")
        self.assertEqual(env["BATTLEPLAN_BLOOD_KIT"], str(installed))
        with mock.patch.dict(os.environ, {"NEW_THREADS": "2", tickets.HELD: "timing"}):
            self.assertEqual(blood.environment(installed)["NEW_THREADS"], "2")


    def test_the_compiler_reads_every_piece_as_it_stands_when_its_turn_comes(self):
        blood.install(self.pin())
        self.write(self.tree.parent / "tools" / "blood" / "refused.py")
        piece, joined = self.tree / "pkg" / "collector" / "air" / "hooks.def", self.tree / "pkg" / "collector" / "native" / "hooks.def"
        self.write(piece, "HOOK(wings, air, NO_MARKS, LOOKS, NEITHER, 0x10, u64, 1, (u64))\n")
        ran = []

        def run(command, env, **options):
            ran.append(joined.read_text(encoding="utf-8").splitlines()[1:])
            return 0

        self.write(self.tree / f"{'' if os.name == 'nt' else 'lib'}collector{blood.LIBRARY}", "MZ")
        quiet = self.write(blood.quiet_file(), "the lead times the drag")

        def changed(_):
            self.write(piece, "HOOK(sorties, air, NO_MARKS, LOOKS, NEITHER, 0x10, u64, 1, (u64))\n")
            quiet.unlink()

        with mock.patch.object(tickets, "run", run), mock.patch.dict(os.environ, {"BATTLEPLAN_TARGET": ""}):
            with mock.patch.object(tickets.time, "sleep", side_effect=changed), contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(blood.main(["build", "--emit", "cdylib", "collector"]), 0)
            for at, command in enumerate((["check"], ["test", "pkg/collector"], ["refused"])):
                self.write(piece, f"HOOK(wings_{at}, air, NO_MARKS, LOOKS, NEITHER, 0x10, u64, 1, (u64))\n")
                self.assertEqual(blood.main(command), 0)
            self.assertEqual(ran, [["HOOK(sorties, air, NO_MARKS, LOOKS, NEITHER, 0x10, u64, 1, (u64))"], *([f"HOOK(wings_{at}, air, NO_MARKS, LOOKS, NEITHER, 0x10, u64, 1, (u64))"] for at in range(3))])
            self.write(piece, "wings\n")
            for command in ("check", "refused"):
                self.assertIn("collector/air/hooks.def:1: ", self.refusal(command))
            self.assertEqual(len(ran), 4, "nothing runs on an older list")
        self.write(piece, "HOOK(far, air, NO_MARKS, LOOKS, NEITHER, 0x10, u64, 1, (u64))\n")
        with mock.patch.dict(os.environ, {"BATTLEPLAN_BLOOD_BOAT": "elsewhere.py"}), mock.patch.object(blood.subprocess, "call", lambda command, **options: run(command, None)):
            self.assertEqual(blood.main(["check"]), 0)
        self.assertEqual(ran[4:], [["HOOK(far, air, NO_MARKS, LOOKS, NEITHER, 0x10, u64, 1, (u64))"]], "another computer gets the files as this checkout joins them")

    def test_the_native_games_places_are_joined_or_refused_with_their_line(self):
        packages = self.tree / "pkg"
        sites, air = packages / "exe" / "linux" / "sites.tsv", packages / "collector" / "air"
        head = "KEY\tKIND\tNATIVE\tFROM\n"
        good = "-\tinside\t0x30\tfile\n0x10\treturn\t0x100\ta\n0x10\treturn\t0x200\tb\n0x20\tclass\t5CUnit+2\td\n"
        self.write(sites, head + good)
        self.write(air / "hooks.def", "FAMILY(air, \"air\", OPTIONAL)\nHOOK(wings, air, NO_MARKS, WRITES, AFTER, 0x40, u64, 1, (u64))\nTAP(bases, air, NO_MARKS, LOOKS, NOTICE, 0x30)\n"
                                      "HOOK(costs, air, NO_MARKS, WRITES, BEFORE, 0x50, u64, 3, (u64, u64, u32))\nTAP(ships, air, NO_MARKS, LOOKS, NOTICE, 0x60)\n")
        self.write(self.tree / "apps" / "collector_linux" / "package.blood", "Package {}\n")
        self.write(air / "linux.def", "AT(wings, 0x500, [rbx+0x8]+0x10)\nAT(bases, 0x600, rcx=rdi)\nEND(wings, 0x540, rax)\nJUMP(wings, 0x540, AFTER, 0x5)\n"
                                      "JUMP(bases, 0x600, PADDING, 0x700)\nAT(costs, 0x800, RESULT_IN_RAX)\nNONE(ships, bases)\n")
        blood.join.join(packages)
        joined = (sites.parent / "places.blood").read_text(encoding="utf-8")
        for line in ("SITES: [(u32, Kind, u32); 2]", "    (0x10, .Return, 0x100)\n    (0x10, .Return, 0x200)\n",
                     'CLASSES: [(u32, str, u64); 1] = [\n    (0x20, "5CUnit", 2)\n]', "LINES: [Line; 4]",
                     "    Line { site: 0x30, place: 0x600, way: .Padding, jump: 0x700, is_end: false, is_entered: false, is_tap: true, only: .Always, first: 0, givens: 2 }\n"
                     "    Line { site: 0x40, place: 0x500, way: .Here, jump: 0x500, is_end: false, is_entered: false, is_tap: false, only: .Always, first: 2, givens: 1 }\n"
                     "    Line { site: 0x40, place: 0x540, way: .After, jump: 0x53b, is_end: true, is_entered: false, is_tap: false, only: .Always, first: 3, givens: 1 }\n"
                     "    Line { site: 0x50, place: 0x800, way: .Here, jump: 0x800, is_end: false, is_entered: true, is_tap: false, only: .Always, first: 4, givens: 4 }\n",
                     "    Given { into: .Argument(2), is_short: true,", "    Term { kind: .Copy, first: 17, times: 1, second: 255, seconds: 0, number: 0 }\n",
                     "    Term { kind: .Load, first: 11, times: 1, second: 255, seconds: 0, number: 8 }\n    Term { kind: .Sum, first: 64, times: 1, second: 255, seconds: 0, number: 16 }\n",
                     "SPOKEN_FOR: [(u32, u32); 1] = [\n    (0x60, 0x30)\n]", "TAKEN: [(u32, u32, i64, u32); 0] = []"):
            self.assertIn(line, joined)
        for at, wrong in ((2, "0x10\tgate\t0x100\ta\n"), (2, "0x10\tinside\t0x100\n"), (3, "0x20\tdata\t0x1\ta\n0x10\tdata\t0x1\ta\n"),
                          (3, "0x10\tdata\t0x1\ta\n0x10\tdata\t0x2\ta\n"), (2, "0x10\tclass\t5CUnit+x\ta\n")):
            self.write(sites, head + wrong)
            with self.assertRaisesRegex(blood.Refused, f"exe/linux/sites.tsv:{at}: "):
                blood.join.join(packages)
        self.write(sites, head + "0x10\treturn\t0x100\ta\n0x20\treturn\t0x100\ta\n")
        with self.assertRaisesRegex(blood.Refused, "0x100 can't be the way back to 0x10 and to 0x20"):
            blood.join.join(packages)
        self.write(sites, head)
        for at, wrong in ((1, "AT(fleets, 0x500, SAME)\n"), (1, "END(wings, 0x500, rax)\n"), (1, "JUMP(wings, 0x500, AFTER, 0x5)\n"),
                          (2, "AT(wings, 0x500, SAME)\nAT(wings, 0x500, SAME)\n"), (2, "AT(wings, 0x5, SAME)\nJUMP(wings, 0x5, AFTER, 0x6)\n"), (1, "wings\n"),
                          (1, "AT(wings, 0x500, rdi*3)\n"), (1, "AT(wings, 0x500, [rdi)\n"), (1, "AT(wings, 0x500, rdi+rsi+rdx)\n"), (1, "AT(wings, 0x500, rdi, rsi)\n"),
                          (1, "AT(wings, 0x500, RESULT_FIRST)\n"), (2, "AT(wings, 0x500, SAME)\nEND(wings, 0x540, rax)\n"), (1, "AT(bases, 0x600, rdi)\n"),
                          (1, "NONE(bases, wings)\n"), (1, "NOTE(costs, TAKES(1, 0x10, 8))\n")):
            self.write(air / "linux.def", wrong)
            with self.assertRaisesRegex(blood.Refused, f"collector/air/linux.def:{at}: "):
                blood.join.join(packages)
        self.write(air / "linux.def", "AT(wings, 0x500, rdi)\n")
        with self.assertRaisesRegex(blood.Refused, "no END says when the function around 0x500 is over"):
            blood.join.join(packages)

    def test_a_note_that_takes_several_words_is_not_taken_for_its_hook(self):
        air = self.tree / "pkg" / "collector" / "air"
        self.write(air / "hooks.def", "HOOK(wings, air, NO_MARKS, WRITES, BEFORE, 0x40, u64, 2, (u64, u64))\nNOTE(wings, TELLS, TAKES(1, 0, 8), TAKES(WORD(0), 0x8, 4))\n")
        self.write(air / "linux.def", "AT(wings, 0x500, rsi, rdi)\nNOTE(wings, TAKES(1, 0, 8), TAKES(WORD(0), 0x10, 4))\n")
        lines, _, takes = blood.join.native_lines(self.tree / "pkg", air / "linux.def")
        self.assertEqual([(line.site, len(line.rows)) for line in lines], [("0x40", 2)])
        self.assertEqual(takes, [("0x40", "1", "0", "8"), ("0x40", "WORD(0)", "0x10", "4")])

    def test_a_function_that_is_only_noticed_gives_its_arguments_and_the_registers_named_beside_them(self):
        air = self.tree / "pkg" / "collector" / "air"
        self.write(air / "hooks.def", "TAP(bases, air, NO_MARKS, LOOKS, NOTICE, 0x30)\n")
        self.write(air / "linux.def", "AT(bases, 0x600, SAME, rbx=r12)\n")
        (line,), _, _ = blood.join.native_lines(self.tree / "pkg", air / "linux.def")
        fills = [into for into, _, _ in line.rows]
        self.assertFalse(line.is_entered)
        self.assertEqual((len(fills), fills[-1]), (9, f".Register({blood.join.REGISTERS['rbx']})"))
        self.write(air / "linux.def", "AT(bases, 0x600, SAME, rcx=r12)\n")
        with self.assertRaisesRegex(blood.Refused, "a register is named twice"):
            blood.join.native_lines(self.tree / "pkg", air / "linux.def")

    def test_keys_that_run_together_and_data_in_a_block_keep_their_places(self):
        packages = self.tree / "pkg"
        sites, head = packages / "exe" / "linux" / "sites.tsv", "KEY\tKIND\tNATIVE\tFROM\n"
        self.write(sites, head + "0x10\tfunction\t0x100\ta\n0x10\tfunction\t0x200\ta\n0x20\tmerged\t0x10\tb\n0x30\tdata\t0x300+0x38\tc\n")
        blood.join.join(packages)
        joined = (sites.parent / "places.blood").read_text(encoding="utf-8")
        for line in ("    (0x10, .Function, 0x200)\n    (0x30, .Data, 0x338)\n", "MERGED: [(u32, u32); 1] = [\n    (0x20, 0x10)\n]", "BLOCKS: [(u32, u32); 1] = [\n    (0x338, 0x300)\n]"):
            self.assertIn(line, joined)
        self.write(sites, sites.read_text(encoding="utf-8").replace("0x300+0x38", "0x338@0x300"))
        blood.join.join(packages)
        self.assertEqual((sites.parent / "places.blood").read_text(encoding="utf-8"), joined)
        self.write(sites, head + "0x30\tdata\t0x300@0x338\tc\n")
        with self.assertRaisesRegex(blood.Refused, "cannot precede its block"):
            blood.join.join(packages)
        self.write(sites, head + "0x20\tmerged\t0x10\tb\n")
        with self.assertRaisesRegex(blood.Refused, "exe/linux/sites.tsv:2: the key 0x10"):
            blood.join.join(packages)

    def test_a_library_with_a_workspace_of_its_own_is_compiled_in_its_folder(self):
        installed = blood.install(self.pin())
        library = self.tree / "vendor" / "bgpu"
        self.write(library / "pkg" / "core" / "core.blood")
        self.write(self.tree / "pkg" / "collector" / "air" / "hooks.def", "no hook, which only the app's own commands refuse\n")
        with mock.patch.object(tickets, "run", return_value=0) as run, contextlib.chdir(self.tree.parent):
            self.assertEqual(blood.compiler("test", [f"{self.tree.name}/vendor/bgpu/pkg/core"], tree=library), 0)
        self.assertEqual(run.call_args.args[0], [*blood.driver(installed), "test", "pkg/core"])
        self.assertEqual(run.call_args.kwargs, {"cwd": library})
        with mock.patch.dict(os.environ, {"BATTLEPLAN_BLOOD_BOAT": "elsewhere.py"}), mock.patch.object(blood.subprocess, "call", return_value=0) as call:
            self.assertEqual(blood.compiler("check", [], tree=library), 0)
        self.assertEqual((call.call_args.args[0][1:], call.call_args.kwargs["cwd"]), (["elsewhere.py", "check"], library))
        self.assertIn("hooks.def:1: ", self.refusal("check"))

    def test_a_final_build_uses_the_release_profile_and_its_own_workspace(self):
        installed = blood.install(self.pin())
        self.write(self.tree / "k7", "MZ")
        with mock.patch.dict(os.environ, {"BLOOD_NO_RELR": "0"}), mock.patch.object(tickets, "run", return_value=0) as run:
            self.assertEqual(blood.main(["build", "k7.main", "--final", "-o", "k7"]), 0)
        self.assertEqual(run.call_args.args[1]["BLOOD_NO_RELR"], "1")
        self.assertEqual(run.call_args.args[0], [*blood.driver(installed), "build", "k7.main", "-o", "k7", "--opt", "2"])
        self.assertEqual(run.call_args.kwargs["cwd"], self.tree)
        (self.tree / "build").mkdir()
        with mock.patch.object(blood, "ticket", return_value=contextlib.nullcontext()) as ticket, mock.patch.object(tickets, "run", return_value=0):
            self.assertEqual(blood.compiler("build", ["battleplan.main", "--dev", "--opt", "2"], FRESH="1"), 0)
            self.assertEqual(ticket.call_args.args[0], ["heavy"])

    def test_what_fills_the_computer_needs_a_heavy_ticket(self):
        self.assertEqual(blood.kind("check", ["pkg/game"]), "heavy", "the first command of a checkout reads everything")
        (self.tree / "build").mkdir()
        for command, *arguments in (["check"], ["test", "--guard"], ["lint"], ["build", "k7.main"], ["test", "pkg/game", "--release"]):
            self.assertEqual(blood.kind(command, arguments), "heavy", command)
        for command, *arguments in (["check", "pkg/game"], ["test", "pkg/game"], ["build", "--dev", "k7.main"], ["map"], ["run", "k7.main"]):
            self.assertEqual(blood.kind(command, arguments), "light", command)

    def test_a_command_is_found_before_it_waits_also_without_its_ending(self):
        program = self.write(self.folder / f"program{blood.EXE}")
        program.chmod(0o755)
        with mock.patch.object(tickets, "run", return_value=0) as run:
            self.assertEqual(blood.main(["ticket", "light", "--", str(self.folder / "program"), "-v"]), 0)
            path, *arguments = run.call_args.args[0]
            self.assertTrue(program.samefile(path))
            self.assertEqual(arguments, ["-v"])
            self.assertIn("There is no program no-such-program", self.refusal("ticket", "light", "--", "no-such-program"))
            run.assert_called_once()

    def test_only_what_draws_on_the_card_is_held_to_a_programs_memory(self):
        given = {}
        with mock.patch.object(tickets, "run", lambda command, env, **options: given.update({command[-1]: options["memory"]}) or 0):
            for kind in ("card", "light"):
                self.assertEqual(blood.main(["ticket", kind, "--", sys.executable, kind]), 0)
        self.assertEqual(given, {"card": 8 << 30, "light": 0})

    def game(self, *command):
        """The exit code of a command under a game ticket and whether the game lock, one of this test's own, is left."""
        lock = self.folder / "lock" / "game"
        with mock.patch.object(machine, "game_lock", lambda path=lock: state(path=path)), mock.patch.object(machine, "GameLock", lambda: held(path=lock)), \
                contextlib.redirect_stderr(io.StringIO()):
            try:
                return blood.main(["ticket", "game", "--", *command]), lock.exists()
            except KeyboardInterrupt:
                return "stopped", lock.exists()

    def leaves(self, code):
        """A command that ends while a program it started runs on."""
        started = self.folder / "started"
        return [sys.executable, "-c", f"import pathlib, subprocess, sys, time; subprocess.Popen([sys.executable, '-c', {code!r}])\n"
                                      f"while not pathlib.Path({str(started)!r}).exists(): time.sleep(0.02)\nsys.exit(9)"]

    @unittest.skipUnless(os.name == "nt", "the game runs on Windows")
    def test_the_game_lock_is_held_until_everything_the_command_started_has_ended(self):
        ended = self.folder / "ended"
        late = (f"import pathlib, time; pathlib.Path({str(self.folder / 'started')!r}).touch(); time.sleep(1); "
                f"pathlib.Path({str(ended)!r}).write_text(str(pathlib.Path({str(self.folder / 'lock' / 'game')!r}).is_dir()))")
        self.assertEqual(self.game(*self.leaves(late)), (9, False))
        self.assertEqual(ended.read_text(), "True")

    @unittest.skipUnless(os.name == "nt", "the game runs on Windows")
    def test_the_game_lock_is_left_only_when_something_runs_on(self):
        self.assertEqual(self.game("no-such-program"), (2, False))
        self.assertEqual(self.game(str(self.write(self.folder / "script.ps1"))), (2, False))
        runs_on = self.leaves(f"import time; open({str(self.folder / 'started')!r}, 'w'); kept = open({str(self.folder / 'started')!r}); time.sleep(600)")
        with mock.patch.object(tickets.Waiting, "say", side_effect=KeyboardInterrupt):
            self.assertEqual(self.game(*runs_on), ("stopped", False))
            until(lambda: deleted(self.folder / "started"))
            with mock.patch.object(machine.OwnedJob, "wait_empty", return_value=False):
                self.assertEqual(self.game(*runs_on), ("stopped", True))

    def test_letters_outside_the_code_page_are_written(self):
        blood.shared().mkdir()
        blood.quiet_file().write_bytes("the lead times \u017babka\r\n".encode("utf-16"))
        with contextlib.redirect_stdout(io.TextIOWrapper(io.BytesIO(), encoding="cp1252")) as said:
            self.assertEqual(blood.main(["ticket"]), 0)
        said.flush()
        self.assertIn("QUIET exists (the lead times \u017babka)", said.buffer.getvalue().decode("utf-8"))
        blood.quiet_file().unlink()
        blood.install(self.pin())
        self.write(self.tree.parent / "tools" / "blood" / "encoding.py", "import sys; sys.exit(sys.stdout.encoding != 'utf-8')")
        os.environ["PYTHONIOENCODING"] = "cp1252"
        self.assertEqual(blood.main(["encoding"]), 0)

    def test_setup_rejects_a_changed_driver_even_if_the_compiler_is_intact(self):
        installed = blood.install(self.pin())
        self.write(installed / "first.py", "different package discovery")
        self.assertIn("no longer holds the pinned toolchain", self.refusal("check"))

    def test_played_ignores_sweep_and_recorder_tickets(self):
        (blood.shared() / "tickets").mkdir(parents=True)
        with blood.ticket(["card", "game"], "sweep 602 parts", plays_game=False):
            self.assertFalse(blood.played())
        with blood.ticket(["light", "game"], "recorder panel", plays_game=False):
            self.assertFalse(blood.played())
        with blood.ticket(["game"], "recorder hours and refusal"):
            self.assertTrue(blood.played())
        with blood.ticket(["game"], "play hoi4"):
            self.assertTrue(blood.played())

    def test_setup_passes_the_offline_folder_to_libraries(self):
        source = self.pin()
        with mock.patch.object(blood, "lacking", return_value=[]), \
                mock.patch.object(blood.subprocess, "run", return_value=types.SimpleNamespace(returncode=1)) as run, \
                contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(blood.main(["setup", "--from", str(source), "--offline"]), 1)
        self.assertEqual(run.call_args.args[0][-3:], ["--from", str(source), "--offline"])

    def test_a_program_is_built_for_an_old_processor_and_searched_for_avx(self):
        self.assertIn("apps/cli is not written yet", self.refusal("build", "cli"))
        self.write(self.tree / "apps" / "collector" / "package.blood", '/// The library in the game.\nPackage {\n    name: "collector_app"\n    deps: [Dep { name: "collector" }]\n}\n')
        steps = []

        @contextlib.contextmanager
        def written(made):
            steps.append(f"written {made}")
            yield
            steps.append("as before")

        stamp = types.SimpleNamespace(facts=lambda environ: "0.2.0", written=written, finish=lambda out, name, made, dev: steps.append(f"{Path(out).name} is {name} {made}{' of a dev build' * dev}"))
        self.enterContext(mock.patch.dict(sys.modules, stamp=stamp))
        with mock.patch.object(blood, "compiler", side_effect=lambda *_, **__: steps.append("compiled") or 0) as compiler, mock.patch.object(blood, "wide_instructions", return_value=1):
            self.assertEqual(blood.main(["build", "collector", "--dev"]), 1)
        self.assertEqual(steps, ["written 0.2.0", "compiled", "as before", f"collector{blood.LIBRARY} is collector 0.2.0 of a dev build"], "the version is there while the compiler reads it, and the file is finished after")
        out = str(self.tree / "build" / "dev" / f"collector{blood.LIBRARY}")
        compiler.assert_called_once_with("build", ["collector_app", "--emit", "cdylib", "--dev", "-o", out], BLOOD_CPU="generic", BLOOD_NO_RELR="1")
        steps.clear()
        self.write(self.tree / "apps" / "inputshim" / "package.blood", 'Package { name: "inputshim" }\n')
        with mock.patch.object(blood, "compiler", return_value=0) as compiler, mock.patch.object(blood, "wide_instructions", return_value=0), \
                mock.patch.object(blood.glibc, "check_file", return_value=0) as checked:
            self.assertEqual(blood.main(["build", "inputshim", "--dev"]), 0)
        checked.assert_called_once_with(self.tree / "build" / "dev" / f"inputshim{blood.LIBRARY}")
        compiler.assert_called_once_with("build", ["inputshim", "--emit", "cdylib", "--dev", "-o", str(self.tree / "build" / "dev" / f"inputshim{blood.LIBRARY}")], BLOOD_CPU="generic", BLOOD_NO_RELR="1")
        self.assertEqual(steps, [], "a tool that nobody ships has no version")
        with mock.patch.object(blood, "compiler", return_value=1), mock.patch.object(blood, "wide_instructions") as searched:
            self.assertEqual(blood.main(["build", "collector", "--dev"]), 1)
        self.assertEqual((steps[-1], searched.called), ("as before", False), "nothing is done to a program that was not built")
        compiler.reset_mock()
        with mock.patch.object(blood, "compiler", compiler), mock.patch.object(blood, "wide_instructions", return_value=0), mock.patch.object(blood.glibc, "check_file", return_value=0) as checked:
            self.assertEqual([blood.main(command) for command in (["build", "collector"], ["build", "k7.main", "--final", "-o", "k7"], ["build", "k7.main", "-o", "k7"])], [0, 0, 0])
        out = str(self.tree / "build" / "release" / f"collector{blood.LIBRARY}")
        self.assertEqual(compiler.call_args_list, [mock.call("build", ["collector_app", "--emit", "cdylib", "--opt", "2", "-o", out], BLOOD_CPU="generic", BLOOD_NO_RELR="1", FRESH="1"),
                                                   mock.call("build", ["k7.main", "-o", "k7", "--opt", "2"], BLOOD_CPU="generic", BLOOD_NO_RELR="1", FRESH="1"),
                                                   mock.call("build", ["k7.main", "-o", "k7"], BLOOD_CPU="generic", BLOOD_NO_RELR="1")])
        self.assertEqual(checked.call_args_list, [mock.call(Path(out)), mock.call(self.tree / "k7"), mock.call(self.tree / "k7")])
        with mock.patch.object(blood, "compiler", return_value=0), mock.patch.object(blood.glibc, "check_file", return_value=1):
            self.assertEqual(blood.main(["build", "k7.main", "-o", "k7"]), 1)
        self.assertEqual(steps[-1], f"collector{blood.LIBRARY} is collector 0.2.0")
        for name in ("k7.main", "cli"):
            self.assertIn("--dev or --final", self.refusal("build", name, "--dev", "--final"))
        wide = [line for line in (b"0:      \tvaddps\t%ymm1, %ymm2, %ymm3", b"4:      \tvmovd\t%eax, %xmm0", b"8:      \tvzeroupper",
                                  b"b:      \taddps\t%xmm1, %xmm2", b"e:      \tverr\t%ax") if blood.WIDE.search(line)]
        self.assertEqual(len(wide), 3)

    def mock_stamp(self):
        stamp = types.SimpleNamespace(facts=lambda environ: "0.2.0", written=contextlib.nullcontext, finish=lambda *_, **__: None)
        self.enterContext(mock.patch.dict(sys.modules, stamp=stamp))

    def test_windows_desktop_ships_the_optimised_build_with_release_resources(self):
        self.mock_stamp()
        self.write(self.tree / "apps" / "battleplan" / "package.blood", 'Package { name: "battleplan" }')
        with mock.patch.object(blood, "EXE", ".exe"), mock.patch.object(blood, "compiler", return_value=0) as compiler, \
                mock.patch.object(blood, "lay_libraries", return_value={"SDL3.dll": None}), mock.patch.object(blood.native_names, "check_beside") as verified, \
                mock.patch.object(blood, "wide_instructions", return_value=0), \
                mock.patch.object(blood.glibc, "check_file", return_value=0), mock.patch.object(sys.modules["stamp"], "finish") as finish:
            for args, flags, folder in (([], ["--opt", "2"], "release"),
                                        (["--final"], ["--opt", "2"], "release"),
                                        (["--dev"], ["--dev"], "dev")):
                self.assertEqual(blood.main(["build", "battleplan", *args]), 0)
                program = self.tree / "build" / folder / "battleplan.exe"
                fresh = {"FRESH": "1"} if folder == "release" else {}
                compiler.assert_called_with("build", ["battleplan.main", *flags, "-o", str(program)],
                                            BLOOD_CPU="generic", BLOOD_NO_RELR="1", **fresh)
                finish.assert_called_with(program, "battleplan", "0.2.0", dev=folder == "dev")
                verified.assert_called_with(program, {"SDL3.dll": None})

    def test_linux_programs_select_their_target_and_the_native_recorder_workspace(self):
        self.mock_stamp()
        for name in ("battleplan", "cli", "recorder_linux", "collector_linux"):
            self.write(self.tree / "apps" / name / "package.blood", 'Package { name: "' + name + '" }')
        with mock.patch.object(blood, "compiler", return_value=0) as compiler, mock.patch.object(blood, "hook", return_value=0) as hook, \
                mock.patch.object(blood, "linux_libraries", return_value=0) as libraries, \
                mock.patch.object(blood, "wide_instructions", return_value=0), mock.patch.object(blood.glibc, "check_file", return_value=0) as checked:
            for name in ("linux-app", "linux-cli", "linux-recorder", "linux-collector"):
                self.assertEqual(blood.main(["build", name, "--dev"]), 0)
        self.assertEqual([call.args[1][:3] for call in compiler.call_args_list],
                         [[entry, "--target", blood.LINUX_TARGET] for entry in ("apps/battleplan", "cli.main")])
        self.assertEqual([call.args[0] for call in hook.call_args_list], ["linux", "linux"])
        self.assertEqual(hook.call_args_list[0].args[1][:4], ["build", "recorder_linux.main", "--target", blood.LINUX_TARGET])
        self.assertEqual(hook.call_args_list[1].args[1][:6], ["build", "collector_linux", "--emit", "cdylib", "--target", blood.LINUX_TARGET])
        self.assertEqual([call.args[0].name for call in checked.call_args_list],
                         ["battleplan", "battleplan-cli", "battleplan-linux-recorder", "libbattleplan_collector.so"])
        self.assertTrue(all(call.kwargs["require_elf"] for call in checked.call_args_list))
        self.assertEqual(libraries.call_args_list, [mock.call(self.tree / "build" / "dev")] * 2)

    def test_linux_programs_ship_the_checked_graphics_library_and_refuse_a_newer_sibling(self):
        import glibc_test

        folder = self.tree / "build" / "dev"
        folder.mkdir(parents=True)
        source = self.write(self.tree / "pkg" / "wgpu" / "lib" / "libwgpu_native.so")
        source.write_bytes(glibc_test.elf_with([("libc.so.6", [(2, "GLIBC_2.34")])]))
        self.assertEqual(blood.linux_libraries(folder), 0)
        self.assertEqual((folder / source.name).read_bytes(), source.read_bytes())
        bad = glibc_test.elf_with([("libc.so.6", [(2, "GLIBC_2.38")])], [("__isoc23_strtol", 2, False)])
        (folder / "libdxcompiler.so").write_bytes(bad)
        self.assertEqual(blood.linux_libraries(folder), 1)
        (folder / "libdxcompiler.so").unlink()
        source.write_bytes(bad)
        self.assertEqual(blood.linux_libraries(folder), 1)
        self.assertNotEqual((folder / source.name).read_bytes(), bad)

    def test_linux_app_is_checked_with_only_the_staged_graphics_provider(self):
        self.mock_stamp()
        import glibc_test

        self.write(self.tree / "apps/battleplan/package.blood", 'Package { name: "battleplan" }')
        source = self.write(self.tree / "pkg/wgpu/lib/libwgpu_native.so")
        source.write_bytes(glibc_test.elf_with_dynamic(symbols=[("wgpuDraw", 1, True)]))
        app = self.tree / "build/dev/battleplan"
        app.parent.mkdir(parents=True)
        with mock.patch.object(blood, "compiler", return_value=0), mock.patch.object(blood, "wide_instructions", return_value=0):
            for path, expected in (("$ORIGIN", 0), (None, 1)):
                app.write_bytes(glibc_test.elf_with_dynamic(needed=[source.name], runpath=path, symbols=[("wgpuDraw", 1, False)]))
                self.assertEqual(blood.main(["build", "linux-app", "--dev"]), expected)

    def test_a_default_linux_output_is_checked_after_the_build(self):
        with mock.patch.object(blood, "compiler", return_value=0) as compiler, mock.patch.object(blood.glibc, "check_file", return_value=1) as checked:
            self.assertEqual(blood.main(["build", "main_app.main", "--target", blood.LINUX_TARGET]), 1)
            self.assertEqual(compiler.call_args.args[1][-2:], ["-o", str(self.tree / "main_app")])
            checked.assert_called_once_with(self.tree / "main_app", require_elf=True)
            self.assertEqual(blood.main(["build", "other", "--emit", "cdylib", "--target", blood.LINUX_TARGET]), 1)
            checked.assert_called_with(self.tree / "libother.so", require_elf=True)

    def test_output_names_follow_the_link_kind_and_entry(self):
        with mock.patch.object(blood, "compiler", return_value=0), mock.patch.object(blood.glibc, "check_file", return_value=0) as checked:
            for args, name in [
                (["--emit", "dylib", "plugin"], "libplugin.so"),
                (["--emit=dylib", "plugin", "-o", "chosen.so"], "chosen.so"),
                (["--cdylib", "package.plugin"], "libplugin.so"),
                (["--opt", "2", "--dylib", "package.plugin"], "libplugin.so"),
                (["package.tool.main"], "tool"),
            ]:
                with self.subTest(args=args):
                    self.assertEqual(blood.main(["build", *args, "--target", blood.LINUX_TARGET]), 0)
                    checked.assert_called_with(self.tree / name, require_elf=True)
        for target, kind, name in [
            ("x86_64-pc-windows-msvc", "dylib", "plugin.dll"),
            ("x86_64-pc-windows-msvc", "staticlib", "plugin.lib"),
            ("aarch64-apple-darwin", "dylib", "libplugin.dylib"),
            ("wasm32-unknown-unknown", "exe", "plugin.wasm"),
        ]:
            with self.subTest(target=target, kind=kind):
                self.assertEqual(blood.built_output([f"--target={target}", "--emit", kind, "package.plugin"]), self.tree / name)

    def test_archives_and_ir_have_their_own_outputs(self):
        with mock.patch.object(blood, "compiler", return_value=0):
            build = ["build", "package.tool", "--target", blood.LINUX_TARGET]
            self.write(self.tree / "libtool.a", "!<arch>\n")
            self.assertEqual(blood.main([*build, "--emit", "staticlib"]), 0)
            self.assertEqual(blood.main([*build, "--staticlib", "-o", "libtool.a"]), 0)
            self.assertNotEqual(blood.main([*build, "-o", "libtool.a"]), 0)
            (self.tree / "shards").mkdir()
            self.assertEqual(blood.main([*build, "--emit", "ir", "-o", "shards"]), 0)
            self.assertNotEqual(blood.main([*build, "--emit-ir", "-o", "libtool.a"]), 0)

    def test_the_app_is_built_with_its_libraries_beside_it(self):
        self.enterContext(mock.patch.object(blood.glibc, "check_file", return_value=0))
        self.write(self.tree / "apps" / "battleplan" / "package.blood", 'Package { name: "battleplan" }\n')
        ours, other = self.write(self.folder / "libs" / f"ours{blood.LIBRARY}", "new"), self.write(self.folder / "libs" / "ours.other", "for another system")
        found = {ours.name: ours, other.name: other, f"none{blood.LIBRARY}": self.folder / "none"}
        stamp = types.SimpleNamespace(facts=lambda environ: "0.2.0", written=contextlib.nullcontext, finish=lambda *_, **__: None)
        self.enterContext(mock.patch.dict(sys.modules, stamp=stamp, packages=types.SimpleNamespace(libraries=lambda root: found)))
        beside = self.tree / "build" / "release"
        self.enterContext(mock.patch.object(blood.native_names, "pe_headers", return_value=""))
        with mock.patch.object(blood, "compiler", return_value=0), mock.patch.object(blood, "wide_instructions", return_value=0):
            self.assertEqual(blood.main(["build", "battleplan"]), 0)
            self.assertEqual({path.name: path.read_text(encoding="utf-8") for path in beside.iterdir()}, {ours.name: "new"})
            with mock.patch.object(blood.shutil, "copy2") as copied:
                self.assertEqual(blood.main(["build", "battleplan"]), 0)
            copied.assert_not_called()

    def test_what_goes_with_the_native_linux_game_is_built_with_its_numbers(self):
        self.assertIn("apps/collector_linux is not written yet", self.refusal("build", "linux-collector"))
        for folder, package in (("collector_linux", "collector_so"), ("recorder_linux", "battleplan_linux_recorder")):
            self.write(self.tree / "apps" / folder / "package.blood", f'Package {{ name: "{package}" }}\n')
        self.mock_stamp()
        with mock.patch.object(blood, "hook", return_value=0) as hook, mock.patch.object(blood, "compiler") as compiler, \
                mock.patch.object(blood, "wide_instructions", return_value=0), mock.patch.object(blood, "linux_libraries", return_value=0), \
                mock.patch.object(blood.glibc, "check_file", return_value=0):
            self.assertEqual([blood.main(["build", "linux-collector"]), blood.main(["build", "linux-recorder", "--dev"])], [0, 0])
        built = self.tree / "build"
        self.assertEqual(hook.call_args_list, [
            mock.call("linux", ["build", "collector_so", "--emit", "cdylib", "--target", blood.LINUX_TARGET, "--final", "-o", str(built / "release" / "libbattleplan_collector.so")]),
            mock.call("linux", ["build", "battleplan_linux_recorder.main", "--target", blood.LINUX_TARGET, "--dev", "-o", str(built / "dev" / "battleplan-linux-recorder")]),
        ])
        compiler.assert_not_called()

    def test_bmi2_needs_its_own_cpu_feature_even_without_a_vector_register(self):
        for name in ("bzhi", "mulx", "pdep", "pext", "rorx", "sarx", "shlx", "shrx"):
            for size in ("l", "q"):
                self.assertRegex(f"0: \t{name}{size}\t%ecx, %edx, %eax".encode(), blood.WIDE)
        self.assertNotRegex(b"0: \tshlq\t%cl, %rax", blood.WIDE)
        self.assertRegex(b"0: \tkmovw\t%k1, %eax", blood.WIDE)
        self.assertRegex(b"0: \tvldmxcsr\t(%rdi)", blood.WIDE)

    @unittest.skipUnless(all(blood.llvm(tool) for tool in ("clang", "lld-link", "llvm-objdump")), "link a Windows DLL")
    def test_the_finished_dll_asks_the_cpu_word_and_exports_only_the_checked_entry(self):
        source = """
.data
choice: .long -1
other: .long -1
.text
select:
    callq probe
    movl %eax, choice(%rip)
    callq words
    movl %eax, other(%rip)
    retq
probe:
    cpuid
    xgetbv
    cpuid
    retq
words:
    retq
.section wide,"xr"
.globl over, faster
over:
    cmpl $1, choice(%rip)
    je faster
    jg fastest
    jmp words
faster:
    vzeroupper
    retq
fastest:
    vpxorq %zmm0, %zmm0, %zmm0
    retq
"""
        asm, obj, dll = (self.folder / f"words.{ext}" for ext in ("s", "obj", "dll"))
        limited = source.replace("callq probe", "callq probe\n    movl $2, %edx\n    cmpl %edx, %eax\n    cmoval %edx, %eax")
        for code, entry, expected in ((source, "over", 0), (source, "alias=faster", 1), (source, "faster,@8,NONAME", 1),
                                      (limited, "over", 0), (limited.replace("cmoval", "cmovbl"), "over", 1),
                                      (limited.replace("cmpl %edx, %eax", "cmpl %eax, %edx"), "over", 1),
                                      (limited.replace("callq probe", "callq words"), "over", 1),
                                      (source.replace("$1, choice", "$1, other"), "over", 1),
                                      (source.replace("vzeroupper", "vprold $1, %ymm0, %ymm0"), "over", 1),
                                      (source.replace("words:", "words:\n    shlxq %rcx, %rdx, %rax"), "over", 1)):
            with self.subTest(entry=entry, code=code):
                self.write(asm, code)
                subprocess.run([blood.llvm("clang"), "--target=x86_64-pc-windows-msvc", "-c", asm, "-o", obj], check=True)
                extra = [] if entry == "over" else [f"/export:{entry}"]
                subprocess.run([blood.llvm("lld-link"), "/dll", "/noentry", f"/out:{dll}", "/export:over", *extra, obj], check=True)
                with contextlib.redirect_stderr(io.StringIO()) as why:
                    self.assertEqual(blood.wide_instructions(dll), expected, why.getvalue())

    @unittest.skipUnless(all(blood.llvm(tool) for tool in ("clang", "lld-link", "llvm-objdump")), "link a Windows DLL")
    def test_a_switch_table_that_reads_like_a_call_past_the_door_passes_and_a_true_call_does_not(self):
        source = """
.data
choice: .long -1
.text
.seh_proc select
select:
.seh_endprologue
    callq probe
    movl %eax, choice(%rip)
    retq
.seh_endproc
probe:
    cpuid
    xgetbv
    cpuid
    retq
.p2align 8
.seh_proc switch
switch:
.seh_endprologue
    .fill 0xfd0, 1, 0x90
    .byte 0x48, 0x81, 0xf8, 2, 0, 0, 0
    ja last
    leaq table(%rip), %rcx
    movzwl (%rcx,%rax,2), %eax
    subq %rax, %rcx
    jmpq *%rcx
last:
    retq
.p2align 4, 0xcc
table:
    .fill 6, 1, 0
.seh_endproc
.p2align 4, 0xcc
behind:
    .fill 8, 1, 0x90
    retq
.section wide,"xr"
.globl door
door:
    cmpl $1, choice(%rip)
    je faster
    jg fastest
    jmp behind
faster:
    vzeroupper
    retq
fastest:
    vpxorq %zmm0, %zmm0, %zmm0
    retq
"""
        asm, obj, dll = (self.folder / f"switch.{ext}" for ext in ("s", "obj", "dll"))
        table = 0xff0
        for name, code, places, expected in (("a table", source, [table], []), ("a table without a bound", source.replace("ja last", "jb last"), [table], [table]),
                                             ("a table that is added", source.replace("subq %rax", "addq %rax"), [table], [table]),
                                             ("a call before it", source, [table, 0x100], [0x100]), ("a call right behind it", source, [table, table + 16], [table + 16])):
            with self.subTest(name):
                self.write(asm, code)
                subprocess.run([blood.llvm("clang"), "--target=x86_64-pc-windows-msvc", "-c", asm, "-o", obj], check=True)
                subprocess.run([blood.llvm("lld-link"), "/dll", "/noentry", f"/out:{dll}", "/export:door", obj], check=True)
                data = bytearray(dll.read_bytes())
                [(text, body)], [_, (switch, _)], _ = blood.switch_tables.windows(data)
                past, start = blood.wide_section(dll)[0] + 1, data.index(body) + switch - text
                for place in places:
                    call = b"\xe8" + (past - switch - place - 5).to_bytes(4, "little") + b"\x01"
                    at = start + place
                    data[at:at + 6] = call if place == table else call[:5] + b"\x90"
                dll.write_bytes(data)
                self.assertEqual((blood.stretches(dll, 1), blood.stretches(dll, 2)), ([(0, None)], [(0, switch), (switch, None)]))
                for count in (1, 2):
                    self.assertEqual([int(line.partition(":")[0], 16) - switch for line in blood.wide_code(dll, count=count)], expected, f"read in {count}")

    def test_only_the_whole_of_core_keep_wide_may_need_avx(self):
        keeps = [*(f"{number:x}:      \tvextractf128\t$0x1, %ymm{number}, {32 + 16 * number:#x}(%rsp)" for number in range(16)), "10:      \tvzeroupper",
                 *(f"{number:x}:      \tvinsertf128\t$0x1, {32 + 16 * number:#x}(%rsp), %ymm{number}, %ymm{number}" for number in range(16))]
        other = "99:      \tvaddps\t%ymm1, %ymm2, %ymm3"
        self.assertEqual((len(blood.CORE_KEEP_WIDE), all(blood.WIDE.search(line.encode()) for line in keeps)), (33, True))
        self.assertEqual(blood.without(blood.CORE_KEEP_WIDE, keeps), [])
        self.assertEqual(blood.without(blood.CORE_KEEP_WIDE, [other, *keeps, other]), [other, other])
        self.assertEqual(blood.without(blood.CORE_KEEP_WIDE, keeps + keeps), keeps)
        for broken in (keeps[1:], keeps[:-1], [*keeps[:5], other, *keeps[5:]], [*keeps[:4], keeps[5], keeps[4], *keeps[6:]]):
            self.assertEqual(blood.without(blood.CORE_KEEP_WIDE, broken), broken)
        self.assertEqual((blood.without((), keeps), blood.without(blood.CORE_KEEP_WIDE, [])), (keeps, []))

    def test_wide_code_stands_only_behind_the_door_that_asks_for_it(self):
        start, end = 0x180011000, 0x180011600
        door = ["180011000:     \tcmpl\t$0x1, -0x7007(%rip)     # 0x18000a000", "180011007:     \tje\t0x180011330 <wide256>", "18001100d:     \tjg\t0x180011020 <wide512>", "180011013:     \tjmp\t0x180001130 <scalar>"]
        code = ["180011020:     \tpushq\t%rbx", "180011100:     \tvptestmq\t%zmm0, %zmm0, %k0 {%k1}", "180011330:     \tpushq\t%rbx", "180011400:     \tvpermd\t(%r13), %ymm0, %ymm0"]
        self.assertEqual(blood.behind_the_door(start, end, door + code, {0x18000a000}), [])
        for wrong in ([door[0].replace("$0x1", "$0x0"), *door[1:]], [door[0], door[2], door[1], door[3]], [*door[:3], door[3].replace("180001130", "180011330")], [door[0], door[1].replace("180011330", "180001330"), *door[2:]], code):
            self.assertEqual(len(blood.behind_the_door(start, end, wrong + code, {0x18000a000})), 1)
        ymm, early = "180011404:     \tvpxorq\t%zmm1, %zmm1, %zmm1", "180011016:     \tvzeroupper"
        self.assertEqual(blood.behind_the_door(start, end, [*door, early, *code, ymm], {0x18000a000}), [early, ymm], "nothing wide before both ways, and no 512 bits for whoever has 256")
        rest, past = ["180001000:     \tcallq\t0x180011000 <wide>", "180001005:     \tleaq\t0x100(%rip), %rax     # 0x180012000"], "180001010:     \tjmp\t0x180011020 <wide512>"
        address = lambda at: b"\x01" + at.to_bytes(8, "little") + b"\x02"
        self.assertEqual(blood.from_outside(start, end, rest, address(start) + address(end)), [])
        self.assertEqual(blood.from_outside(start, end, [*rest, past], b""), [past])
        self.assertEqual(blood.from_outside(start, end, rest, address(0x180011330)), ["the data at 0x1 of the file names 0x180011330"])

    @unittest.skipUnless(blood.llvm("clang") and blood.llvm("llvm-objdump"), "clang assembles the stub")
    def test_the_stub_of_the_native_collector_may_need_avx_and_nothing_beside_it(self):
        allowed = blood.KEEPS_WIDE["linux-collector"]
        stub = Path(__file__).resolve().parents[1] / "apps/collector_linux/native/stubs.S"
        made = self.folder / "stubs.o"
        subprocess.run([blood.llvm("clang"), f"--target={blood.LINUX_TARGET}", "-c", stub, "-o", made], check=True)
        self.assertEqual(blood.wide_code(made, allowed), [])
        lines = blood.wide_code(made)
        self.assertEqual(len(lines), len(allowed))
        narrow = [line.replace("%ymm3", "%xmm3") for line in lines]
        self.assertEqual(blood.without(allowed, narrow), narrow)
        extra = "99:      \tvaddps\t%ymm1, %ymm2, %ymm3"
        lines.insert(len(lines) // 2, extra)
        self.assertEqual(blood.without(allowed, lines), lines)

    def test_ci_goes_from_cheap_to_dear_and_stops_at_the_first_failure(self):
        self.write(self.tree / "pkg" / "game" / "package.blood")
        self.write(self.tree / "pkg" / "game" / "number" / "sum_tests.blood")
        self.write(self.tree / "pkg" / "shade" / "package.blood")
        steps = []

        def compiler(command, arguments, **more):
            steps.append(" ".join([command, *arguments]))
            return 1 if command == "test" else 0

        def ci():
            with mock.patch.object(blood, "compiler", compiler), mock.patch.object(tickets, "run", return_value=0), mock.patch.object(blood, "uncommitted", return_value=0), \
                    mock.patch.object(blood, "hook", return_value=0) as hook, contextlib.redirect_stdout(io.StringIO()) as said:
                return blood.main(["ci"]), said.getvalue(), hook.call_args_list

        self.pin()
        code, said, _ = ci()
        self.assertEqual((code, steps), (1, ["check", "lint pkg/game", "lint pkg/shade", "test pkg/game"]))
        self.assertIn("not run: accept", said)
        (self.tree / "pkg" / "game" / "number" / "sum_tests.blood").unlink()
        code, _, hooks = ci()
        self.assertEqual((code, hooks), (0, [mock.call("accept", [])]))
        self.write(blood.accepted())
        self.assertEqual(ci()[2], [], "the same compiler and the same test: the answer is kept")
        self.write(self.tree / "toolchain" / "faults" / "order" / "want.txt")
        self.assertEqual(ci()[2], [mock.call("accept", [])])
        self.write(blood.ROOT / "tools" / "blood" / "e2e.py")
        self.write(blood.ROOT / "tools" / "blood" / "judge.py")
        self.assertEqual(ci()[2], [mock.call("judge", [str(self.tree / "build" / "release")]), mock.call("accept", [])])

    def test_every_step_of_ci_takes_its_own_ticket_and_waits_for_the_quiet(self):
        blood.install(self.pin())
        self.write(blood.accepted())
        quiet, ran = blood.quiet_file(), []

        def run(command, env, **options):
            script = 2 if command[1] == "-B" else 1
            ran.append((command[1:script], Path(command[script]).name, tickets.held(), quiet.exists()))
            if len(ran) == 1:
                quiet.write_text("the lead times the drag")
            return 0

        with mock.patch.object(tickets, "run", run), mock.patch.object(tickets.time, "sleep", side_effect=lambda _: quiet.unlink()), \
                mock.patch.object(blood, "uncommitted", return_value=0), contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()) as said:
            self.assertEqual(blood.main(["ci"]), 0)
        self.assertEqual(ran, [
            ([], "ci.py", {"heavy"}, False),
            ([], "test-python.py", {"heavy"}, False),
            (["-B"], "kit.py", {"heavy"}, False),
        ])
        self.assertRegex(said.getvalue(), r"^Waiting for a heavy ticket: .*QUIET exists \(the lead times the drag\)\n$")

    def test_ci_stops_at_a_file_that_only_this_checkout_has(self):
        def git(*command):
            subprocess.run(["git", *command], cwd=self.tree.parent, check=True, capture_output=True)

        git("init")
        self.pin()
        git("add", self.tree.name)
        self.write(self.tree.parent / ".gitignore", f"/{self.tree.name}/.blood/\n")
        self.write(self.tree / ".blood" / "journal")
        self.write(self.tree / "package.lock", "Lock {}\n")
        with contextlib.redirect_stdout(io.StringIO()) as steps, contextlib.redirect_stderr(io.StringIO()) as said:
            self.assertEqual(blood.main(["ci"]), 1)
        self.assertIn("Stopped there; not run: text, ", steps.getvalue())
        self.assertEqual(said.getvalue(), f"Not in Git, so nobody else gets them:\n{self.tree.name}/package.lock\n")
        git("add", f"{self.tree.name}/package.lock")
        self.assertEqual(blood.uncommitted(), 0)
        self.write(self.tree / ".gitignore", "/pkg/collector/slots/names.blood\n/apps/parity/K7/made.blood\n/pkg/sys/own.c\n")
        git("add", f"{self.tree.name}/.gitignore")
        for name in ("pkg/collector/slots/names.blood", "apps/parity/K7/made.blood", "pkg/sys/own.c", ".blood/kept.blood"):
            self.write(self.tree / name)
        with contextlib.redirect_stderr(io.StringIO()) as said:
            self.assertEqual(blood.uncommitted(), 1)
        self.assertEqual(said.getvalue(), f"Not in Git, so nobody else gets them:\n{self.tree.name}/apps/parity/K7/made.blood\n")
        with mock.patch.object(blood, "ROOT", self.tree), contextlib.redirect_stderr(io.StringIO()) as said:
            self.assertEqual(blood.uncommitted(), 1)
        self.assertEqual(said.getvalue(), "Not in Git, so nobody else gets them:\napps/parity/K7/made.blood\n", "after the switch the workspace is the repository")

    def test_a_command_of_another_part_of_the_tool_is_a_file_beside_it(self):
        self.assertIn("there is no tools/blood/compare.py", self.refusal("compare", "K7"))


class Accept(unittest.TestCase):
    def test_incomplete_checks_do_not_remove_a_case(self):
        report = "syntax\tpkg/example/src/example.blood:1:1\tinvalid expression\n"
        with tempfile.TemporaryDirectory() as folder:
            source = Path(folder) / "src/example.blood"
            source.parent.mkdir()
            source.write_text("pub fn example() {}", encoding="utf-8")
            with mock.patch.object(accept, "compiler", side_effect=[(76, report), (0, "")]):
                with self.assertRaisesRegex(SystemExit, "exit 76"):
                    accept.without_refused(Path(folder))
            self.assertEqual(source.read_text(encoding="utf-8"), "pub fn example() {}")

    def test_a_refused_case_is_taken_out_whole(self):
        lines = ["namespace lines", "pub fn one() -> u64 { 1 }", "pub fn two() -> u64 {", "    2", "}", "priv fn three() {}"]
        self.assertEqual(accept.functions(lines), [(5, 6, "three"), (2, 5, "two"), (1, 2, "one")])
        said = "call_aliases\tpkg/order/src/order.blood:122:54\tcall_aliases\n"
        self.assertEqual(accept.REFUSAL.findall(said), [("call_aliases", "order.blood", "122")])


if __name__ == "__main__":
    if sys.argv[1:2] == ["hold"]:
        sys.exit(hold(Path(sys.argv[2]), sys.argv[3], sys.argv[4]))
    if sys.argv[1:2] == ["child"]:
        sys.exit(child(Path(sys.argv[2])))
    unittest.main()
