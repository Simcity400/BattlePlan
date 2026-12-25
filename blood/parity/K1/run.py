"""What the hooks tell a reader, in a game of our own: Z4's test game (`../Z4`), whose reader here learns of changes from two `Watch`es, one by
rows and one by addresses, and whose hooks hand over names as kept texts. Its judge knows every value, so a value that is torn, old
or lost shows. The scenarios are Z4's, traps and exceptions and worlds that come and go among them, and `times` for what the hooks cost.

    python blood/parity/K1/run.py stage DIR [CONTROL]     writes the sources of the DLL into DIR/blood, with one mechanism broken
    python blood/parity/K1/run.py host DIR                builds the game itself, DIR/host.exe, with clang
    python blood/parity/K1/run.py play HOST DLL OUT [SCENARIO..]   plays them, here or in Wine, four at a time
    python blood/parity/K1/run.py controls                lists the controls, each with its scenario and what must fail

The DLL is built from DIR like any tree: `blood build collector_dll --emit cdylib -o collector.dll`. For what needs time to itself (`still-*`)
and today's app see `../Z4/run.py`, which this doesn't replace."""
import concurrent.futures
import os
from pathlib import Path
import shutil
import subprocess
import sys

SCENARIOS = """times play crowded held unproved unreadable within overrun double-hour inside-update cut frame-memory poor poor-thread poor-for-good part-written unnamed
    straggler straggler-foreign sleeper functions stale-throw stale-trap trap-before trap-after trap-escaped trap-read trap-held trap-locked-read trap-locked-hook
    trap-write trap-written trap-runtime trap-steps trap-for-good trap-hour trap-nested trap-nobody trap-standing trap-look throw-1 throw-2 throw-3 raise-1 raise-3 passing ended parked
    standing slow-writer lingering ending exit-inside refuse blocked quit-reading repeat kinds throw-call throw-table inside-table stray straggler-tail load load-unseen
    load-while-reading refused-family busy-family files between not-continued damaged-length cores exceptions look-only paused paused-held blind first-frame double-world last-hour
    backlog opens-first still-inside undone witness-hook witness-reading""".split()

