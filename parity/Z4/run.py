"""The collector's core against a game of our own: builds the DLL and the game, plays every scenario, and breaks every
mechanism once to see that a scenario notices.

    python parity/Z4/run.py                    everything: 4 variants of every scenario, then the controls
    python parity/Z4/run.py quick [SCENARIO..] the normal build only, all scenarios or these
    python parity/Z4/run.py variants [SCENARIO..]  the 4 variants without the controls
    python parity/Z4/run.py controls [NAME..]  the controls only, all or these; needs the builds of an earlier run
    python parity/Z4/run.py hooks [TEST..]     every kind of hook alone, in a host of its own (hooks.py)
    python parity/Z4/run.py fall               a bad pointer and a stack that runs over in our own code, on a small library that builds in a minute (fall/)
    python parity/Z4/run.py sites              where our hooks go in the file of the real game, HOI4_EXE, and what the small
                                                     reader finds in the memory of real games, Z4_TRACES
    python parity/Z4/run.py written            the finished writer, and today's app reads what it wrote (written.py)
    python parity/Z4/run.py whole              the same with every unit of the collector: the real reader over what the made-up world has
    python parity/Z4/run.py ship               the DLL as it ships: what it exports and what it can't do
    python parity/Z4/run.py stage FLAVOUR DIR  only writes the sources of one build: game, written, whole, ship, ship-few or ship-rehearsal
    python parity/Z4/run.py game [CASE..]      the script of the first game runs, game.py, played with a program that only
                                                     pretends to be the game (standin.py); takes the ticket of the game
    python parity/Z4/run.py cost [SCENARIO]    what a hooked call costs, and what a whole hour does, with and without the recorder in turn

The compiler runs where tools/blood.py runs it: on the computer that its setting `boat` names, Z4_LANES controls at once, and
PATCHED=1 asks for the patched one. Without such a computer, or with HERE=1, it runs here, one at a time under a heavy ticket of
its own; then BLOOD_HOME names the folder with blood.exe and std-store, or the pinned toolchain is taken. The test's games run
here without a ticket, Z4_JOBS of them side by side and never below normal priority, where a full computer would starve them.
Everything is built below Z4_WORK, or build/Z4. HOI4_EXE adds the checks against the real game's file, which is only
read, and RUST_CLI those with the command line of today's app.

The scenarios `still-*` ask how long the game stands still for us (`host/still.cpp`). Their process has the threads of the real game's
dump of 24 December: 48 of the graphics driver at the lowest priority, 30 of the game's pool and a dozen in other waits, and two that
never sleep. Another program gives the processor three times more to do than it can, for less than a minute. In `still-limited` a job
forbids raising a thread as well, and every thread sleeps now and then, as in a paused game; there it is enough that the processor has
no time left, for then a thread of the lowest priority never gets a turn. The beating heart in it is always the first to get a processor, so what it misses the whole game misses.
`hooks many` places 170 hooks, as many as the finished collector will have, and beside it does what today's collector does, rebuilt
from hook.rs and hook/shared.rs, for its DLL runs in nothing but the game.

The game's own hooks, readers and recording take the place of the real ones (`dll/`), and so do the two files of the core that
a test must have otherwise: where the sites lie, and the places where a test makes us fail. All else is what ships.
"""
import concurrent.futures
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import threading
import time

HERE = Path(__file__).resolve().parent
TREE = HERE.parents[1]
ROOT = TREE.parent
sys.path[:0] = [str(HERE), str(HERE / "fall"), str(ROOT / "tools" / "blood"), str(ROOT / "tools")]
import blood
import controls
import fall
import game
import hooks
import join
import pace
import play_on
import tickets
import whole_game
import written

WORK = Path(os.environ.get("Z4_WORK") or TREE / "build" / "Z4")
PACKAGES = ("codec", "collector", "engine", "exe", "game", "record", "sys", "x86")
SCENARIOS = """play crowded held unproved unreadable within overrun hour-pending double-hour inside-update cut frame-memory poor poor-thread
    poor-for-good part-written unnamed straggler straggler-foreign sleeper functions stale-throw stale-trap trap-before trap-after
    trap-escaped trap-read trap-held trap-part trap-job trap-tell trap-tell-held trap-locked-read trap-locked-hook trap-storm refused question-trap trap-write trap-written trap-runtime trap-steps
    trap-for-good throw-1 throw-2 throw-3 raise-1 raise-3 passing ended parked standing slow-writer lingering ending exit-inside refuse
    blocked quit quit-reading repeat
    kinds throw-call throw-table inside-table stray straggler-tail load load-unseen load-while-reading refused-family refused-alone busy-family files long-path witness-slow slow-finish slow-answers between requests
    not-continued damaged-length cores cores-four exceptions trap-nested trap-nobody bad-pointer-read bad-pointer-hook too-deep-read too-deep-hook bad-pointer-part too-deep-part bad-pointer-job too-deep-job bad-pointer-held too-deep-held bad-pointer-locked too-deep-locked too-deep-heap look-only trap-hour paused paused-held
    times cold cold-unfelt blind first-frame double-world last-hour backlog opens-first still-inside undone witness-hook witness-reading trap-standing trap-look
    still-late still-late-list still-woken still-classes still-queued still-asleep still-untold still-together still-many still-namesake still-ours-inside still-fences still-comes-and-goes still-late-out still-late-then-busy
    still-late-then-busy-out still-late-then-inside still-call-then-inside notes notes-far notes-long notes-trap notes-halfway notes-worlds notes-many own-store next-batch after-batch held-up helps busy-writer tell-writes tell-load load-often tell-next cut-short slow-reader tell-held held-no-room held-load tell-stop images still-batches still-own-pace still-hurried still-dozing still-steps still-full still-limited still-reading still-reading-limited still-gate
    starved under-way under-way-idle never-over nested looked-at looked-outside numbered load-inside killed busy-full busy-four tap-standing killed-inside""".split()
