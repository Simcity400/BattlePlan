"""The library for the native Linux game: its C alone, without its Blood, and all of it in a game of our own (Python 3.11+). What needs no compiler for
Blood runs on Linux, with clang.

    python3 parity/LX8/run.py compile DIR [FROM ..]   each C file of apps/collector_linux and of the packages behind it, with the flags of
                                                            its package.blood: what the compiler says of them
    python3 parity/LX8/run.py alone DIR [FROM ..]     builds the test's program out of them and plays everything below
    python3 parity/LX8/run.py alone DIR broken [NAME ..]  the same once with each wrong value of BROKEN, or these, each of which has to be noticed
    python3 parity/LX8/run.py game DIR                on Linux: builds the made-up game
    python  parity/LX8/run.py stage DIR               where the repository is: only writes the sources of its library
    python  parity/LX8/run.py library DIR [broken]    the same, and builds it; broken: once for each wrong value (native.py)
    python3 parity/LX8/run.py play DIR [NAME ..]      on Linux: every scenario in the made-up game, or these; broken: sees that each wrong value is noticed

DIR is an empty folder to work in, and the same one for `game`, `library` and `play`. FROM names other trees (folders that hold a `blood`) whose files come before those of this one, for as long as the
shared C of the core isn't merged here.

alone/hooks.def   ten hooks in the place of the real ones, one of each kind that the native game has.
alone/game.S      the game: places that lead into the library by the very bytes that collector/hook/crossing.blood writes, and a function that fills every
                  register, comes by such a place and writes down what it finds behind it.
alone/blood.c     what Blood does in the library, as little of it as the C needs: callbacks, notes, an hour that is read and written.
alone/alone.c, shells_test.c   each piece alone. They say PASS or FAIL.

`play` is a game with two threads that change rows all the time, each row in two places. This program is its recorder: it speaks as publish/games/started.blood
says, records twice in one game, asks for a session that is refused, dies while one is recorded, and kills a game. Each recording is judged: every hour once and
in order or counted as lost, and no row read in the middle of its change.

`game`, `library` and `play` are the same with the real library, built by the compiler for Blood and loaded by LD_PRELOAD: native.py says how.
"""
from collections import Counter
import json
import os
from pathlib import Path
import re
import shutil
import signal
import socket
import struct
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
TREE = HERE.parents[1]
APP = "apps/collector_linux"
FOLDERS = ("apps/collector/native", f"{APP}/native", "pkg/collector/native", "pkg/engine/native", "pkg/sys/native", "parity/LX8/alone")
PACKAGES = (APP, "pkg/collector", "pkg/engine", "pkg/sys")
COMMON = ["-O2", "-g", "-fPIC"]
ROW = struct.Struct("<6Q")
NO_HOUR = 2 ** 64 - 1
PATIENCE = 20

