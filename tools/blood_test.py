"""Tickets across processes and crashes, and what tools/blood.py runs and refuses: python tools/blood_test.py"""
import contextlib
import io
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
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
        for name in (f"blood{blood.EXE}", f"bdev{blood.EXE}", "std-store/std.pack", "stages/old"):
            self.write(source / name, name)
        self.write(self.tree / "toolchain" / "pin.toml", f'[{sys.platform}]\ntoolchain = "{blood.fingerprint(source)}"\n'
                                                         f'compiler = "{blood.sha256(source / f"blood{blood.EXE}")}"\n')
        return source

    def refusal(self, *command):
        said = io.StringIO()
        with contextlib.redirect_stderr(said), contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(blood.main(list(command)), 2)
        return said.getvalue()

    def test_only_the_pinned_toolchain_is_installed_and_run(self):
        source = self.pin()
        self.assertIn("is not installed: python tools/blood.py setup", self.refusal("check"))
        self.write(source / "std-store" / "std.pack", "another library")
        with self.assertRaisesRegex(blood.Refused, f"holds toolchain {blood.fingerprint(source)} with compiler .*, but .* names {blood.pinned()[0]['toolchain']}"):
            blood.install(source)
        self.write(source / "std-store" / "std.pack", "std-store/std.pack")
        installed = blood.install(source)
        self.assertEqual(blood.toolchain(), installed)
        self.assertEqual(sorted(path.name for path in installed.iterdir()), sorted([f"bdev{blood.EXE}", f"blood{blood.EXE}", "std-store"]))
        self.assertEqual(blood.install(None), installed, "a second checkout needs no source")
        self.write(installed / f"blood{blood.EXE}", "another compiler")
        self.assertIn("is not the pinned compiler", self.refusal("check"))

    def test_the_compiler_runs_in_the_tree_inside_its_limits_and_its_answer_is_passed_on(self):
        installed = blood.install(self.pin())
        self.write(self.tree / "pkg" / "game" / "number.blood")
        with mock.patch.object(tickets, "run", return_value=0xC0000005) as run, contextlib.chdir(self.tree.parent):
            self.assertEqual(blood.main(["test", "blood/pkg/game", "-k", "sums"]), 0xC0000005 - 2 ** 32)
        (command, env), options = run.call_args
        self.assertEqual(command, [str(installed / f"blood{blood.EXE}"), "test", "pkg/game", "-k", "sums"])
        self.assertEqual(options, {"cwd": self.tree})
        self.assertEqual({name: env[name] for name in ("BLOOD_JOBS", "BLOOD_THREADS", "BLOOD_JOBSERVER_SLOTS", "BLOOD_CACHE_MAX_GB")},
                         {"BLOOD_JOBS": "4", "BLOOD_THREADS": "4", "BLOOD_JOBSERVER_SLOTS": "12", "BLOOD_CACHE_MAX_GB": "0"})
        self.assertEqual(env["BLOOD_STD_STORE"], str(installed / "std-store"))
        self.assertTrue(env["PATH"].startswith(str(installed) + os.pathsep))
        with mock.patch.dict(os.environ, {"BLOOD_JOBS": "2", tickets.HELD: "timing"}):
            env = blood.environment(installed)
            self.assertEqual((env["BLOOD_JOBS"], "BLOOD_THREADS" in env), ("2", False), "a timed run has no limits but the caller's")

    def test_the_compiler_reads_every_piece_as_it_stands_when_its_turn_comes(self):
        blood.install(self.pin())
        self.write(self.tree.parent / "tools" / "blood" / "refused.py")
        piece, joined = self.tree / "pkg" / "collector" / "air" / "hooks.def", self.tree / "pkg" / "collector" / "native" / "hooks.def"
        self.write(piece, "HOOK(wings, air, NO_MARKS, LOOKS, NEITHER, 0x10, u64, 1, (u64))\n")
        ran = []

        def run(command, env, **options):
            ran.append(joined.read_text(encoding="utf-8").splitlines()[1:])
            return 0

        quiet = self.write(blood.quiet_file(), "the lead times the drag")

        def changed(_):
            self.write(piece, "HOOK(sorties, air, NO_MARKS, LOOKS, NEITHER, 0x10, u64, 1, (u64))\n")
            quiet.unlink()

        with mock.patch.object(tickets, "run", run):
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
        good = "-\tinside\t0x30\tfile\n0x10\treturn\t0x100\ta\n0x10\treturn\t0x200\tb\n0x20\tlayout\t0x300\tc\n0x20\tclass\t5CUnit+2\td\n"
        self.write(sites, head + good)
        self.write(air / "hooks.def", "FAMILY(air, \"air\", OPTIONAL)\nHOOK(wings, air, NO_MARKS, WRITES, AFTER, 0x40, u64, 1, (u64))\nTAP(bases, air, NO_MARKS, LOOKS, NOTICE, 0x30)\n"
                                      "HOOK(costs, air, NO_MARKS, WRITES, BEFORE, 0x50, u64, 3, (u64, u64, u32))\nTAP(ships, air, NO_MARKS, LOOKS, NOTICE, 0x60)\n")
        self.write(air / "linux.def", "AT(wings, 0x500, [rbx+0x8]+0x10)\nAT(bases, 0x600, rcx=rdi)\nEND(wings, 0x540, rax)\nJUMP(wings, 0x540, AFTER, 0x5)\n"
                                      "JUMP(bases, 0x600, PADDING, 0x700)\nAT(costs, 0x800, RESULT_IN_RAX)\nNONE(ships, bases)\n")
        blood.join.join(packages)
        joined = (sites.parent / "places.blood").read_text(encoding="utf-8")
        for line in ("SITES: [(u32, Kind, u32); 3]", "    (0x10, .Return, 0x100)\n    (0x10, .Return, 0x200)\n    (0x20, .Layout, 0x300)\n",
                     'CLASSES: [(u32, str, u64); 1] = [\n    (0x20, "5CUnit", 2)\n]', "LINES: [Line; 4]",
                     "    Line { site: 0x30, place: 0x600, way: .Padding, jump: 0x700, is_end: false, is_entered: false, is_tap: true, only: .Always, first: 0, givens: 2 }\n"
                     "    Line { site: 0x40, place: 0x500, way: .Here, jump: 0x500, is_end: false, is_entered: false, is_tap: false, only: .Always, first: 2, givens: 1 }\n"
                     "    Line { site: 0x40, place: 0x540, way: .After, jump: 0x53b, is_end: true, is_entered: false, is_tap: false, only: .Always, first: 3, givens: 1 }\n"
                     "    Line { site: 0x50, place: 0x800, way: .Here, jump: 0x800, is_end: false, is_entered: true, is_tap: false, only: .Always, first: 4, givens: 4 }\n",
                     # The answer in RAX is argument 1 by its address, and what was second here is third on Windows.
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

    def test_keys_that_run_together_and_data_in_a_block_keep_their_places(self):
        packages = self.tree / "pkg"
        sites, head = packages / "exe" / "linux" / "sites.tsv", "KEY\tKIND\tNATIVE\tFROM\n"
        self.write(sites, head + "0x10\tfunction\t0x100\ta\n0x10\tfunction\t0x200\ta\n0x20\tmerged\t0x10\tb\n0x30\tdata\t0x300+0x38\tc\n")
        blood.join.join(packages)
        joined = (sites.parent / "places.blood").read_text(encoding="utf-8")
        for line in ("    (0x10, .Function, 0x200)\n    (0x30, .Data, 0x338)\n", "MERGED: [(u32, u32); 1] = [\n    (0x20, 0x10)\n]", "BLOCKS: [(u32, u32); 1] = [\n    (0x338, 0x300)\n]"):
            self.assertIn(line, joined)
        self.write(sites, head + "0x20\tmerged\t0x10\tb\n")
        with self.assertRaisesRegex(blood.Refused, "exe/linux/sites.tsv:2: the key 0x10"):
            blood.join.join(packages)

    def test_a_library_with_a_workspace_of_its_own_is_compiled_in_its_folder(self):
        installed = blood.install(self.pin())
        library = self.tree / "vendor" / "bgpu"
        self.write(library / "pkg" / "core" / "core.blood")
        self.write(self.tree / "pkg" / "collector" / "air" / "hooks.def", "no hook, which only the app's own commands refuse\n")
        with mock.patch.object(tickets, "run", return_value=0) as run, contextlib.chdir(self.tree.parent):
            self.assertEqual(blood.compiler("test", ["blood/vendor/bgpu/pkg/core"], tree=library), 0)
        self.assertEqual(run.call_args.args[0], [str(installed / f"blood{blood.EXE}"), "test", "pkg/core"])
        self.assertEqual(run.call_args.kwargs, {"cwd": library})
        with mock.patch.dict(os.environ, {"BATTLEPLAN_BLOOD_BOAT": "elsewhere.py"}), mock.patch.object(blood.subprocess, "call", return_value=0) as call:
            self.assertEqual(blood.compiler("check", [], tree=library), 0)
        self.assertEqual((call.call_args.args[0][1:], call.call_args.kwargs["cwd"]), (["elsewhere.py", "check"], library))
        self.assertIn("hooks.def:1: ", self.refusal("check"))

    def test_a_final_build_starts_from_an_empty_store_of_its_own(self):
        installed = blood.install(self.pin())
        self.write(self.tree / ".blood-fresh" / "journal")
        with mock.patch.object(tickets, "run", return_value=0) as run:
            self.assertEqual(blood.main(["build", "k7.main", "--final", "-o", "k7"]), 0)
        self.assertEqual(run.call_args.args[0], [str(installed / f"blood{blood.EXE}"), "--db", ".blood-fresh", "build", "k7.main", "-o", "k7", "--lto", "thin"])
        self.assertFalse((self.tree / ".blood-fresh").exists())

    def test_what_fills_the_computer_needs_a_heavy_ticket(self):
        self.assertEqual(blood.kind("check", ["pkg/game"]), "heavy", "the first command of a checkout reads everything")
        (self.tree / ".blood").mkdir()
        for command, *arguments in (["check"], ["test", "--guard"], ["lint"], ["build", "k7.main"], ["test", "pkg/game", "--release"]):
            self.assertEqual(blood.kind(command, arguments), "heavy", command)
        for command, *arguments in (["check", "pkg/game"], ["test", "pkg/game"], ["build", "--dev", "k7.main"], ["map"], ["run", "k7.main"]):
            self.assertEqual(blood.kind(command, arguments), "light", command)

    def test_a_command_is_found_before_it_waits_also_without_its_ending(self):
        program = self.write(self.folder / f"program{blood.EXE}")
        program.chmod(0o755)
        with mock.patch.object(tickets, "run", return_value=0) as run:
            self.assertEqual(blood.main(["ticket", "light", "--", str(self.folder / "program"), "-v"]), 0)
            self.assertEqual(run.call_args.args[0], [str(program), "-v"])
            self.assertIn("There is no program no-such-program", self.refusal("ticket", "light", "--", "no-such-program"))
            run.assert_called_once()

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

    def test_a_new_checkout_starts_from_a_copied_store_only_if_the_compiler_opens_it(self):
        self.assertIn("names no worktree with a store", blood.warm())
        donor = self.folder / "donor"
        self.write(donor / "blood" / ".blood" / "store-main" / "k2" / "journal")
        blood.write_json(blood.shared() / "settings.json", {"warm": str(donor)})
        with mock.patch.object(blood, "compiler", return_value=2):
            self.assertIn("did not open the copied store", blood.warm())
        self.assertFalse((self.tree / ".blood").exists())
        with mock.patch.object(blood, "compiler", return_value=1):
            self.assertIn("starts warm", blood.warm())
        self.assertTrue((self.tree / ".blood" / "store-main" / "k2" / "journal").is_file())

    def test_a_program_is_built_for_an_old_processor_and_searched_for_avx(self):
        self.assertIn("blood/apps/cli is not written yet", self.refusal("build", "cli"))
        self.write(self.tree / "apps" / "collector" / "package.blood", '/// The library in the game.\nPackage {\n    name: "collector_app"\n    deps: [Dep { name: "collector" }]\n}\n')
        with mock.patch.object(blood, "compiler", return_value=0) as compiler, mock.patch.object(blood, "wide_instructions", return_value=1):
            self.assertEqual(blood.main(["build", "collector", "--dev"]), 1)
        out = str(self.tree / "build" / "dev" / f"collector{blood.LIBRARY}")
        compiler.assert_called_once_with("build", ["collector_app", "--emit", "cdylib", "--dev", "-o", out], BLOOD_CPU="generic", BLOOD_NO_RELR="1")
        compiler.reset_mock()
        with mock.patch.object(blood, "compiler", compiler), mock.patch.object(blood, "wide_instructions", return_value=0), mock.patch.object(blood.glibc, "check_file", return_value=0) as checked:
            self.assertEqual([blood.main(command) for command in (["build", "collector"], ["build", "k7.main", "--final", "-o", "k7"], ["build", "k7.main", "-o", "k7"])], [0, 0, 0])
        out = str(self.tree / "build" / "release" / f"collector{blood.LIBRARY}")
        self.assertEqual(compiler.call_args_list, [mock.call("build", ["collector_app", "--emit", "cdylib", "--lto", "thin", "-o", out], BLOOD_CPU="generic", BLOOD_NO_RELR="1", FRESH="1"),
                                                   mock.call("build", ["k7.main", "-o", "k7", "--lto", "thin"], BLOOD_CPU="generic", BLOOD_NO_RELR="1", FRESH="1"),
                                                   mock.call("build", ["k7.main", "-o", "k7"], BLOOD_CPU="generic", BLOOD_NO_RELR="1")])
        self.assertEqual(checked.call_args_list, [mock.call(Path(out)), mock.call(self.tree / "k7"), mock.call(self.tree / "k7")])
        with mock.patch.object(blood, "compiler", return_value=0), mock.patch.object(blood.glibc, "check_file", return_value=1):
            self.assertEqual(blood.main(["build", "k7.main", "-o", "k7"]), 1)
        for name in ("k7.main", "cli"):
            self.assertIn("--dev or --final", self.refusal("build", name, "--dev", "--final"))
        wide = [line for line in (b"0:      \tvaddps\t%ymm1, %ymm2, %ymm3", b"4:      \tvmovd\t%eax, %xmm0", b"8:      \tvzeroupper",
                                  b"b:      \taddps\t%xmm1, %xmm2", b"e:      \tverr\t%ax") if blood.WIDE.search(line)]
        self.assertEqual(len(wide), 3)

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

    def test_every_step_of_ci_takes_its_own_ticket_and_waits_for_the_quiet(self):
        blood.install(self.pin())
        self.write(blood.accepted())
        quiet, ran = blood.quiet_file(), []

        def run(command, env, **options):
            ran.append((Path(command[1]).name, tickets.held(), quiet.exists()))
            if len(ran) == 1:
                quiet.write_text("the lead times the drag")
            return 0

        with mock.patch.object(tickets, "run", run), mock.patch.object(tickets.time, "sleep", side_effect=lambda _: quiet.unlink()), \
                mock.patch.object(blood, "uncommitted", return_value=0), contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()) as said:
            self.assertEqual(blood.main(["ci"]), 0)
        self.assertEqual(ran, [(name, {"heavy"}, False) for name in ("ci.py", "test-python.py", "check")])
        self.assertRegex(said.getvalue(), r"^Waiting for a heavy ticket: .*QUIET exists \(the lead times the drag\)\n$")

    def test_ci_stops_at_a_file_that_only_this_checkout_has(self):
        def git(*command):
            subprocess.run(["git", *command], cwd=self.tree.parent, check=True, capture_output=True)

        git("init")
        self.pin()
        git("add", "blood")
        self.write(self.tree.parent / ".gitignore", "/blood/.blood/\n")
        self.write(self.tree / ".blood" / "journal")
        self.write(self.tree / "package.lock", "Lock {}\n")
        with contextlib.redirect_stdout(io.StringIO()) as steps, contextlib.redirect_stderr(io.StringIO()) as said:
            self.assertEqual(blood.main(["ci"]), 1)
        self.assertIn("Stopped there; not run: text, ", steps.getvalue())
        self.assertEqual(said.getvalue(), "Not in Git, so nobody else gets them:\nblood/package.lock\n")
        git("add", "blood/package.lock")
        self.assertEqual(blood.uncommitted(), 0)
        self.write(self.tree / ".gitignore", "/pkg/collector/slots/names.blood\n/apps/parity/K7/made.blood\n/pkg/sys/own.c\n")
        git("add", "blood/.gitignore")
        for name in ("pkg/collector/slots/names.blood", "apps/parity/K7/made.blood", "pkg/sys/own.c", ".blood/kept.blood"):
            self.write(self.tree / name)
        with contextlib.redirect_stderr(io.StringIO()) as said:
            self.assertEqual(blood.uncommitted(), 1)
        self.assertEqual(said.getvalue(), "Not in Git, so nobody else gets them:\nblood/apps/parity/K7/made.blood\n")

    def test_a_unit_marked_done_has_no_stub(self):
        self.write(self.tree / "parity" / "K7.done")
        table = self.write(self.tree / "parity" / "K7.toml", "")
        with self.assertRaisesRegex(blood.Refused, "K7.toml names no folders"):
            blood.stubs()
        table.write_text('folders = ["pkg/collector/air"]\n')
        source = self.write(self.tree / "pkg" / "collector" / "air" / "air.blood", "pub fn wings() -> u64 { sys.missing() }\n")
        with contextlib.redirect_stderr(io.StringIO()) as said:
            self.assertEqual(blood.stubs(), 1)
        self.assertIn("K7: blood/pkg/collector/air/air.blood", said.getvalue())
        source.write_text("pub fn wings() -> u64 { 2 }\n")
        self.assertEqual(blood.stubs(), 0)

    def test_a_command_of_another_part_of_the_tool_is_a_file_beside_it(self):
        self.assertIn("there is no tools/blood/compare.py", self.refusal("compare", "K7"))


class Accept(unittest.TestCase):
    def test_a_refused_case_is_taken_out_whole(self):
        lines = ["namespace lines", "pub fn one() -> u64 { 1 }", "pub fn two() -> u64 {", "    2", "}", "priv fn three() {}"]
        self.assertEqual(accept.functions(lines), [(5, 6, "three"), (2, 5, "two"), (1, 2, "one")])
        said = "[access] rejected call_aliases: call borrows `h` (borrowed at expr 6) (order:order.g) at src/order.blood:122:54 (expr 2)\n   --> src/order.blood:122:54\n"
        self.assertEqual(accept.REFUSAL.findall(said), [("call_aliases", "order.blood", "122")])


if __name__ == "__main__":
    if sys.argv[1:2] == ["hold"]:
        sys.exit(hold(Path(sys.argv[2]), sys.argv[3], sys.argv[4]))
    if sys.argv[1:2] == ["child"]:
        sys.exit(child(Path(sys.argv[2])))
    unittest.main()