FILLS_THE_PROCESSOR = ("still-batches", "still-full", "still-limited", "still-reading", "still-reading-limited", "still-gate", "busy-full", "busy-four")
VARIANTS = {"normal": ("normal", {}), "generic": ("generic", {}), "scrubbed": ("normal", {"BLOOD_RT_SCRUB": "1"}), "guarded": ("normal", {"BLOOD_RT_GUARD": "1"})}
AT_HELD = 17
NOBODY_THERE = 75
SIDE_BY_SIDE, LANES = int(os.environ.get("Z4_JOBS", "2")), int(os.environ.get("Z4_LANES", "2"))
ALONE, PLAYING = threading.Lock(), threading.BoundedSemaphore(SIDE_BY_SIDE)
KEPT = {"core", "hook", "slots", "timing", "memory", "raw", "projection", "workers", "runtime", "native"}


def toolchain():
    if home := os.environ.get("BLOOD_HOME"):
        return Path(home)
    return blood.toolchain()


def environment(**more):
    home = toolchain()
    llvm = Path(os.environ.get("ProgramFiles", "C:/Program Files")) / "LLVM" / "bin"
    return {**os.environ, "PATH": os.pathsep.join([str(home), str(llvm), os.environ["PATH"]]), "BLOOD_STD_STORE": str(home / "std-store"),
            "BLOOD_JOBS": "4", "BLOOD_THREADS": "4", "BLOOD_JOBSERVER_SLOTS": "12", "BLOOD_CACHE_MAX_GB": "0", **more}


def apart(**more):
    """What the test's game starts with. The three folders keep today's app, which a scenario starts, away from the user's own
    data. The compiler must not get them: it has its packages there."""
    user = WORK / "user"
    user.mkdir(parents=True, exist_ok=True)
    return environment(LOCALAPPDATA=str(user), APPDATA=str(user), BATTLEPLAN_CACHE=str(user / "cache"), **more)


def edit(path, *pairs):
    text = path.read_text(encoding="utf-8")
    for old, new in pairs:
        if text.count(old) != 1:
            raise SystemExit(f"{path}: {text.count(old)} places like {old!r}")
        text = text.replace(old, new)
    path.write_text(text, encoding="utf-8", newline="\n")


def sources(name, work=None):
    """Where the sources of one build are put together. The other computer keeps a store for each folder's name."""
    return (work or WORK) / name / f"z4-{name}" / "blood"


def as_repository(source):
    """The script of the setting `boat` sends what a repository holds, after joining its pieces. These are joined already, and one
    of the joined files is meant to differ."""
    top, joined = source.parent, source.parent / "tools" / "blood" / "join.py"
    joined.parent.mkdir(parents=True, exist_ok=True)
    joined.write_text("def join(packages):\n    pass\n", encoding="utf-8")
    (top / ".gitignore").write_text(".blood*/\n", encoding="utf-8")
    if not (top / ".git").is_dir():
        subprocess.run(["git", "init", "--quiet"], cwd=top, check=True)
    subprocess.run(["git", "-c", "core.autocrlf=false", "add", "--all"], cwd=top, check=True)