CALLBACKS = [
    ("/// What the test's callbacks may do besides", """pub const STOCKS: collector.timing.Watch = collector.timing.Watch.of(.StockMarks)
pub const FORTS: collector.timing.Watch = collector.timing.Watch.of(.FortMarks)
/// The hook whose events name a kept text in their third field.
pub const RENAME: u32 = 4

/// What the test's callbacks may do besides"""),
    ("""pub fn set_stock_before(""", """priv fn touch_stock(mut call: collector.core.Call, country: u64) needs { Asked } {
    if engine.memory.read<u32>(country) is .Some(row) { STOCKS.touch(mut call, row.to_u64()) }
}

pub fn set_stock_before("""),
    ("""    collector.core.rehearse(.Before)
    call.row = row_at(call.arguments[0])
""", """    collector.core.rehearse(.Before)
    let country = call.arguments[0]
    touch_stock(mut call, country)
"""),
    ("""pub fn tribute_before(mut call: collector.core.Call) -> bool needs { Asked } {
    call.row = row_at(call.arguments[0])
""", """pub fn tribute_before(mut call: collector.core.Call) -> bool needs { Asked } {
    let country = call.arguments[0]
    touch_stock(mut call, country)
"""),
    ("    call.row = row_at(call.result)\n", "    let country = call.result\n    touch_stock(mut call, country)\n"),
    ("    call.report([row.to_u64(), call.arguments[2], 0, 0, 0, 0])\n", """    let .Some(kept) = collector.memory.keep(bytes) else { return collector.core.refuse("rename: no memory for a name") }
    call.report([row.to_u64(), call.arguments[2], kept, 0, 0, 0])
"""),
    ("""    call.row = row_at(call.arguments[0])
    call.report([call.row.to_u64(), call.arguments[1], call.result, call.caller, 0, 0])
""", """    let fort = call.arguments[0]
    FORTS.touch(mut call, fort)
    call.report([row_at(fort).to_u64(), call.arguments[1], call.result, call.caller, 0, 0])
"""),
    ("""    call.row = row_at(call.arguments[0])
    call.report([call.row.to_u64(), call.arguments[1], call.caller, 0, 0, 0])
""", """    let fort = call.arguments[0]
    FORTS.touch(mut call, fort)
    call.report([row_at(fort).to_u64(), call.arguments[1], call.caller, 0, 0, 0])
"""),
    ("""    call.row = row_at(call.arguments[0])
    let is_seen""", """    let fort = call.arguments[0]
    FORTS.touch(mut call, fort)
    let is_seen"""),
    ("""    notice.call.row = row_at(notice.register(.Rbx))
    let row = notice.call.row.to_u64()
""", """    let fort = notice.register(.Rbx)
    FORTS.touch(mut notice.call, fort)
    let row = row_at(fort).to_u64()
"""),
    ("""    notice.call.row = row_at(fort)
    let row = notice.call.row.to_u64()
""", """    FORTS.touch(mut notice.call, fort)
    let row = row_at(fort).to_u64()
"""),
]
READER = [
    ("/// The tables with marks, by their lines in the test's hooks.def.\npriv const STOCK_MARKS: u32 = 0\npriv const FORT_MARKS: u32 = 1\n", ""),
    ("    forts: Vec<Row>\n}\n", """    forts: Vec<Row>
    /// The look of the last frame that was staged.
    looked: u32
}
"""),
    ("priv fn remember(", """/// What the hooks touched since the last frame, a bit for each row. `.None` when nobody vouches for the rest.
priv fn touched_stocks(r: Reader, count: u64) -> Option<Vec<u64>> needs { collector.timing.Marking } {
    let rows: Vec<u64> = []
    if r.looked == 0 || !collector.testgame.STOCKS.touched(r.looked, mut rows) { return .None }
    let words: Vec<u64> = Vec.filled((count + 63) / 64, 0)
    for row in rows { if row < count { words[row / 64] |= 1u64 << (row % 64) } }
    .Some(move words)
}
priv fn touched_forts(r: Reader, forts: u64, count: u64) -> Option<Vec<u64>> needs { collector.timing.Marking } {
    let words: Vec<u64> = Vec.filled((count + 63) / 64, 0)
    let same: u64 = 0
    for i in 0..count {
        if collector.testgame.FORTS.is_same(forts + i * collector.testgame.COUNTRY_BYTES, r.looked) { same += 1 } else { words[i / 64] |= 1u64 << (i % 64) }
    }
    if same == 0 { .None } else { .Some(move words) }
}
/// Whether every new name came as a kept text as well.
priv fn has_all_texts(events: [collector.core.Event], names: [Name]) -> bool needs { collector.memory.Keeping } {
    let texts: Vec<str> = []
    for event in events {
        if event.hook != collector.testgame.RENAME { continue }
        let bytes: Vec<u8> = []
        collector.memory.push_kept(event.fields[2], mut bytes)
        texts.push("${event.fields[0]} ${std.text.from_utf8_lossy(bytes)}")
    }
    let known: Vec<str> = ["${name.row} ${name.text}" for name in names]
    texts.sort()
    known.sort()
    texts == known
}
priv fn remember("""),
    ("priv fn Reader.read(mut r: Reader, capture: collector.core.Capture) -> bool needs { engine.memory.Memory,", "priv fn Reader.read(mut r: Reader, capture: collector.core.Capture) -> bool needs { engine.memory.Memory, collector.timing.Marking, collector.memory.Keeping,"),
    ("    let marks = collector.core.take_marks(STOCK_MARKS, count)\n    let fort_marks = collector.core.take_marks(FORT_MARKS, fort_count)\n",
     "    if !collector.memory.prepare_texts() { return false }\n    let look = collector.timing.begin_look()\n    let marks = touched_stocks(r, count)\n    let fort_marks = touched_forts(r, forts, fort_count)\n"),
    ("    let names = NAMES.with { mut names => names.clone() } ?? []\n", "    let names = NAMES.with { mut names => names.clone() } ?? []\n    if !has_all_texts(events, names) { fail collector.core.Unreadable {} }\n"),
    ("    remember(mut r.forts, frame.built)\n", "    remember(mut r.forts, frame.built)\n    r.looked = look\n    for event in frame.events { if event.hook == collector.testgame.RENAME { collector.memory.let_go(event.fields[2]) } }\n"),
    ("pub fn read(capture: collector.core.Capture) -> collector.core.Answer needs { engine.memory.Memory,", "pub fn read(capture: collector.core.Capture) -> collector.core.Answer needs { engine.memory.Memory, collector.timing.Marking, collector.memory.Keeping,"),
    ("        reader.forts = []\n", "        reader.forts = []\n        reader.looked = 0\n"),
    ("pub fn open(session: collector.core.Session) -> collector.core.Opened needs { collector.core.Win,", "pub fn open(session: collector.core.Session) -> collector.core.Opened needs { collector.timing.Marking, collector.core.Win,"),
    ("    collector.core.open_marks(STOCK_MARKS, rows.to_u64())?\n    collector.core.open_marks(FORT_MARKS, forts.to_u64())?\n", "    collector.testgame.STOCKS.open(rows.to_u64())?\n    collector.testgame.FORTS.open(forts.to_u64())?\n"),
    ("mode: session.start.mode, stocks: [], forts: [] }", "mode: session.start.mode, stocks: [], forts: [], looked: 0 }"),
    ("pub fn close() needs { collector.slots.Native } {\n    READER.close()\n", "pub fn close() needs { collector.slots.Native, collector.timing.Marking } {\n    collector.testgame.STOCKS.close()\n    collector.testgame.FORTS.close()\n    READER.close()\n"),
]