LIBRARY = f"{APP}/native"
# What is broken, in which file, and words of the line that must fail.
BROKEN = {
    "wide-halves": (f"{LIBRARY}/stubs.S", "vmovaps ymm\\n, ymmword ptr [rsp + ZMM + 64 * \\n]", "vmovaps xmm\\n, xmmword ptr [rsp + ZMM + 64 * \\n]", "every piece alone"),
    "direction-flag": (f"{LIBRARY}/stubs.S", "    popfq\n", "    popfq\n    cld\n", "every piece alone"),
    "one-register": (f"{LIBRARY}/stubs.S", "    mov rcx, [rsp + 0x68]\n", "", "every piece alone"),
    "ends-without-a-begin": (f"{LIBRARY}/shells.c", "open->stack + PUSHED < stack", "open->stack + PUSHED < 0 * stack", "every piece alone"),
    "last-order-unheard": (f"{LIBRARY}/library.c", "poll(&end, 1, 0) > 0", "poll(&end, 1, 0) > 1", "the last one that was asked for"),
    "child-holds-the-lock": (f"{LIBRARY}/library.c", "    for (u32 which = 0; which < HANDLES; which++) let_go(which);\n", "", "its lock is free"),
    "child-holds-the-link": (f"{LIBRARY}/library.c", "    if (link_file >= 0) close(link_file);\n    link_file = -1;\n}", "}", "closes the link"),
    "crews-as-workers": (f"{LIBRARY}/crews.c", "(u64)system_pthread(crew_member(crew, index))", "crew_member(crew, index)", "what each of its threads has cost"),
    "writes-over-a-note": ("apps/collector/native/notes.c", "== DUE) close_own(t);", "== DUE) { (void)close_own; set_cursor(0); }", "every piece alone"),
    "nobody-says-he-asks": (f"{LIBRARY}/shells.c", "    atomic_store_explicit(asks_of(t), 1, memory_order_relaxed);\n", "    (void)t;\n", "every piece alone"),
    "arrival-is-enough": (f"{LIBRARY}/threads.c", "        if (!is_free(t)) return 1;\n", "        (void)is_free(t);\n", "every piece alone"),
    "forgets-first-handler": ("pkg/sys/native/linux/reads.c", "        if (sigaction(number, &action, &saved[slot])) {\n            restore();\n", "        if (sigaction(number, &action, &saved[slot])) {\n", "every piece alone"),
    "child-records": (f"{LIBRARY}/library.c", "    core_gate_ends();\n    atomic_store(&core_stopped, FAILED);\n", "", "ends as always"),
}


def stage(to, others):
    for tree in (TREE, *reversed(others)):
        for folder in FOLDERS:
            if (tree / folder).is_dir():
                shutil.copytree(tree / folder, to / folder, copy_function=shutil.copyfile, dirs_exist_ok=True)


def sources(others):
    """Every C file for Linux and its flags, as the package files name them."""
    for package in PACKAGES:
        file = next(tree / package / "package.blood" for tree in (*others, TREE) if (tree / package / "package.blood").is_file())
        link = re.search(r"linux: Link \{(.*?)\n        \}", file.read_text(encoding="utf-8"), re.S)[1]
        lists = {name: re.findall(r'"([^"]+)"', words) for name, words in re.findall(r"(\w+): \[(.*?)\]", link, re.S)}
        for source in lists["c_sources"]:
            yield f"{package}/{source}", lists["c_flags"]


def build(to, others):
    good, objects = True, []
    for source, flags in sources(others):
        made = to / (source.replace("/", "_") + ".o")
        good &= subprocess.run(["clang", *flags, *COMMON, "-c", str(to / source), "-o", str(made)]).returncode == 0
        objects.append(str(made))
    return good, objects


def program(to, others):
    shutil.copy(to / "parity/LX8/alone/hooks.def", to / "pkg/collector/native/hooks.def")
    good, objects = build(to, others)
    own = to / "parity/LX8/alone"
    for source in sorted(own.iterdir()):
        if source.suffix not in (".c", ".cpp", ".S"):
            continue
        made, language = to / f"alone_{source.stem}.o", ["clang++", "-std=c++20"] if source.suffix == ".cpp" else ["clang", "-std=c17", "-D_GNU_SOURCE", "-fexceptions"]
        good &= subprocess.run([*language, "-Wall", "-Wextra", "-Werror", *COMMON, "-c", str(source), "-o", str(made)]).returncode == 0
        objects.append(str(made))
    if not good:
        return None
    made = to / "alone"
    linked = subprocess.run(["clang++", *objects, "-o", str(made), "-lpthread", "-lgcc_s",
                             "-Wl,--wrap=pthread_setspecific,--wrap=Sleep,--wrap=sigaction"])
    return made if linked.returncode == 0 else None


class Judge:
    failed = 0

    def says(self, ok, what):
        print("PASS" if ok else "FAIL", what, flush=True)
        self.failed += not ok
        return ok