def stage(flavour, to):
    """Writes the sources of one build. `ship-turns` and `game-turns` are `ship` and `game` for turns.py, and take turns instead of reading. `ship` is the repository's own; `ship-few` places only the hooks that no recording can
    be without, for the first look at the real game; `ship-rehearsal` can also fail on purpose; `game` has the test's hooks,
    readers and recording instead of the real ones. The folders of pkg/collector that every build has are KEPT: a unit's own need no
    word here."""
    flavour, takes_turns = flavour.removesuffix("-turns"), flavour.endswith("-turns")
    for old in to.iterdir() if to.is_dir() else ():
        if old.name != ".blood":
            shutil.rmtree(old) if old.is_dir() else old.unlink()
    for name in PACKAGES:
        shutil.copytree(TREE / "pkg" / name, to / "pkg" / name, ignore=shutil.ignore_patterns("*_tests.blood", "vectors", ".blood"))
    shutil.copytree(TREE / "apps" / "collector", to / "apps" / "collector")
    for name in ("blood-lint.json", "package.lock"):
        shutil.copy(TREE / name, to / name)
    (to / "workspace.blood").write_text('/// One build of the collector.\nWorkspace { members: ["pkg/*", "apps/*"] }\n', encoding="utf-8", newline="\n")
    core, app = to / "pkg" / "collector", to / "apps" / "collector"
    is_test, is_whole, kept = flavour in ("game", "written", "whole"), flavour == "whole", KEPT | ({"spool"} if flavour == "written" else set())
    if flavour == "ship-few":
        (core / "world" / "hooks.def").unlink()
        for path in core.rglob("hooks.def"):
            if path.relative_to(core).parts[0] not in KEPT - {"workers"}:
                path.write_text("".join(line for line in path.read_text(encoding="utf-8").splitlines(True) if line.startswith(("FAMILY(", "MARKS("))), encoding="utf-8", newline="\n")
    if flavour == "game":
        shutil.rmtree(core / "workers" / "commands")
    if flavour == "written":
        (core / "workers" / "commands" / "hooks.def").unlink()
        places = core / "workers" / "commands" / "places.blood"
        places.write_text(places.read_text(encoding="utf-8").partition("/// The game's threads wait for each other here")[0], encoding="utf-8", newline="\n")
        asks = "pub fn {}(mut taken: Taken) -> bool needs {{ collector.slots.Native {}}} {{\n{}"
        edit(places, *((asks.format(name, "", ""), asks.format(name, ", collector.core.Rehearsal ", trap)) for name, trap in (("take", "    collector.core.rehearse(.LockedHook)\n"), ("end", ""))))
        edit(core / "spool" / "spool.blood", ("QUEUE.with({ mut queue => queue.verification.clone() })", "QUEUE.with({ mut queue =>\n        collector.core.rehearse(.Queue)\n        queue.verification.clone()\n    })"),
             ("QUEUE.with({ mut queue => queue.ask(token, campaign, asked, begun) })", "QUEUE.with({ mut queue =>\n        collector.core.rehearse(.Queue)\n        queue.ask(token, campaign, asked, begun)\n    })"),
             ("pub fn ask(token: str, campaign: str, asked: Asked) -> Answered needs { collector.core.Core, collector.slots.Native } {", "pub fn ask(token: str, campaign: str, asked: Asked) -> Answered needs { collector.core.Core, collector.slots.Native, collector.core.Rehearsal } {"),
             ("SAID.with { mut said => said.progress = progress.clone() }", "SAID.with { mut said =>\n        collector.core.rehearse(.Said)\n        said.progress = progress.clone()\n    }"),
             ("    let placed = writer.place(mut given)\n", "    collector.core.rehearse(.Writer)\n    let placed = writer.place(mut given)\n"))
    if is_test and not is_whole:
        (core / "workers" / "balance" / "hooks.def").unlink()
    if flavour == "ship-rehearsal":
        shutil.copy(HERE / "dll" / "core" / "world_now.blood", core / "core")
    if is_test or flavour == "ship-rehearsal":
        shutil.copy(HERE / "dll" / "core" / "rehearsal.blood", core / "core")
        shutil.copy(HERE / "dll" / "native" / "rehearsal.c", app / "native")
        edit(app / "package.blood", ('"native/walk.c",', '"native/walk.c", "native/rehearsal.c",'), ('"-std=c17",', '"-std=c17", "-DREHEARSAL",'), ('"hooks_*"]', '"hooks_*", "blood_cdylib_die"]'))
        edit(core / "package.blood", ('"slots_*",', '"slots_*", "blood_cdylib_die",'))
        if flavour in ("ship-rehearsal", "whole"):
            with_hours_unread(core)
        manifest = core / "package.blood"
        manifest.write_text(manifest.read_text(encoding="utf-8").replace('c_flags: ["-std=c17",', 'c_flags: ["-std=c17", "-DREHEARSAL",'), encoding="utf-8", newline="\n")
    if is_test:
        for folder in core.iterdir():
            if folder.is_dir() and folder.name not in kept and not is_whole:
                shutil.rmtree(folder)
        shutil.copytree(HERE / "dll" / "testgame", core / "testgame")
        if not is_whole:
            shutil.copytree(HERE / "dll" / ("capture" if flavour == "game" else "hours"), core / "capture")
        if flavour == "game":
            shutil.copytree(HERE / "dll" / "spool", core / "spool")
            doors = "".join(f'    @c_symbol("collector_testgame_{name}") fn testgame_{name}() -> std.ffi.CFn<fn(u64) -> u32>\n' for name in ("part", "job"))
            edit(core / "workers" / "crew.blood", ("    priv fn start(crew: u32", f"{doors}    priv fn start(crew: u32"))
        for name in ("hooks.def",) if is_whole else ("places.blood", "hooks.def"):
            shutil.copy(HERE / "dll" / "core" / name, core / "core")
        if not is_whole:
            for name in ("loading.blood", "native_hookup.blood", "native_session.blood"):
                (core / "core" / name).unlink()
        if is_whole:
            with_every_unit(to)
        shutil.copy(HERE / "dll" / "app" / "looks.blood", app)
        edit(core / "hook" / "publication.blood",
             ('    priv fn occupied() -> u32 = "core_occupied";\n', '    priv fn occupied() -> u32 = "core_occupied";\n    priv fn reach(place: u32) -> u32 = "core_reach";\n'),
             ("    let found = hold_everyone(mut threads, mut round)\n", f"    let found = hold_everyone(mut threads, mut round)\n    if Passages.reach({AT_HELD}) != 0 {{ trap_on_purpose([]) }}\n"),
             ("priv fn anyone_in(", "priv fn trap_on_purpose(nothing: [u64]) { assert nothing[nothing.len()] == 0 }\npriv fn anyone_in("))
        (core / "core" / "slots.txt").write_text("".join(line for line in (core / "core" / "slots.txt").read_text(encoding="utf-8").splitlines(True) if is_whole or "Sites" not in line), encoding="utf-8", newline="\n")
    if takes_turns:
        with_turns(to)
    for made in ("native/hooks.def", "slots/names.blood", "timing/names.blood"):
        (core / made).unlink(missing_ok=True)
    (app / "callbacks.blood").unlink(missing_ok=True)
    foreign = [path.relative_to(to).as_posix() for name in PACKAGES for path in (to / "pkg" / name).rglob("*") if path.is_file() and not (TREE / "pkg" / name / path.relative_to(to / "pkg" / name)).is_file()]
    if flavour.startswith("ship") and (foreign := [name for name in foreign if not name.endswith("core/world_now.blood")]):
        raise SystemExit(f"{to} holds files that the tree does not have: {', '.join(foreign[:5])}. Stage into an empty folder.")
    rejoin(to, flavour)
    names_nothing_left_out(to, flavour)


def with_hours_unread(core):
    """The real reader leaves an hour unread behind its clock on demand, and hands over tables that the real writer has to refuse: they are told as of the hour itself, which the recording can't hold yet."""
    owed, handed = "    if capture.loaded == 0 && head.hour.to_i64() != capture.hour { return reader.give_up_in(world, seen) }\n", "    if !collector.spool.hand_over(move hour) { return false }\n"
    edit(core / "capture" / "capture.blood", (owed, owed + "    if collector.core.leaves_unread(seen.campaign, seen.load_signal) { return reader.give_up_in(world, seen) }\n"),
         (handed, "    if collector.core.spoils_some() { hour.spoil([.RelationOpinions, .RelationTuples, .ResearchTechnologies, .CountryStabilityInputs, .CountryStabilityLines]) }\n" + handed))
    with (core / "spool" / "hour.blood").open("a", encoding="utf-8", newline="\n") as hour:
        hour.write("\npub fn Hour.spoil(mut hour: Hour, tables: [record.tables.Table]) { for table in tables { hour.given.tables[std.arena.Ordinal.index(table)] = .Same { since: hour.given.hour } } }\n")