WATCH, TEXTS, TIMES, SHELLS = "pkg/collector/native/watch.c", "pkg/collector/native/texts.c", "apps/collector/native/times.c", "apps/collector/native/shells.c"
TIMING, CAPTURE = "pkg/collector/timing/watch.blood", "pkg/collector/capture/reader.blood"
CONTROLS = {
    "forgets-touches": ("play", "no value is older than its hour", [(WATCH, "    else if (GET(w->entries[at].touched) != when) stamp(w, at, when);\n", "")]),
    "touches-too-early": ("play", "no value is older than its hour", [(WATCH, "    uint32_t when = GET(coming);\n    uint64_t at;\n", "    uint32_t when = GET(coming) - 1;\n    uint64_t at;\n")]),
    "trusts-everybody": ("unnamed", "neither change is missing", [(TIMING, "collector.core.take_marks(table, 1) is .None { Marking.touch_all(table) }", "collector.core.take_marks(table, 1) is .None { }")]),
    "remembers-unstaged": ("frame-memory", "the next frame has what the lost one held", [
        (CAPTURE, "    if !collector.core.stage(encode_frame(frame)) { return false }\n", "    r.looked = look\n    if !collector.core.stage(encode_frame(frame)) { return false }\n"),
        (TIMING, "collector.core.take_marks(table, 1) is .None { Marking.touch_all(table) }", "collector.core.take_marks(table, 1) is .None { }")]),
    "touches-while-looking": ("kinds", "no error is reported: passage: it touches a watch without waiting at the gate", [
        ("pkg/collector/testgame/callbacks.blood", "pub fn passage_notice(mut notice: collector.core.Notice) -> bool needs { Asked } {\n", "pub fn passage_notice(mut notice: collector.core.Notice) -> bool needs { Asked } {\n    FORTS.touch_also(notice.call.arguments[0])\n")]),
    "overlaps-texts": ("play", "no error is reported", [(TEXTS, "FILLED(atomic_fetch_add(&page->state, need + ONE));", "FILLED(atomic_fetch_add(&page->state, need - 16 + ONE));")]),
    "counts-the-wait": ("times", "the wait is nobody's work", [(SHELLS, "    if (rules->duty & WRITES) writer_enters(call->thread, call->depth, rules->duty, rules->family);\n    time_ours(call);\n", "    time_ours(call);\n    if (rules->duty & WRITES) writer_enters(call->thread, call->depth, rules->duty, rules->family);\n")]),
    "counts-the-game": ("times", "the game's own work is told apart from ours", [(SHELLS, "        time_original(&call); \\\n        call.result", "        call.result")]),
    "forgets-the-others": ("times", "one call in 4,096 is timed", [(SHELLS, "earlier % TIMED_OF == 0", "earlier == 0")]),
}


