"""The controls: each breaks one mechanism of the core on purpose, and names the check that must then fail. `run.py controls`
builds and runs them."""

# name: (scenarios, words of the check that must fail in each, what is broken, [(file, old, new)...])
# "crash" as the words: the process must die before the scenario has reached its end.
CONTROLS = {
    "no-gate": ("play", "no value is torn", "writers don't wait at the gate", [
        ("native/shells.c", "while (depth == 0 && atomic_load_explicit(&core_gate, memory_order_acquire)) {", "while (0) {")]),
    "no-look-at-writers": ("play", "no value is torn", "a capture doesn't wait for writers under way", [
        ("native/gate.c", "if (t != core_own && atomic_load(&t->inside)) return 1;", "if (t != core_own && !t) return 1;")]),
    "reads-halfway": ("within", "the half-done change was not read", "a capture reads in the middle of its own thread's writer", [
        ("native/gate.c", "atomic_load(&core_own->inside) & HALFWAY; }", "atomic_load(&core_own->inside) & 0; }")]),
    "no-marks": ("play", "no value is older than its hour", "changed rows are not marked", [
        ("native/marks.c", "    if (row < 0 ||", "    if (row != EVERY_ROW) return;\n    if (row < 0 ||")]),
    "unnamed-is-nothing": ("unnamed", "neither change is missing", "a row that no callback names counts as unchanged", [
        ("native/shells.c", "        core_mark(rules->marks, call->row);\n    }\n", "        if (call->row != EVERY_ROW) core_mark(rules->marks, call->row);\n    }\n")]),
    "remembers-lost-frames": ("frame-memory", "the next frame has what the lost one held", "the values of a frame that found no memory count as told", [
        ("reader.blood", "    if Core.frame_stage(encode_frame(frame)) == 0 { return false }\n", "    let ready = Core.frame_stage(encode_frame(frame)) != 0\n"),
        ("reader.blood", "    true\n}\n", "    ready\n}\n")]),
    "takes-too-early": ("double-hour", "no hour is recorded twice", "the hour is taken when it is asked for, before the writers are out", [
        ("native/gate.c", "!atomic_load(&core_stopped) && atomic_load(&core_hour_waits)) return 1;", "!atomic_load(&core_stopped) && atomic_exchange(&core_hour_waits, 0)) return 1;"),
        ("native/gate.c", "        atomic_fetch_add(&refused, 1);\n", "        atomic_fetch_add(&refused, 1);\n        atomic_store(&core_hour_waits, 1);\n"),
        ("native/ledger.c", "u32 waits = atomic_exchange(&core_hour_waits, 0);", "u32 waits = 1;")]),
    "forgets-running-hours": ("inside-update", "that hour is counted, and lost", "an hour still under way at the end isn't counted", [
        ("native/ledger.c", "    hours.ended += hours.running;\n", "")]),
    "leaves-ended-threads": ("exit-inside", "no value is torn", "a thread that ends in the middle of a writer goes unnoticed", [
        ("native/threads.c", "    if (atomic_load(&t->inside)) core_stop(ESCAPED, \"a hooked call\", \"its thread ended in the middle of it\");\n", "")]),
    "first-piece-only": ("straggler", "its half-done change was never read", "only the piece a function begins with is searched for a writer under way", [
        ("functions.blood", "if head & 0x20 == 0 { return at }", "if head & 0x20 == 0 || true { return at }")]),
    "skips-first-bytes": ("straggler", "its half-done change was never read", "a way back to the first byte of a further piece isn't seen", [
        ("functions.blood", "if begin == at { begin + 1 } else { begin }", "begin + 1")]),
    "one-trap-ends-it": ("trap-runtime", "the collector takes itself out", "a trap on the collector's own thread skips the way out", [
        ("native/dll.c", "    finish(module);\n", "    if (blood_cdylib_last_trap()) return 1;\n    finish(module);\n")]),
    "no-second-try": ("trap-steps", "each time the game has its own code back", "a step of the way out that trapped isn't tried again", [
        ("native/dll.c", " || (blood_cdylib_last_trap() && answered((call), OWN)))", ")")]),
    "only-blood-tells": ("trap-for-good", "the last status is C's own", "nobody else tells the recorder when Blood can't", [
        ("native/dll.c", "if (status_path && !STEP(core_tell(session, 1))) tell_plainly();", "if (status_path && !STEP(core_tell(session, 1)) && !session) tell_plainly();")]),
    "leaves-half-records": ("part-written", "the part is taken back", "a record that was written in part stays in the file", [
        ("native/ledger.c", "        SetEndOfFile(file);\n", "")]),
    "keeps-cut-records": ("cut", "both sessions are there", "what a crash cut off stays behind the next session", [
        ("runtime.blood", " || Win.cut(file) == 0 ||", " ||")]),
    "counts-after-blood": ("trap-written", "is a frame", "an hour counts as written only once Blood's call came back", [
        ("native/ledger.c", "    hours.written += is_frame;\n", "    (void)is_frame;\n"),
        ("native/ledger.c", "\"writing the recording\");\n", "\"writing the recording\");\n        AcquireSRWLockExclusive(&lock);\n        hours.written += !broken;\n        ReleaseSRWLockExclusive(&lock);\n")]),
    "forgets-the-reason": ("blocked", "the error is reported", "why a write failed is written over", [
        ("native/ledger.c", "    else if (!*words) snprintf", "    else snprintf")]),
    "leaves-gate-shut": ("quit-reading", "a late call finds the gate open", "the gate stays shut when the process ends", [
        ("native/dll.c", "if (process_exit) core_gate_ends(); else core_threads_end();", "if (!process_exit) core_threads_end();")]),
    "trap-keeps-certificate": ("stale-trap", "no frame has the old value", "a trap goes unnoticed, and the row that it left unnamed counts as unchanged", [
        ("native/shells.c", "        core_mark(rules->marks, call->row);\n    }\n", "        if (call->row != EVERY_ROW) core_mark(rules->marks, call->row);\n    }\n"),
        ("native/core.h", "    if (!answer) core_trapped(what);\n", "    (void)what;\n")]),
    "throw-keeps-certificate": ("stale-throw", "no frame has the old value", "an exception goes unnoticed, and rows are marked only after a call", [
        ("native/shells.c", "int first = core_stop(ESCAPED, rules->name, NULL);", "int first = 0;"),
        ("native/shells.c", "    if (rules->marks != NO_MARKS) core_mark(rules->marks, call->row);\n}\n", "}\n")]),
    "admits-at-once": ("straggler", "its half-done change was never read", "captures read although a writer that nobody sees may be under way", [
        ("unseen.blood", "        if suspects.is_empty() {", "        if suspects.is_empty() || true {")]),
    "guesses-the-way-out": ("straggler-foreign", "its half-done change was never read", "code without unwind data is taken for a function that pushes nothing", [
        ("native/walk.c", "        else if (steps || !RtlPcToFileHeader((void *)at.Rip, &data)) return 0;\n", ""),
        ("native/walk.c", "    if (next_word == (to - from) / 8) return 0;\n", "    if (next_word == 0) return 0;\n")]),
    "every-frame-is-unseen": ("sleeper", "a thread that sleeps in a hooked call is no reason to wait", "a frame of a hooked function counts, whoever called it", [
        ("unseen.blood", "        if at < w.ours.begin || at >= w.ours.end {", "        if at != 1 {")]),
    "every-word-is-a-frame": ("sleeper", "what an old call left on a stack is no reason to wait", "every word on a stack counts as a frame", [
        ("unseen.blood", "        if Core.walk_out() == 0 { break }", "        break")]),
    "drops-when-busy": ("play", "no call is missing", "an event is dropped when another thread holds the ledger", [
        ("native/ledger.c", "void core_event(Event *event) {\n    AcquireSRWLockExclusive(&lock);", "void core_event(Event *event) {\n    if (!TryAcquireSRWLockExclusive(&lock)) return;")]),
    "trap-ignored": ("trap-after trap-read trap-locked-read trap-write trap-runtime", "the trap stops the recording", "nobody asks whether Blood trapped", [
        ("native/core.h", "    if (!answer) core_trapped(what);\n", "    (void)what;\n")]),
    "trusts-the-order": ("overrun", "is lost, not mistaken for the next", "an unread hour is read without asking whether it is still that hour", [
        ("reader.blood", "    if hour.to_i64() != capture.hour { fail Unreadable {} }\n", "")]),
    "loses-the-loss": ("unreadable", "each of", "an hour that couldn't be read counts as read", [
        ("native/ledger.c", "        core_free(frame);\n        core_mark_everything();\n        return;", "        core_free(frame);\n        core_mark_everything();\n        hours.settled = hours.ended;\n        hours.written++;\n        return;")]),
    "numbers-from-zero": ("play", "event numbers go up by one from", "a session starts its numbers at zero", [
        ("native/ledger.c", "{ next_number = number; }", "{ (void)number; }")]),
    "keeps-depth": ("throw-3", "the thread is in no hook any more", "an exception leaves the batch depth raised, as today", [
        ("native/shells.c", "    if (call->counted) core_hour_ends(call->row);\n    if (rules->duty & WRITES) writer_leaves(call->thread, call->depth);\n    bump(", "    if (call->counted) core_hour_ends(call->row);\n    bump(")]),
    "keeps-ticking": ("throw-3", "the recorder may work again", "an exception leaves the hour under way", [
        ("native/shells.c", "rules->name, NULL);\n    if (call->counted) core_hour_ends(call->row);\n", "rules->name, NULL);\n")]),
    "keeps-priority": ("held", "the game's thread has its own priority", "a held capture leaves the game's thread raised", [
        ("native/gate.c", "    if (priority != THREAD_PRIORITY_ERROR_RETURN) SetThreadPriority", "    if (priority == THREAD_PRIORITY_BELOW_NORMAL) SetThreadPriority")]),
    "lowers-on-escape": ("passing", "the DLL stays while Windows unwinds", "the in-flight count goes down when an exception passes", [
        ("native/shells.c", "    bump(&call->thread->escaped[rules->family]);\n", "    bump(&call->thread->left[rules->family]);\n")]),
    "counts-behind-gate": ("parked", "the DLL stays as long as one thread is still at the gate", "a thread at the gate isn't counted, as today", [
        ("native/shells.c", "    if (rules->duty & WRITES) writer_enters(t, call->depth, rules->duty);\n", "    atomic_fetch_sub(&t->entered[rules->family], 1);\n    if (rules->duty & WRITES) writer_enters(t, call->depth, rules->duty);\n    atomic_fetch_add(&t->entered[rules->family], 1);\n"),
        ("native/threads.c", "if (atomic_load(&arriving) || core_waiting()) return 1;", "if (atomic_load(&arriving)) return 1;")]),
    "no-look-at-code": ("standing", "the DLL stays as long as a thread stands in it", "nobody looks where the threads stand", [
        ("hooks/publication.blood", "    for t in threads { if t.held && is_in(ours, t.ip) { return .Busy } }\n", "    let _ = ours.len() + threads.len()\n")]),
    "no-last-look": ("lingering", "done, but it stays", "nobody looks for threads that began in the DLL", [
        ("quiet.blood", "    while is_anyone_from(image) {", "    while false && is_anyone_from(image) {")]),
    "windows-keeps-callbacks": ("ending", "crash", "Blood's thread-end callbacks are registered with Windows, as Blood does", [
        ("native/threads.c", '__asm__("FlsAlloc")', '__asm__("core_unused_alloc")'),
        ("native/threads.c", '__asm__("FlsGetValue")', '__asm__("core_unused_get")'),
        ("native/threads.c", '__asm__("FlsSetValue")', '__asm__("core_unused_set")')]),
    "keeps-heap": ("repeat", "no memory is left", "the DLL's heap outlives it", [
        ("native/heap.c", "        HeapDestroy(heap);\n", "")]),
    # Not a control: the same hooks with their callbacks in C, to compare what a call costs.
    "callbacks-in-c": ("measure", "", "", [
        ("callbacks.blood", '@export("core_hourly_after")', '@export("core_unused_0")'),
        ("callbacks.blood", '@export("core_set_stock_before")', '@export("core_unused_1")'),
        ("callbacks.blood", '@export("core_grant_after")', '@export("core_unused_5")'),
        ("callbacks.blood", '@export("core_strike_before")', '@export("core_unused_2")'),
        ("callbacks.blood", '@export("core_strike_after")', '@export("core_unused_3")'),
        ("callbacks.blood", '@export("core_forecast_after")', '@export("core_unused_4")'),
        ("package.blood", '"native/rehearsal.c",', '"native/rehearsal.c", "native/callbacks.c",')]),
    "keeps-handle": ("repeat", "no handle is left", "the reader's handle is never closed", [
        ("native/gate.c", "void core_reader_close(void) { if (reader) CloseHandle(reader); }", "void core_reader_close(void) {}")]),
}


def place(folder, file):
    """Where a file of the core lies in a build's sources: C in the DLL's own package, Blood in the collector's."""
    if file.startswith("native/") or file == "package.blood":
        return folder / "apps" / "collector" / file
    return folder / "pkg" / "collector" / (file if "/" in file else f"core/{file}")


def judge(name, scenario, lines, code):
    """Says PASS when the scenario failed the way it must."""
    _, words, broken, _ = CONTROLS[name]
    failed = [line for line in lines if line.startswith("FAIL")]
    if words == "crash":
        died = not any(line.startswith("END") for line in lines)
        hit = [line for line in failed if "crashed" in line] or ([f"the process died with {code}"] if died else [])
    else:
        hit = [line for line in failed if words in line]
    seen = f'{scenario} fails: "{hit[0]}"' if hit else f"{scenario} doesn't notice (exit {code}, other failures: {failed[:3]})"
    return f"{'PASS' if hit else 'FAIL'} control {name}: {broken}; {seen}"