def with_every_unit(to):
    """The whole collector over a game that has a clock, countries and their powers where the real one has them (`host/laid.cpp`), and nothing but zeros everywhere else. Each site lies at its place in the reference build, behind `game_image`. The
    hooks are those of the test's game that change something, and those that see it load; the units' own find no function here and stay out by name."""
    core = to / "pkg" / "collector"
    names, written = "names strikes forecasts looks points politics_changes worlds".split(), core / "testgame" / "hooks.def"
    is_out = re.compile(rf"^\w+\((?:{'|'.join(names)}),|^\w+\((\w+), (?:{'|'.join(names)})[,)]")
    lines = written.read_text(encoding="utf-8").splitlines(True)
    gone = {found[1] for line in lines if (found := is_out.search(line)) and found[1]}
    kept = (line for line in lines if not is_out.search(line) and not ((note := re.match(r"NOTE\((\w+)", line)) and note[1] in gone))
    written.write_text("".join(kept).replace(", USES(points))", ")"), encoding="utf-8", newline="\n")
    (core / "world" / "hooks.def").write_text('FAMILY(world_lifetime, "world_lifetime", "invalidates every retained native observer across world loads")\n'
        "TAP(world_reset, world_lifetime, NO_MARKS, VOIDS, NEITHER, BY_NAME)\nCOUNTED(world_delete, world_lifetime, NO_MARKS, VOIDS, NEITHER, BY_NAME)\nHOOK(world_load, world_lifetime, NO_MARKS, VOIDS, NEITHER, BY_NAME, u64, 2, (u64, u64))\n", encoding="utf-8", newline="\n")
    callbacks = core / "testgame" / "callbacks.blood"
    before, _, rest = callbacks.read_text(encoding="utf-8").partition("priv const NAME_BYTES: u64 = 256\n")
    callbacks.write_text(before + rest[rest.index("pub fn strike_before("):], encoding="utf-8", newline="\n")
    places = HERE / "dll" / "core" / "places.blood"
    named, find = (re.search(form, places.read_text(encoding="utf-8"), re.S | re.M)[0] for form in (r"^pub fn named\([^\n]*\n", r"^priv fn find_place\(.*?^\}\n"))
    real = core / "core" / "places.blood"
    text = real.read_text(encoding="utf-8")
    at, end = text.index("/// The place of one line of hooks.def."), text.index("priv fn place_of(")
    text = f"{text[:at]}{named}{find}/// The test's world never moves.\npriv fn world_now() -> u64 needs {{ Win }} {{ named(c\"game_world\") }}\n{text[end:]}"
    real.write_text(text, encoding="utf-8", newline="\n")
    edit(real, ("commands: move commands, base })", "commands: move commands, base: engine.memory.read<u64>(named(c\"game_image\")) ?? 0 })"))
    for path in core.rglob("*.blood"):
        text = path.read_text(encoding="utf-8")
        made = re.sub(r"exe\.sites\.Sites\.Installed\((\w+)\.sites, \1\.words\)", r"exe.sites.Sites.Synthetic(exe.sites.Synthetic { base: \1.base })", text)
        if made != text:
            path.write_text(made, encoding="utf-8", newline="\n")
    edit(core / "capture" / "families.blood", ("        .WorldLifetime | .Batches | .Hours => .Nothing\n", "        .WorldLifetime | .Batches | .Hours | .Stocks | .Forts | .Widenings | .Orders | .CommandsAlike => .Nothing\n"))
    with written.open("a", encoding="utf-8", newline="\n") as lines:
        lines.write('FAMILY(commands_alike, "commands_alike", OPTIONAL)\nCOUNTED(passage, commands_alike, NO_MARKS, LOOKS, NOTICE, BY_NAME)\n')
    edit(callbacks, ("    let sum = work_widely(notice)\n    notice.call.report([sum, notice.register(.Rcx), notice.register(.R11), notice.call.caller, 0, 0])\n",
        "    let _ = notice\n    let _ = collector.core.LOCATED.look { found => provide { exe.sites.Sites.Synthetic(exe.sites.Synthetic { base: found.base }), engine.memory.Known.Nothing } { collector.capture.sampling.sample_roster(.Some(0)) } }\n"))
    edit(core / "capture" / "sampling" / "roster.blood", ("pub fn sample_roster(hour: Option<i32>) needs { engine.memory.Game, collector.slots.Native, collector.workers.Observing } {", "pub fn sample_roster(hour: Option<i32>) needs { engine.memory.Game, collector.slots.Native, collector.workers.Observing, collector.core.Rehearsal } {"),
         ("    if !collector.slots.Slot.CaptureRosterRead.replace(UNREAD, READING) { return }\n", "    if !collector.slots.Slot.CaptureRosterRead.replace(UNREAD, READING) { return }\n    collector.core.rehearse(.LockedHook)\n"))


