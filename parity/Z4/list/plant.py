"""plant.py: ten mistakes in list.c, one at a time; `list test` or `list stopped` has to see each. Run it from anywhere, with clang on the path."""
import pathlib, subprocess, tempfile
TREE = pathlib.Path(__file__).resolve().parents[3]
WORK = pathlib.Path(tempfile.mkdtemp())
SOURCE = (TREE / "pkg/collector/native/list.c").read_text(encoding="utf-8")
PLANTS = {
    "memory that was given back is the same": ("line++) finds(&work, c, line, NULL, 0);", "line++) {}"),
    "a value that the walk looked at counts as copied": ("part->whose & LEADING || d->is_gone ? LOOKED : COPIED;", "d->is_gone ? LOOKED : COPIED;"),
    "nobody takes down what a helper found": ("if (who == A_HELPER) takes_down(l, s->table, turn);", "if (who == A_HELPER) {}"),
    "the job of a stopped helper counts as done": ("else if (who == NOBODY) does(l, s->table, turn, NULL);", ""),
    "a chunk goes although a stopped helper looks at it": ("if (s->of == l && atomic_load(&s->inside) && held->born", "if (0 && s->of == l && atomic_load(&s->inside) && held->born"),
    "a piece that differed and wasn't read anew is believed": ("if (chain[piece] != UPDATED) AT(l->base, uint8_t)[piece] = LOOKED;", ""),
    "a byte that somebody wrote back behind the gate isn't asked for": ("if (AT(l->pairs, Pair)[p - 1].changed) *is_right = 0;", "{}"),
    "a place that a piece no longer has stays": ("(parts[i].whose & ~LEADING) != change->piece) parts[to++]", "1) parts[to++]"),
    "an hour that was lost counts as told": ("    if (l->is_open) { // the hour before was lost", "    if (l->is_unsettled && !keeps(l)) { //"),
    "a piece of the same places is believed whatever it was read with": ("        if (is->span[i].start <= at) is_right &= stands(", "        if (0) is_right &= stands("),
}
missed = 0
for name, (was, now) in PLANTS.items():
    assert SOURCE.count(was) == 1, (name, SOURCE.count(was))
    planted = WORK / "planted.c"
    planted.write_text(SOURCE.replace(was, now).replace('#include "', f'#include "{(TREE / "pkg/collector/native").as_posix()}/'), encoding="utf-8")
    subprocess.run(["clang", "-O2", "-DLIST_TIMED", "-w", "-o", str(WORK / "planted.exe"), str(TREE / "parity/Z4/list/list.c"), str(planted)], check=True)
    seen = None
    for words in (["test", "30"], ["stopped", "12"]):
        try:
            done = subprocess.run([str(WORK / "planted.exe"), *words], capture_output=True, text=True, timeout=60)
        except subprocess.TimeoutExpired:
            seen = f"{words[0]}: hangs"
            break
        if done.returncode:
            seen = f"{words[0]}: {(done.stdout.strip().splitlines() or [f'ended with {done.returncode & 0xffffffff:x}'])[-1][-110:]}"
            break
    missed += not seen
    print("SEEN  " if seen else "MISSED", name, "|", seen or "")
raise SystemExit(missed)
