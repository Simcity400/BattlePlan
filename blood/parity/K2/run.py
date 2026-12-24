"""Threads that help a capture, in a game of our own: Z4's test game (`../Z4`), whose reader here has its rows read by the readers' crew, 16
rounds and more for each hour. Its judge knows every value, so a value that is torn, old or lost shows, and so does a job that traps, a stop
while a round runs, or a crew that outlives the recording. The scenarios are Z4's.

    python blood/parity/K2/run.py stage DIR [CONTROL]     writes the sources of the DLL into DIR/blood, with one mechanism broken
    python blood/parity/K2/run.py host DIR                builds the game itself, DIR/host.exe, with clang
    python blood/parity/K2/run.py play HOST DLL OUT [SCENARIO..]   plays them, four at a time
    python blood/parity/K2/run.py controls                lists the controls, each with its scenario and what must fail

The DLL is built from DIR like any tree: `blood build collector_dll --emit cdylib -o collector.dll`."""
import importlib.util
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("k1_run", HERE.parent / "K1" / "run.py")
k1 = importlib.util.module_from_spec(spec)
spec.loader.exec_module(k1)

OLD = """priv fn changes(known: [Row], table: u64, count: u64, marks: Option<Vec<u64>>) -> Vec<Row> needs { engine.memory.Memory } fails { collector.core.Unreadable } {
    let changed: Vec<Row> = []
    for row in 0..count {
        let has_known = row < known.len()
        if has_known && marks is .Some(words) && words[row / 64] >> (row % 64) & 1 == 0 { continue }
        let now = read_row(table, row)?
        if has_known && now == known[row] { continue }
        changed.push(now)
    }
    changed
}
"""
NEW = """/// Some rows of a table, for one job of the crew.
pub struct Part { table: u64, first: u64, last: u64, known: Vec<Row>, marks: Option<Vec<u64>> }
@c_fn("collector_test_part")
fn test_part(job: u64) -> u32 {
    provide { engine.memory.Native, engine.memory.Memory.Live, collector.core.Rehearsal } { collector.workers.work<Part, Option<Vec<Row>>>(job, { move part => (try read_part(part)).ok() }) }
}
priv fn read_part(part: Part) -> Vec<Row> needs { engine.memory.Memory, collector.core.Rehearsal } fails { collector.core.Unreadable } {
    if part.first != 0 { collector.core.rehearse(.LockedRead) }
    let changed: Vec<Row> = []
    for row in part.first..part.last {
        let has_known = row - part.first < part.known.len()
        if has_known && part.marks is .Some(words) && words[row / 64] >> (row % 64) & 1 == 0 { continue }
        let now = read_row(part.table, row)?
        if has_known && now == part.known[row - part.first] { continue }
        changed.push(now)
    }
    changed
}
priv fn changes(known: [Row], table: u64, count: u64, marks: Option<Vec<u64>>) -> Vec<Row> needs { collector.workers.Crews } fails { collector.core.Unreadable } {
    let parts: Vec<Part> = []
    let size = count / 12 + 1
    let first: u64 = 0
    while first < count {
        let last = std.num.min(first + size, count)
        let held: Vec<Row> = [known[row] for row in std.num.min(first, known.len())..std.num.min(last, known.len())]
        parts.push(Part { table, first, last, known: move held, marks: marks.clone() })
        first = last
    }
    let found = collector.workers.Crew.Readers.map<Part, Option<Vec<Row>>>(collector.workers.Crews.test_part(), move parts)
    let .Some(all) = found else { fail collector.core.Unreadable {} }
    let changed: Vec<Row> = []
    for some in all { if some is .Some(rows) { for row in rows { changed.push(row) } } else { fail collector.core.Unreadable {} } }
    changed
}
"""
READER = [
    (OLD, NEW),
    ("    collector.core.rehearse(.LockedRead)\n    if collector", "    if collector"),
    ("priv fn Reader.read(mut r: Reader, capture: collector.core.Capture) -> bool needs { engine.memory.Memory,", "priv fn Reader.read(mut r: Reader, capture: collector.core.Capture) -> bool needs { engine.memory.Memory, collector.workers.Crews,"),
    ("pub fn read(capture: collector.core.Capture) -> collector.core.Answer needs { engine.memory.Memory,", "pub fn read(capture: collector.core.Capture) -> collector.core.Answer needs { engine.memory.Memory, collector.workers.Crews,"),
]
DOOR = [("pub shareable extern service Crews {\n", "pub shareable extern service Crews {\n    @c_symbol(\"collector_test_part\") fn test_part() -> std.ffi.CFn<fn(u64) -> u32>\n")]
CREW, CREWS, GATE, DLL = "pkg/collector/native/crew.c", "apps/collector/native/crews.c", "apps/collector/native/gate.c", "apps/collector/native/dll.c"
CONTROLS = {
    "forgets-a-job": ("play", "no value is older than its hour", [(CREW, "    while (round && round->taken == round->count) round = round->next;\n", "    if (round && round->taken + 1 == round->count && round->count > 4) { round->taken++; round->unfinished--; }\n    while (round && round->taken == round->count) round = round->next;\n")]),
    "waits-for-nobody": ("play", "crash or a value that is torn", [(CREW, "    while (round.unfinished) signal_wait(&crew->over, &crew->lock);\n", "")]),
    "believes-a-trap": ("trap-locked-read", "nothing that the trapped job should have read is told", [(CREW, "    if (!answer) {\n", "    if (0) {\n")]),
    "outlives-the-recording": ("ending", "no thread of ours is left", [(DLL, "!core_crew_stop(CREW_READERS)", "0")]),
    "says-nothing-of-where": ("trap-locked-read", "the error is reported", [(CREWS, 'crew == CREW_READERS ? "reading an hour" : "writing the recording"', '"a part of the work"')]),
}


def stage(to, control=None):
    tree = to / "blood"
    tree.mkdir(parents=True, exist_ok=True)
    run = k1.z4()
    run.stage("game", tree)
    k1.edit(tree / "pkg/collector/capture/reader.blood", READER)
    k1.edit(tree / "pkg/collector/workers/crew.blood", DOOR)
    if control:
        for place, old, new in CONTROLS[control][2]:
            k1.edit(tree / place, [(old, new)])
    run.rejoin(tree, "game")


if __name__ == "__main__":
    if sys.argv[1:2] == ["stage"] and len(sys.argv) in (3, 4):
        stage(Path(sys.argv[2]).resolve(), *sys.argv[3:])
    elif sys.argv[1:] == ["controls"]:
        print("\n".join(f"{name}: {where} must say FAIL {said}" for name, (where, said, _) in CONTROLS.items()))
    elif sys.argv[1:2] in (["host"], ["play"]):
        k1.main()
    else:
        sys.exit(__doc__)