def with_turns(to):
    """After two days that are read as always nothing is read any more, and behind each hour's end stands one of the turns of dll/native/turns.c."""
    core, app = to / "pkg" / "collector", to / "apps" / "collector"
    shutil.copy(HERE / "dll" / "native" / "turns.c", app / "native")
    edit(app / "package.blood", ('"native/moments.c",', '"native/moments.c", "native/turns.c",'))
    edit(app / "native" / "ledger.c", ("void core_hour_ends(i64 number) {\n", "void core_turn_hour_ends(i64 hour);\nvoid core_hour_ends(i64 number) {\n    core_turn_hour_ends(number);\n"))
    reader, head = next((path, found[0]) for path in (core / "capture").glob("*.blood") if (found := re.search(r"^pub fn read\(capture: collector\.core\.Capture\) -> collector\.core\.Answer needs \{[^}\n]*\} \{\n", path.read_text(encoding="utf-8"), re.M)))
    edit(app / "native" / "shells.c", ("static const Rules *rules_of(u32 hook);\n", "static const Rules *rules_of(u32 hook);\nextern _Atomic(u32) core_deaf;\nstatic __forceinline int is_deaf(const Rules *rules) { return atomic_load_explicit(&core_deaf, memory_order_relaxed) && rules->duty != HOUR && rules->duty != BATCH && rules->duty != VOIDS; }\n"),
         ("    call->watched = atomic_load_explicit(&core_watching, memory_order_acquire) ? ASKED : 0;\n", "    call->watched = atomic_load_explicit(&core_watching, memory_order_acquire) && !is_deaf(rules) ? ASKED : 0;\n"),
         ("    call->watched = atomic_load_explicit(&core_watching, memory_order_acquire);\n", "    call->watched = atomic_load_explicit(&core_watching, memory_order_acquire) && !is_deaf(rules);\n"))
    whole = re.sub(r"needs \{[^}\n]*\}", "needs { collector.core.Capturing }", head)
    edit(reader, (head, f"""{whole}    let turn = collector.workers.Crews.turn(capture.hour)
    if turn == 0 {{
        let answer = read_hour(capture)
        collector.workers.Crews.turn_noted()
        return answer
    }}
    collector.core.reading_is_over()
    collector.workers.Crews.turn_beside(turn)
    .Unreadable
}}
{head.replace("pub fn read(", "priv fn read_hour(")}"""))
    edit(core / "workers" / "crew.blood", ('    priv fn looks() = "core_moment_looks"\n', '    priv fn looks() = "core_moment_looks"\n    fn turn(hour: i64) -> u32 = "core_turn"\n    fn turn_noted() = "core_turn_noted"\n    fn turn_beside(kind: u32) = "core_turn_beside"\n    fn turns(mut out: [u64]) -> u64 = "core_turns"\n'))
    edit(core / "workers" / "moments.blood", ("    pub waited: Waits\n", "    pub waited: Waits\n    pub turns: Vec<u64>\n"), ("        waited: Waits {", "        turns: turns_so_far()\n        waited: Waits {"),
         ("priv fn steps_of(", "priv fn turns_so_far() -> Vec<u64> needs { Crews } {\n    let none: Vec<u64> = []\n    let turns: Vec<u64> = [0u64 for _ in 0..Crews.turns(mut none)]\n    let _ = Crews.turns(mut turns)\n    turns\n}\npriv fn steps_of("))
    edit(to / "pkg" / "engine" / "memory" / "memory.blood", ('    fn hint(address: u64, length: u64) = "engine_hint"\n', '    fn hint(address: u64, length: u64) = "engine_hint"\n    fn note(address: u64, length: u64) = "engine_note_lines"\n'),
         ("        let word: u64 = 0\n        let read = match width {", "        Batched.note(address, width)\n        let word: u64 = 0\n        let read = match width {"),
         ("        to.len() == 0 || (is_readable_range", "        Batched.note(address, to.len())\n        to.len() == 0 || (is_readable_range"),
         ("        assert to.len() >= objects.len() * stride\n        let readable", "        assert to.len() >= objects.len() * stride\n        for object in objects { for part in parts { Batched.note(object.wrapping_add(part.from), part.length) } }\n        let readable"),
         ("{ Batched.copy_spans(spans, mut to) }", "{\n        for span in spans { Batched.note(span.address, span.length.to_u64()) }\n        Batched.copy_spans(spans, mut to)\n    }"))


def names_nothing_left_out(to, flavour):
    """What a build keeps may name nothing of the folders it leaves out. The compiler says so too, minutes later and only to whoever
    builds this flavour."""
    folders = [{path.parent.relative_to(top / "pkg" / "collector").as_posix().replace("/", ".") for path in (top / "pkg" / "collector").rglob("*.blood")} for top in (TREE, to)]
    gone = re.compile(rf"\bcollector\.(?:{'|'.join(map(re.escape, sorted(folders[0] - folders[1] - {'.'}, key=len, reverse=True)))})\b") if folders[0] - folders[1] else None
    for path in (path for folder in ("pkg/collector", "apps/collector") for path in (to / folder).rglob("*.blood")) if gone else ():
        for at, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            if named := gone.search(line.partition("//")[0]):
                raise SystemExit(f"{path.relative_to(to).as_posix()}:{at}: names {named[0]}, which the build {flavour} leaves out")


def rejoin(to, flavour):
    join.join(to / "pkg")
    if flavour in ("game", "written", "whole"):
        path = to / "apps" / "collector" / "callbacks.blood"
        text = path.read_text(encoding="utf-8")
        path.write_text(text.replace("collector.core.Rehearsal }", "collector.core.Rehearsal, std.sys.Clock.Live, std.mem.Arena }"), encoding="utf-8", newline="\n")


def run(command, log, timeout, cwd=None, **env):
    """Runs a program to its end, or ends it and what it started. Answers its exit code."""
    with open(log, "ab") as out:
        started = subprocess.Popen(command, stdout=out, stderr=subprocess.STDOUT, cwd=cwd, env=environment(**env))
        try:
            return started.wait(timeout)
        except subprocess.TimeoutExpired:
            subprocess.run(["taskkill", "/F", "/T", "/PID", str(started.pid)], capture_output=True)
            return 124


def compiler(words, log, cwd, **env):
    if (script := blood.setting("boat")) and not os.environ.get("HERE"):
        if cwd != TREE:
            as_repository(cwd)
        code = run([sys.executable, script, *words], log, 5400, cwd=cwd, **env)
        if code != NOBODY_THERE:
            return code
    with ALONE, blood.ticket(["heavy"], f"Z4: {' '.join(words[:2])}"):
        return run([str(toolchain() / "blood.exe"), *words], log, 5400, cwd=cwd, **env)


def compile_dll(source, out, log, package="collector_dll", **env):
    for _ in range(3):
        if compiler(["build", package, "--emit", "cdylib", "-o", str(out)], log, source, **env) == 0:
            return out.is_file()
        if "probe timed out" not in log.read_text(encoding="utf-8", errors="replace").splitlines()[-1]:
            return False
    return False


def build_dll(variant, flavour="game"):
    source, log = sources(variant), WORK / f"build-{variant}.log"
    log.unlink(missing_ok=True)
    stage(flavour, source)
    env = {"BLOOD_CPU": "generic"} if variant != "normal" else {}
    if variant == "normal":
        for verb in ("check", "lint"):
            if compiler([verb], log, source):
                return failed(f"{verb} of the DLL", log)
    return compile_dll(source, WORK / variant / "collector.dll", log, **env) or failed(f"building the {variant} DLL", log)