def edit(path, pairs):
    text = path.read_text(encoding="utf-8")
    for old, new in pairs:
        if text.count(old) != 1:
            sys.exit(f"{path}: {text.count(old)} places like {old!r}")
        text = text.replace(old, new)
    path.write_text(text, encoding="utf-8", newline="\n")


def z4():
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Z4"))
    import run
    return run


def stage(to, control=None):
    tree = to / "blood"
    tree.mkdir(parents=True, exist_ok=True)
    run = z4()
    run.stage("game", tree)
    edit(tree / "pkg/collector/testgame/callbacks.blood", CALLBACKS)
    edit(tree / "pkg/collector/capture/reader.blood", READER)
    if control:
        for place, old, new in CONTROLS[control][2]:
            edit(tree / place, [(old, new)])
    run.rejoin(tree, "game")


def host(to):
    run = z4()
    run.WORK = to
    return run.build_host()


def play(host_exe, dll, out, scenario):
    folder = out / scenario
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    before = [] if os.name == "nt" else ["wine"]
    try:
        done = subprocess.run([*before, str(host_exe), str(dll), str(folder), scenario, "240"], capture_output=True, timeout=300)
        lines, code = done.stdout.decode("utf-8", "replace").replace("\r", "").splitlines(), done.returncode
    except subprocess.TimeoutExpired as late:
        lines, code = (late.stdout or b"").decode("utf-8", "replace").replace("\r", "").splitlines(), 124
    if not any(line.startswith("END") for line in lines):
        lines.append(f"FAIL it died with {code} before its end")
    shutil.rmtree(folder, ignore_errors=True)
    (out / f"{scenario}.log").write_text("\n".join(lines) + "\n", encoding="utf-8")
    return scenario, lines


def main():
    words = sys.argv[1:]
    if words[:1] == ["stage"] and len(words) in (2, 3):
        return stage(Path(words[1]).resolve(), *words[2:])
    if words[:1] == ["host"] and len(words) == 2:
        sys.exit(0 if host(Path(words[1]).resolve()) else 1)
    if words == ["controls"]:
        return print("\n".join(f"{name}: {where} must say FAIL {said}" for name, (where, said, _) in CONTROLS.items()))
    if words[:1] != ["play"] or len(words) < 4:
        sys.exit(__doc__)
    host_exe, dll, out = (Path(word).resolve() for word in words[1:4])
    out.mkdir(parents=True, exist_ok=True)
    counted = {"PASS": 0, "FAIL": 0}
    names = words[4:] or SCENARIOS
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        for scenario, lines in pool.map(lambda name: play(host_exe, dll, out, name), names):
            for word in counted:
                counted[word] += sum(line.startswith(word) for line in lines)
            for line in lines:
                if line.startswith(("FAIL", "INFO")):
                    print(f"{scenario}: {line}", flush=True)
    print(f"{len(names)} scenarios: {counted['PASS']} PASS, {counted['FAIL']} FAIL")
    sys.exit(1 if counted["FAIL"] else 0)


if __name__ == "__main__":
    main()