class Game:
    """A game with our end of the link, as publish/games/started.blood starts it. Without a `library` the program holds its C itself."""

    def __init__(self, program, *words, library=None):
        self.link, theirs = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
        self.link.settimeout(PATIENCE)
        own = os.open(library or program, os.O_RDONLY)
        self.files = theirs.fileno(), own
        environment = {**os.environ, "BATTLEPLAN_COLLECTOR": f"{self.files[0]}:{own}", "LD_PRELOAD": f"/proc/self/fd/{own}" if library else ""}
        self.process = subprocess.Popen([str(program), *words], env=environment, pass_fds=self.files, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        theirs.close()
        os.close(own)

    def hears(self):
        try:
            return self.link.recv(8192).decode()
        except TimeoutError:
            return "nothing"

    def begins(self, session):
        self.link.send(f"begin {session}".encode())


def session(parent, name):
    folder = parent / name
    (folder / "bin").mkdir(parents=True)
    return folder


def comes(path):
    until = time.monotonic() + PATIENCE
    while not path.exists():
        if time.monotonic() > until:
            return False
        time.sleep(0.005)
    return True


def worked(process):
    """What each thread of a process has cost the processor so far, in ns, as the system says it."""
    tick, found = 10 ** 9 // os.sysconf("SC_CLK_TCK"), {}
    for task in Path(f"/proc/{process}/task").iterdir():
        try:
            words = (task / "stat").read_text().rpartition(")")[2].split()
        except (FileNotFoundError, ProcessLookupError):
            continue
        found[int(task.name)] = tick * (int(words[11]) + int(words[12]))
    return found


def tells_times(judge, process, path, name, threads_of, roles):
    """Holds the next status of a running recording against the system: each of our threads by its own number, once, with what it has cost between two looks."""
    before, old, until = worked(process), path.read_bytes(), time.monotonic() + PATIENCE
    while path.read_bytes() == old and time.monotonic() < until:
        time.sleep(0.01)
    new = path.read_bytes()
    now, rows = worked(process), threads_of(json.loads(new))
    # The system counts user and kernel in whole ticks each.
    loose, faults = 2 * 10 ** 9 // os.sysconf("SC_CLK_TCK"), [] if new != old else ["no status came any more"]
    for row in rows:
        own = row["thread_id"]
        costs = [row["cycle_ns"], row["user_ns"] + row["kernel_ns"]] if row["available"] else []
        if own not in now or not costs or not all(before.get(own, 0) - loose <= cost <= now[own] + loose for cost in costs):
            faults.append(f"{row}, and the system says {before.get(own)} to {now.get(own)}")
    if len({row["thread_id"] for row in rows}) != len(rows):
        faults.append("two have one number")
    told = Counter(row["role"] for row in rows)
    if set(told) != set(roles):
        faults.append("not all are told")
    judge.says(not faults, f"{name}: the status tells what each of its threads has cost: {dict(told)}{': ' + faults[0] if faults else ''}")
    return told


def judged(judge, folder, name, is_whole=True):
    """Whether the recording holds every hour once. Answers how many it has."""
    data = (folder / "recording").read_bytes()
    rows = [ROW.unpack_from(data, at) for at in range(0, len(data) - ROW.size + 1, ROW.size)]
    hours = [row for row in rows if row[0] != NO_HOUR]
    ends = [row for row in rows if row[0] == NO_HOUR and not row[4]]
    judge.says(len(hours) > 50 and all(row[0] == row[1] for row in hours), f"{name}: {len(hours)} hours, each read before the next began")
    judge.says(not any(row[2] for row in rows if row not in ends), f"{name}: no row was read in the middle of its change")
    missing = sum(now[0] - before[0] - 1 for before, now in zip(hours, hours[1:]))
    judge.says(all(now[0] > before[0] for before, now in zip(hours, hours[1:])) and missing == sum(row[3] for row in hours[1:]), f"{name}: in order, and each missing hour is counted ({missing})")
    if is_whole:
        judge.says(len(ends) == 1 and rows[-1] == ends[0] and len(data) % ROW.size == 0, f"{name}: it has its end")
        judge.says('"state":"detached"' in (folder / "status.json").read_text(), f"{name}: the last status")
    return len(hours)


def recorded(judge, game, parent, name, seconds):
    folder = session(parent, name)
    game.begins(folder)
    judge.says(comes(folder / "bin" / "collector.ready"), f"{name}: it is ready")
    time.sleep(seconds)
    return folder


def is_free(path):
    import fcntl
    with open(path) as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return False
        return True


def ended(judge, game, folder, name, then=()):
    (folder / "bin" / "detach").touch()
    for later in then:
        game.begins(later)
    game.link.send(b"look")
    judge.says(game.hears() == "over" and (folder / "bin" / "collector.done").exists(), f"{name}: it is over, and its files say so")
    judge.says(is_free(folder / "finalize.lock"), f"{name}: its lock is free, though a child of the game lives")


def play(judge, program, to):
    game = Game(program, "play", "60")
    judge.says(game.hears() == "stands", "the library stands before the game begins")
    judge.says(game.process.stdout.readline().strip() == "environment clean", "no program of the game gets it")
    first = recorded(judge, game, to, "first", 0.5)
    tells_times(judge, game.process.pid, first / "status.json", "first", lambda status: status["threads"], ("runtime", "capture", "spool", "reader"))
    waits = session(to, "waits")
    ended(judge, game, first, "first", then=(session(to, "never"), waits))
    judged(judge, first, "first")
    judge.says(comes(waits / "bin" / "collector.ready") and not (to / "never" / "recording").exists(), "waits: the last one that was asked for begins when the first is over")
    time.sleep(0.5)
    ended(judge, game, waits, "waits")
    judged(judge, waits, "waits")
    refused = session(to, "refused")
    game.begins(refused)
    judge.says(game.hears() == "over" and "made up" in (refused / "bin" / "collector.error.txt").read_text() and (refused / "bin" / "collector.done").exists(), "refused: it says why, and is over")
    orphan = recorded(judge, game, to, "orphan", 0.3)
    game.link.close()
    time.sleep(0.3)
    (orphan / "bin" / "detach").touch()
    judge.says(comes(orphan / "bin" / "collector.done"), "orphan: without its recorder it is recorded on to its end")
    judged(judge, orphan, "orphan")
    judge.says(game.process.poll() is None, "the game plays on")
    game.process.send_signal(signal.SIGTERM)
    judge.says(game.process.wait(PATIENCE) == -signal.SIGTERM, "and ends by the signal that it got")

    killed = Game(program, "play", "60")
    judge.says(killed.hears() == "stands", "the second game stands")
    folder = recorded(judge, killed, to, "killed", 0.5)
    killed.process.kill()
    killed.process.wait()
    killed.link.settimeout(0.2)
    judge.says(killed.hears() == "", "a game that is gone closes the link, though a child of it lives")
    judged(judge, folder, "killed", is_whole=False)

    last = Game(program, "play", "2")
    last.hears()
    folder = recorded(judge, last, to, "last", 0)
    try:
        ended_with = last.process.wait(PATIENCE)
    except subprocess.TimeoutExpired:
        ended_with = "it hangs"
    if not judge.says(ended_with == 0, f"last: a game that ends in the middle of a recording ends as always ({ended_with})"):
        return
    judge.says("children whole" in last.process.stdout.read(), "last: a child that the game forks in the middle of a batch plays on and tells nothing")
    judged(judge, folder, "last", is_whole=False)

    between = Game(program, "between")
    between.hears()
    b1 = recorded(judge, between, to, "between-1", 0)
    between.process.stdin.write("hold\n")
    between.process.stdin.flush()
    between.process.stdout.readline()
    ended(judge, between, b1, "between-1")
    between.process.stdin.write("throw\n")
    between.process.stdin.flush()
    between.process.stdout.readline()
    b2 = recorded(judge, between, to, "between-2", 0)
    if (b2 / "finalize.lock").exists():
        ended(judge, between, b2, "between-2")
        escaped = json.loads((b2 / "status.json").read_text())["escaped"]
        judge.says(escaped == 0, f"between: a call under way between recordings that throws is not counted for the next ({escaped})")
    else:
        judge.says(False, f"between: second recording broke before starting ({between.hears()!r})")
    between.process.stdin.write("quit\n")
    between.process.stdin.flush()
    between.process.wait(PATIENCE)

    broken_notes = Game(program, "broken-notes")
    broken_notes.hears()
    broken_notes.process.stdin.write("rss\n")
    broken_notes.process.stdin.flush()
    before_kb = int(broken_notes.process.stdout.readline().split()[1])
    bn = recorded(judge, broken_notes, to, "broken-notes", 0)
    broken_notes.process.stdin.write("fill\n")
    broken_notes.process.stdin.flush()
    _, peak_s, noted_s = broken_notes.process.stdout.readline().split()
    peak_kb, noted_n = int(peak_s), int(noted_s)
    broken_notes.process.stdin.write("die\n")
    broken_notes.process.stdin.flush()
    broken_notes.process.stdout.readline()
    over = broken_notes.hears()
    broken_notes.process.stdin.write("rss\n")
    broken_notes.process.stdin.flush()
    after_kb = int(broken_notes.process.stdout.readline().split()[1])
    judge.says(over == "over" and (bn / "bin" / "collector.done").exists() and noted_n == 220000 and peak_kb > before_kb + 7000 and after_kb < before_kb + 1500,
               f"broken-notes: spare note pieces are given back after a recording breaks off (before {before_kb}, peak {peak_kb}, after {after_kb} KB, noted {noted_n})")
    broken_notes.process.stdin.write("quit\n")
    broken_notes.process.stdin.flush()
    broken_notes.process.wait(PATIENCE)


def alone(to, others):
    made = program(to, others)
    if not made:
        return 1
    files, judge = to / "files", Judge()
    files.mkdir()
    try:
        answer = subprocess.run([str(made), "test", str(files)], timeout=PATIENCE).returncode
    except subprocess.TimeoutExpired:
        answer = "it hangs"
    judge.says(answer == 0, f"every piece alone ({answer})")
    play(judge, made, to)
    return 1 if judge.failed else 0


def broken(to, names):
    missed = []
    for name in names or BROKEN:
        file, old, new, words = BROKEN[name]
        own = to / name
        own.mkdir()
        stage(own, [])
        text = (own / file).read_text(encoding="utf-8")
        if text.count(old) != 1:
            raise SystemExit(f"{file}: {text.count(old)} places like {old!r}")
        (own / file).write_text(text.replace(old, new), encoding="utf-8")
        with open(own / "heard.txt", "w", encoding="utf-8") as heard:
            judging = subprocess.Popen([sys.executable, __file__, "judge", str(own)], stdout=heard, start_new_session=True)
            judging.wait()
            try:
                os.killpg(judging.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        if not (own / "alone").exists():
            raise SystemExit(f"{name} can't be built, so it shows nothing")
        failed = [line for line in (own / "heard.txt").read_text(encoding="utf-8").splitlines() if line.startswith("FAIL")]
        noticed = any(words in line for line in failed)
        missed += [] if noticed else [name]
        print("NOTICED" if noticed else "MISSED", name, *failed, sep="\n    ", flush=True)
    return 1 if missed else 0


if __name__ == "__main__":
    if sys.argv[1:2] == ["judge"]:
        sys.exit(alone(Path(sys.argv[2]), []))
    if len(sys.argv) < 3 or sys.argv[1] not in ("compile", "alone", "game", "stage", "library", "play"):
        sys.exit(__doc__)
    if sys.argv[1] not in ("compile", "alone"):
        import native
        sys.exit(native.main(sys.modules[__name__], sys.argv[1], Path(sys.argv[2]).resolve(), sys.argv[3:]))
    WHAT, TO, OTHERS = sys.argv[1], Path(sys.argv[2]).resolve(), [Path(other).resolve() for other in sys.argv[3:]]
    TO.mkdir(parents=True, exist_ok=True)
    if WHAT == "alone" and sys.argv[3:4] == ["broken"]:
        sys.exit(broken(TO, sys.argv[4:]))
    stage(TO, OTHERS)
    sys.exit(alone(TO, OTHERS) if WHAT == "alone" else 0 if build(TO, OTHERS)[0] else 1)