def build_host():
    log, objects = WORK / "build-host.log", []
    log.unlink(missing_ok=True)
    (WORK / "host").mkdir(parents=True, exist_ok=True)
    clang = shutil.which("clang++", path=environment()["PATH"])
    for source in sorted((HERE / "host").glob("*.[cS]*")):
        if source.suffix not in (".cpp", ".S"):
            continue
        out = WORK / "host" / f"{source.name}.obj"
        flags = [] if source.suffix == ".S" else ["-std=c++20", "-O2", "-Wall", "-Wextra", "-Werror", "-fasync-exceptions", "-D_CRT_SECURE_NO_WARNINGS"]
        if run([clang, "--target=x86_64-pc-windows-msvc", *flags, "-c", str(source), "-o", str(out)], log, 300):
            return failed(f"compiling {source.name}", log)
        objects.append(str(out))
    return run([clang, "--target=x86_64-pc-windows-msvc", *objects, "-lbcrypt", "-Xlinker", "/STACK:4194304", "-o", str(WORK / "host.exe")], log, 300) == 0 or failed("linking the game", log)


def failed(what, log):
    print(f"FAIL {what}\n{chr(10).join(log.read_text(encoding='utf-8', errors='replace').splitlines()[-40:])}", flush=True)
    return False


def remove_tree(folder):
    whole = str(folder.resolve())
    long = whole if whole.startswith("\\\\?\\") else f"\\\\?\\UNC\\{whole[2:]}" if whole.startswith("\\\\") else f"\\\\?\\{whole}"
    target = Path(long) if os.name == "nt" else folder
    shutil.rmtree(target, ignore_errors=True)


def play(dll, folder, scenario, patience=300, **env):
    """One scenario, in a process of its own. Answers its lines and its exit code."""
    remove_tree(folder)
    folder.mkdir(parents=True)
    log = folder.with_suffix(".log")
    log.unlink(missing_ok=True)
    with PLAYING, open(log, "wb") as out, open(folder.with_suffix(".err"), "wb") as err:
        started = subprocess.Popen([str(WORK / "host.exe"), str(dll), str(folder), scenario, str(patience)], stdout=out, stderr=err, env=apart(**env))
        try:
            code = started.wait(patience + 60)
        except subprocess.TimeoutExpired:
            started.kill()
            code = 124
    lines = log.read_text(encoding="utf-8", errors="replace").replace("\r", "").splitlines()
    return lines, code


def judged(variant, scenario):
    build, env = VARIANTS[variant]
    folder = WORK / "runs" / f"{variant}-{scenario}"
    lines, code = play(WORK / build / "collector.dll", folder, scenario, **env)
    if scenario == "quit":
        lines.append("PASS the game quits with the hooks in place, with its own exit code" if code == 7 else f"FAIL the game quit with {code}")
        with open(folder.with_suffix(".log"), "wb") as out:
            done = subprocess.run([str(WORK / "host.exe"), str(WORK / build / "collector.dll"), str(folder), "after-quit"], stdout=out, stderr=subprocess.DEVNULL, env=apart(**env), timeout=400)
        lines += folder.with_suffix(".log").read_text(encoding="utf-8", errors="replace").replace("\r", "").splitlines()
        code = done.returncode
    if not any(line.startswith("END") for line in lines):
        lines.append(f"FAIL it died with {code} before its end")
    elif code and not any(line.startswith("FAIL") for line in lines):
        lines.append(f"FAIL it ended with {code}")
    remove_tree(folder)
    lines = [line for line in lines if not line.startswith("END")]
    folder.with_suffix(".log").write_text("\n".join(lines) + "\n", encoding="utf-8")
    return variant, scenario, lines


def scenarios(variants, names):
    """Plays the scenarios. Those that fill the processor on purpose come last and one at a time, so that no other starves beside
    them."""
    jobs = [(variant, name) for name in names for variant in variants]
    jobs.sort(key=lambda job: job[1] not in ("repeat", "poor", "trap-steps", "crowded", "ending"))
    results, started = {}, time.monotonic()
    for filling in (False, True):
        with concurrent.futures.ThreadPoolExecutor(1 if filling else SIDE_BY_SIDE) as pool:
            for variant, name, lines in pool.map(lambda job: judged(*job), [job for job in jobs if (job[1] in FILLS_THE_PROCESSOR) == filling]):
                results[variant, name] = lines
                wrong = [line for line in lines if line.startswith(("FAIL", "INFO"))]
                if any(line.startswith("FAIL") for line in wrong):
                    print(f"-- {variant} / {name}\n" + "\n".join(wrong), flush=True)
    lines = [line for found in results.values() for line in found]
    for line in sorted({line for line in lines if line.startswith("NOT RUN")}):
        print(line)
    for (variant, name), found in results.items():
        for line in found:
            if line.startswith("NOTE"):
                print(f"{variant} / {name}: {line}")
    counted = {word: sum(line.startswith(word) for line in lines) for word in ("PASS", "FAIL", "NOT RUN")}
    print(f"scenarios: {len(jobs)} runs, {counted['PASS']} PASS, {counted['FAIL']} FAIL, {counted['NOT RUN']} NOT RUN, in {time.monotonic() - started:.0f} s", flush=True)
    return counted["FAIL"] == 0


def control_lane(lane, names):
    """Works its controls off in one copy of the sources, so only what a control breaks is built again."""
    source, results, staged, clean = sources(f"lane-{lane}"), [], None, {}
    for name in sorted(names, key=lambda name: name in controls.OF_THE_WRITER):
        if staged != (flavour := "written" if name in controls.OF_THE_WRITER else "game"):
            stage(flavour, source)
            staged, clean = flavour, {path: path.read_bytes() for path in source.rglob("*") if path.is_file() and ".blood" not in path.parts}
        where, words, broken, edits = controls.CONTROLS[name]
        log, dll = WORK / "controls" / f"{name}.build", WORK / "controls" / f"{name}.dll"
        log.unlink(missing_ok=True)
        try:
            for file, old, new in edits:
                edit(controls.place(source, file), (old, new))
        except SystemExit as wrong:
            results.append(f"FAIL control {name}: {wrong}")
        else:
            rejoin(source, staged)
            if compile_dll(source, dll, log):
                for scenario in where.split():
                    lines, code = play(dll, WORK / "controls" / f"{name}-{scenario}", scenario, controls.PATIENCE.get(name, 400))
                    results.append(controls.judge(name, scenario, lines, code))
                    shutil.rmtree(WORK / "controls" / f"{name}-{scenario}", ignore_errors=True)
            else:
                failed(f"building control {name}", log)
                results.append(f"FAIL control {name} can't be built")
        print(results[-1], flush=True)
        for path, content in clean.items():
            if not path.is_file() or path.read_bytes() != content:
                path.write_bytes(content)
        dll.unlink(missing_ok=True)
        dll.with_suffix(".lib").unlink(missing_ok=True)
    return results


def run_controls(names, lanes=LANES):
    (WORK / "controls").mkdir(parents=True, exist_ok=True)
    started = time.monotonic()
    with concurrent.futures.ThreadPoolExecutor(lanes) as pool:
        results = [line for lane in pool.map(lambda at: control_lane(at, names[at::lanes]), range(lanes)) for line in lane]
    bad = [line for line in results if not line.startswith("PASS")]
    print(f"controls: {len(results)} runs of {len(names)} controls, {len(results) - len(bad)} fail as they must, {len(bad)} don't, in {time.monotonic() - started:.0f} s", flush=True)
    return not bad


def disassembled(dll):
    """The instructions of a DLL that need AVX, and the functions they are in."""
    text = subprocess.run([shutil.which("llvm-objdump", path=environment()["PATH"]), "-d", "--no-show-raw-insn", str(dll)], capture_output=True, text=True, check=True).stdout
    return [line.split("\t", 1)[1] for line in text.splitlines() if re.search(r"%[xyz]mm|vzero", line) and re.match(r"\s*[0-9a-f]+:\s+\tv", line)]


def says(ok, what):
    print(f"{'PASS' if ok else 'FAIL'} {what}", flush=True)
    return ok


def wide_instructions(dll):
    import blood
    return blood.wide_code(dll, blood.KEEPS_WIDE["collector"])


def is_harmless(dll, name):
    """Nobody can make this DLL fail on purpose."""
    read = shutil.which("llvm-readobj", path=environment()["PATH"])
    names = re.findall(r"Name: (\S+)", subprocess.run([read, "--coff-exports", str(dll)], capture_output=True, text=True, check=True).stdout)
    ok = says(bool(names) and not [name for name in names if re.search("rehears|reach|look$|stopped|functions|die|enlist|gate", re.sub("propagate|aggregate", "", name))], f"{name}: nobody outside can make it fail or look into it: it exports {', '.join(names)}")
    return says(b"alloc_fault requested but this collector" in dll.read_bytes(), f"{name}: a failure that collector.json asks for is refused by name") and ok


def leaves_a_stranger(dll, name):
    """Loaded into a program that isn't the game it refuses, and leaves nothing behind."""
    lines, code = play(dll, WORK / "runs" / f"foreign-{name}", "foreign")
    print("\n".join(line for line in lines if not line.startswith("END")), flush=True)
    return says(code == 0 and sum(line.startswith("PASS") for line in lines) >= 5, f"{name}: the finished DLL was loaded once, into a program that isn't the game ({code})")


def ship():
    """The DLL as it ships: nobody can make it fail on purpose, it runs on an old processor, and it never starts Blood's pool."""
    if not build_dll("ship", "ship"):
        return False
    dll, source = WORK / "ship" / "collector.dll", sources("ship")
    ok = is_harmless(dll, "ship")
    ok &= says(not (source / "apps/collector/native/rehearsal.c").exists() and "core_reach" not in (source / "pkg/collector/core/rehearsal.blood").read_text(encoding="utf-8"), "the places where a test makes it fail are not in its sources")
    wide = wide_instructions(dll)
    ok &= says(not wide, f"it has no instruction that needs AVX but those that keep the game's own registers and those behind the list's door: {len(wide)}")
    code = "\n".join(line for folder in ("pkg/collector", "apps/collector") for path in (source / folder).rglob("*.blood")
                     for line in path.read_text(encoding="utf-8").splitlines() if not line.lstrip().startswith("//"))
    ok &= says(not re.search(r"std\.tasks(?!\.Tasks\.Deterministic)|par_map|PoolTasks", code), "nothing of ours starts Blood's own threads, which never end")
    ok &= leaves_a_stranger(dll, "ship")
    ok &= says("@indirect" not in code, "Blood has no way to call an address, so it never stands above the game's code")
    return ok


def sites():
    """Every hook of ours must have its place in the game's own file."""
    if not (exe := os.environ.get("HOI4_EXE")):
        print("NOT RUN the places of our hooks in the real game: HOI4_EXE names no file")
        return True
    log, program = WORK / "sites.log", WORK / "parity_z4.exe"
    log.unlink(missing_ok=True)
    join.join(TREE / "pkg")
    if compiler(["build", "parity_z4.main", "--dev", "-o", str(program)], log, TREE):
        return failed("building the site program", log)
    table, strange = TREE / "pkg" / "collector" / "native" / "hooks.def", WORK / "strange.def"
    ours, row = game.names_in(table.read_text(encoding="utf-8")), "CALL(nobody, hours, NO_MARKS, LOOKS, NEITHER, BEHIND(0x3606db, 10), u64, 1, (u64))"
    strange.write_text(f"{table.read_text(encoding='utf-8')}{row}\n", encoding="utf-8")
    done, warned = (subprocess.run([str(program), "sites", exe, str(one)], capture_output=True, text=True, env=environment(), timeout=1800) for one in (table, strange))
    found = game.places_in(done.stdout)
    absent = game.absent_in(done.stdout)
    ok = says(done.returncode == 0 and set(found) == ours - absent, f"{len(found)} of our {len(ours)} hooks have their place in the file of the real game:\n{done.stdout}{done.stderr}")
    ok &= says(warned.returncode == 1 and row in warned.stderr and len(game.places_in(warned.stdout)) == len(ours - absent), f"a line whose form nobody knows is named, and ends it with 1: {warned.stderr.strip()}")
    return remembered(program) and ok


def remembered(program):
    """The small reader of the first game runs, on the memory of real games that Z6 recorded, against today's recording of the
    same runs: Z4_TRACES names the folder with one folder for each run."""
    from recordings import audit
    runs = [(trace, made) for trace in sorted(Path(os.environ.get("Z4_TRACES") or WORK / "none").glob("*/*.trace")) for made in trace.parent.glob("rec_out/*.battleplan")]
    if not runs:
        print("NOT RUN the small reader on the memory of a real game: Z4_TRACES names no folder with traces")
    ok = True
    for trace, made in runs:
        ours = subprocess.run([str(program), "traced", str(trace)], capture_output=True, text=True, env=environment(), timeout=1800)
        hour = re.match(r"hour (\d+), campaign (\S+),", ours.stderr)
        try:
            audit(program, made, print, sample=True, seams=[int(hour[1])] if hour else [])
        except game.Stop as why:
            ok &= says(False, f"{made}: {why}")
            continue
        theirs = hour and subprocess.run([str(program), "capitals", str(made), hour[1]], capture_output=True, text=True, env=environment(), timeout=1800)
        same = bool(theirs) and theirs.returncode == 0 and ", from an earlier one 0, refused 0" in ours.stderr and len(theirs.stdout.splitlines()) > 50 and sorted(ours.stdout.splitlines()) == sorted(theirs.stdout.splitlines())
        if hour:
            asked = [subprocess.run([str(program), *words], capture_output=True, text=True, env=environment(), timeout=1800) for words in (["players-traced", os.environ["HOI4_EXE"], str(trace)], ["players-recorded", str(made), hour[1]])]
            plays, recorded = (one.stdout.strip() for one in asked)
            ok &= says(all(one.returncode == 0 for one in asked) and plays == recorded != "" and f"hour {hour[1]}," in asked[0].stderr and ", from an earlier one 0, refused 0" in asked[0].stderr, f"{trace.parent.name}: who plays, in the memory of a real game and as today's app recorded it: {plays}; {asked[0].stderr.strip()}; {recorded if recorded != plays else 'the same'} {asked[1].stderr.strip()}")
        ok &= says(same, f"{trace.parent.name}: the capitals of {len(ours.stdout.splitlines())} countries in the memory of a real game are those that today's app recorded; {ours.stderr.strip()}")
    return ok


def standin(names):
    """The game's script without the game. The stand-in has the game's name, so it runs under the game's own ticket. Its user
    folder lies where the path has no hyphen: Z4_PROFILES, or beside the drive's other short folders."""
    profiles = Path(os.environ.get("Z4_PROFILES") or f"{WORK.drive}/bpz4standin")
    command = [sys.executable, str(HERE / "standin.py"), str(WORK / "standin"), str(profiles), shutil.which("clang", path=environment()["PATH"]), *names]
    if "game" not in tickets.held():
        command = [sys.executable, str(ROOT / "tools" / "blood.py"), "ticket", "game", "--why", "Z4: a stand-in of our own, not the game", "--", *command]
    return subprocess.run(command, env=apart(), timeout=3600).returncode == 0


def main(words):
    sys.stdout.reconfigure(errors="replace")
    verb, names = (words[0], words[1:]) if words else ("all", [])
    if verb == "stage":
        stage(names[0], Path(names[1]))
        return 0
    WORK.mkdir(parents=True, exist_ok=True)
    (WORK / "runs").mkdir(exist_ok=True)
    known = [name for name, (where, *_) in controls.CONTROLS.items() if where != "measure"]
    if verb == "ship":
        return 0 if ship() else 1
    if verb == "fall":
        return 0 if fall.everything(sys.modules[__name__]) else 1
    if verb == "hooks":
        return 0 if hooks.everything(sys.modules[__name__], tests=names or hooks.TESTS) else 1
    if verb in ("written", "whole"):
        return 0 if written.main(sys.modules[__name__], names, verb) else 1
    if verb == "sites":
        return 0 if sites() else 1
    if verb == "game":
        return 0 if game.check() & pace.check() & play_on.check() & whole_game.check() & standin(names) else 1
    if verb == "controls":
        return 0 if run_controls(names or known) else 1
    if verb == "cost":
        code = 0
        for scenario in names or ("measure", "measure-hours"):
            lines, ended = play(WORK / "normal" / "collector.dll", WORK / "runs" / f"cost-{scenario}", scenario, 900)
            print("\n".join(line for line in lines if not line.startswith("PASS")))
            code = code or ended
        return code
    if verb not in ("all", "quick", "variants"):
        raise SystemExit(__doc__)
    quick = verb == "quick"
    wanted = ["normal"] if quick else ["normal", "generic"]
    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        built = [*pool.map(build_dll, wanted), pool.submit(build_host).result()]
    if not all(built):
        return 1
    ok = scenarios(["normal"] if quick else list(VARIANTS), names or SCENARIOS)
    if not quick:
        ok &= says(not wide_instructions(WORK / "generic" / "collector.dll"), "the old-CPU DLL has no wide instruction but those that keep the game's own registers")
        ok &= says(any(re.search("%ymm", line) for line in disassembled(WORK / "normal" / "collector.dll")), "control: the same search finds some in the AVX2 DLL")
    if verb == "all":
        ok &= run_controls(known)
        ok &= hooks.everything(sys.modules[__name__])
        ok &= fall.everything(sys.modules[__name__])
        ok &= ship()
        ok &= sites()
        ok &= game.check() & pace.check()
        ok &= standin([])
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
