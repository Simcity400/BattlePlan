"""The controls: each breaks one mechanism of the core on purpose, and names the check that must then fail. `run.py controls`
builds and runs them."""

OF_THE_WRITER = {"questions-trap-unheard", "only-the-first-tells", "throws-the-first-hour-away", "one-refusal-ends-the-run", "tells-it-again-as-loaded"}
CONTROLS = {
    "no-gate": ("parked", "the game's thread and another one wait at the gate", "writers don't wait at the gate", [
        ("native/shells.c", "while (depth == 0 && (atomic_load_explicit(&core_gate, memory_order_acquire) ||", "while (depth == 9 && (atomic_load_explicit(&core_gate, memory_order_acquire) ||")]),
    "nobody-has-his-own": ("own-store", "passes the shut gate", "a call for what is the thread's own is asked like any other", [
        ("native/shells.c", "if (owns[i].hook == hook) { *out = owns[i].rule; return 1; }", "if (owns[i].hook == hook) { *out = owns[i].rule; return 0; }")]),
    "everything-is-his-own": ("own-store", "or to what all share, waits there", "the block is compared with nothing", [
        ("hook/note.blood", "0xc0 | (register & 7) << 3, 0x0f, 0x84])", "0xc0, 0x0f, 0x84])")]),
    "no-look-at-writers": ("play", "no value is torn", "a capture doesn't wait for writers under way", [
        ("native/gate.c", "if (t != held && atomic_load(&t->inside)) return 1;", "if (t != held && !t) return 1;")]),
    "reads-halfway": ("within", "stands in no hour that doesn't say so", "a capture reads in the middle of its own thread's writer, and doesn't say so", [
        ("native/gate.c", "atomic_load(&held->inside) & HALFWAY || held->halfway)", "atomic_load(&held->inside) & 0 || held->halfway)")]),
    "no-marks": ("play", "no value is older than its hour", "changed rows are not marked", [
        ("native/marks.c", "    if (row < 0 ||", "    if (row != EVERY_ROW) return;\n    if (row < 0 ||")]),
    "unnamed-is-nothing": ("unnamed", "neither change is missing", "a row that no callback names counts as unchanged", [
        ("native/shells.c", "        core_mark(rules->marks, call->row);\n    }\n", "        if (call->row != EVERY_ROW) core_mark(rules->marks, call->row);\n    }\n")]),
    "remembers-lost-frames": ("frame-memory", "the next frame has what the lost one held", "the values of a frame that found no memory count as told", [
        ("capture/reader.blood", "    if !collector.core.stage(encode_frame(frame)) { return false }\n", "    let ready = collector.core.stage(encode_frame(frame))\n"),
        ("capture/reader.blood", "names.drop_front(frame.names.len())\n    }\n    true\n}\n", "names.drop_front(frame.names.len())\n    }\n    ready\n}\n")]),
    "nobody-raises": ("gives-way", "whoever waits for a lock raises the one that holds it", "a thread that gave way stays below the game although somebody waits for its lock", [
        ("native/guard.c", "        if (!core_idles) core_side_waits();\n", "")]),
    "never-gives-way": ("gives-way", "the thread that tells gives way to the game", "telling has the game's own priority", [
        ("native/side.c", "    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);\n", "")]),
    "writes-behind": ("gives-way", "the writer is behind and gives way no more", "a writer that is behind stays below the game", [
        ("native/side.c", "behind ? THREAD_PRIORITY_NORMAL : THREAD_PRIORITY_LOWEST", "THREAD_PRIORITY_LOWEST")]),
    "paused-for-good": ("gives-way", "half a second later it is raised although no hour ends", "in a paused game nobody raises what gave way", [
        ("native/dll.c", "        core_side_looks();\n", "")]),
    "counts-only-hours": ("gives-way-paused", "half a second later the writer stands beside the game's threads", "what stands in no count of hours is left below the game for good", [
        ("native/side.c", " > SOON_MS) core_side_rises", " > SOON_MS && (core_telling() || core_hours_queued())) core_side_rises")]),
    "forgets-running-hours": ("stopped-inside", "that hour is counted, and lost", "an hour still under way at the end isn't counted", [
        ("native/ledger.c", "    hours.ended += hours.running;\n", "")]),
    "gives-the-last-hour-a-second": ("inside-update inside-midnight", "the end waits", "the end gives the game one second for the last hour", [
        ("native/gate.c", "        if (!can_be_asked()) {\n", "        if (at - since >= 1000) break;\n        if (!can_be_asked()) {\n")]),
    "asks-nobody-for-the-last": ("last-bare last-refused", "the last hour is recorded like the others", "the end waits for an hour that nobody has been asked to read", [
        ("native/gate.c", "            ask_once_more();\n", "            if (at - since >= 5000) break;\n")]),
    "counts-on-behind-the-end": ("inside-midnight", "the last hour is recorded like the others", "hours that begin behind the end are counted too", [
        ("native/ledger.c", "    u32 counted = hours.open && !is_closing;\n", "    u32 counted = hours.open;\n")]),
    "reads-the-next-for-the-last": ("last-overtaken", "nobody tried to read it in a later world", "an hour behind the end leaves the last one waiting, and it is read out of a later world", [
        ("native/ledger.c", "    u32 counted = hours.open && !is_closing;\n", "    u32 counted = hours.open && !is_closing;\n    if (is_closing) { ReleaseSRWLockExclusive(&lock); return 0; }\n")]),
    "forgets-what-is-owed": ("last-owed", "recorded at the second try", "the end doesn't wait for an hour that is to be read once more", [
        ("native/ledger.c", "atomic_load(&core_hour_waits) || is_owed_now,\n", "atomic_load(&core_hour_waits),\n")]),
    "a-hanging-game-says-so-too": ("hangs-inside", "gives no sign of life", "a game that hangs counts as one that works, so nobody ends the wait for it", [
        ("native/gate.c", "        if (ran != had_run) has_moved = 1;\n", "        has_moved = 1;\n")]),
    "waits-for-the-dead": ("killed-inside hangs-writing", "", "the end waits for ever for a thread that stands or died while it wrote", [
        ("native/gate.c", "at - moved_at >= STANDS && at - ready_at >= STANDS", "0")]),
    "waits-for-a-hanging-game": ("hangs-inside hangs-behind", "", "the end waits until the recorder gives everything up when the game hangs in its hour", [
        ("native/gate.c", "hour.is_in_game && at - moved_at >= HANGS", "0")]),
    "tries-for-ever": ("hangs-in-ours", "", "a reading that nobody can make is asked for again and again", [
        ("native/gate.c", "is_ready && in_vain >= TRIES", "0")]),
    "leaves-ended-threads": ("exit-inside", "no value is torn", "a thread that ends in the middle of a writer goes unnoticed", [
        ("native/threads.c", "    if (atomic_load(&t->inside)) core_stop(ESCAPED, \"a hooked call\", \"its thread ended in the middle of it\");\n", "")]),
    "goes-before-it-is-done": ("leaves-behind", "the recorder goes on while a thread still keeps the DLL", "the recorder waits until the DLL is out of the game", [
        ("native/dll.c", "    if (held[DONE]) SetEvent(held[DONE]);\n", ""),
        ("native/dll.c", "    let_go(PROGRESS);\n", "    let_go(PROGRESS);\n    if (held[DONE]) SetEvent(held[DONE]);\n")]),
    "stays-without-a-word": ("lingering", "done, but it stays", "what keeps the DLL in the game after the recording is over is told nobody", [
        ("native/dll.c", "    if ((*stays && !had_to_stay) || (atomic_load(&core_stopped) && !had_stopped)) last_words(module);\n", "")]),
    "first-piece-only": ("straggler", "its half-done change was never read", "only the piece a function begins with is searched for a writer under way", [
        ("functions.blood", "if head & 0x20 == 0 { return at }", "if head & 0x20 == 0 || true { return at }")]),
    "skips-first-bytes": ("straggler", "its half-done change was never read", "a way back to the first byte of a further piece isn't seen", [
        ("functions.blood", "if s.begin == at { s.begin += 1 }", "s.begin += 1")]),
    "one-trap-ends-it": ("trap-runtime", "the collector takes itself out", "a trap on the collector's own thread skips the way out", [
        ("native/dll.c", "    finish(module);\n", "    if (blood_cdylib_last_trap()) return 1;\n    finish(module);\n")]),
    "no-second-try": ("trap-steps", "each time the game has its own code back", "a step of the way out that trapped isn't tried again", [
        ("native/dll.c", "    return !atomic_load(&core_gone) && blood_cdylib_last_trap() && core_answer((void *)what, of, OWN);", "    return 0;")]),
    "only-blood-tells": ("trap-for-good", "the last status is C's own", "nobody else tells the recorder when Blood can't", [
        ("native/dll.c", "if (core_has_session() && !step(tells, module)) tell_plainly();", "if (core_has_session() && !step(tells, module) && !session) tell_plainly();")]),
    "leaves-half-records": ("part-written", "the part is taken back", "a record that was written in part stays in the file", [
        ("native/ledger.c", "        SetEndOfFile(file);\n", "")]),
    "keeps-cut-records": ("cut", "both sessions are there", "what a crash cut off stays behind the next session", [
        ("records.blood", " || Win.cut(file) == 0 {", " {")]),
    "counts-after-blood": ("trap-written", "is a frame", "an hour counts as written only once Blood's call came back", [
        ("native/ledger.c", "    hours.written += hours_in_hand;\n    hours.queued -= hours_in_hand;\n    hours_in_hand = 0;\n}\n", "}\n"),
        ("native/ledger.c", "        hours.queued -= hours_in_hand;\n", "        hours.queued -= hours_in_hand;\n        hours.written += broken ? 0 : hours_in_hand;\n")]),
    "waits-for-the-turn": ("requests", "in a paused game the recorder has its answer", "the writer isn't woken for what the recorder asks", [
        ("native/ledger.c", "    asks_for_a_turn = 1;\n", "")]),
    "forgets-the-reason": ("blocked", "the error is reported", "why a write failed is written over", [
        ("native/ledger.c", "    else if (!*words) core_join(", "    else core_join(")]),
    "leaves-gate-shut": ("quit-reading", "a late call finds the gate open", "the gate stays shut when the process ends", [
        ("native/dll.c", "if (process_exit) core_gate_ends(); else core_threads_end();", "if (!process_exit) core_threads_end();")]),
    "trap-keeps-certificate": ("stale-trap", "no frame has the old value", "a trap goes unnoticed, and the row that it left unnamed counts as unchanged", [
        ("native/shells.c", "        core_mark(rules->marks, call->row);\n    }\n", "        if (call->row != EVERY_ROW) core_mark(rules->marks, call->row);\n    }\n"),
        ("native/shells.c", "    if (!answer && !core_is_gone()) core_give_family_up(hook);\n", "    (void)hook;\n"),
        ("native/shells.c", "    else { call->row = EVERY_ROW; call->has_event = 0; }\n    if (rules->marks", "    else return;\n    if (rules->marks")]),
    "throw-keeps-certificate": ("stale-throw", "no frame has the old value", "an exception goes unnoticed, and rows are marked only after a call", [
        ("native/shells.c", "int first = core_stop(ESCAPED, rules->name, NULL);", "int first = 0;"),
        ("native/shells.c", "    if (rules->marks != MARKS_NO_MARKS) core_mark(rules->marks, call->row);\n}\n", "}\n")]),
    "admits-at-once": ("straggler", "its half-done change was never read", "captures read although a writer that nobody sees may be under way", [
        ("unseen.blood", "        if suspects.is_empty() {", "        if suspects.is_empty() || true {")]),
    "guesses-the-way-out": ("straggler-foreign", "its half-done change was never read", "code without unwind data is taken for a function that pushes nothing", [
        ("native/walk.c", "        else if (steps || !RtlPcToFileHeader((void *)at.Rip, &data)) return 0;\n", ""),
        ("native/walk.c", "    if (next_word == (to - from) / 8) return 0;\n", "    if (next_word == 0) return 0;\n")]),
    "every-frame-is-unseen": ("sleeper", "a thread that sleeps in a hooked call is no reason to wait", "a frame of a hooked function counts, whoever called it", [
        ("unseen.blood", "        if at >= w.ours.begin && at < w.ours.end {", "        if at == 1 {")]),
    "every-word-is-a-frame": ("sleeper", "what an old call left on a stack is no reason to wait", "every word on a stack counts as a frame", [
        ("unseen.blood", "        if Core.walk_out() == 0 { break }", "        break")]),
    "drops-when-busy": ("play", "no call is missing", "an event is dropped when another thread holds the ledger", [
        ("native/ledger.c", "    if (!clock && core_own && tell(&core_own->telling, event)) return;\n", "    static SRWLOCK busy = SRWLOCK_INIT;\n    if (!TryAcquireSRWLockExclusive(&busy)) return;\n    int kept = !clock && core_own && tell(&core_own->telling, event);\n    ReleaseSRWLockExclusive(&busy);\n    if (kept) return;\n")]),
    "trap-ignored": ("trap-write trap-runtime", "the trap stops the recording", "nobody asks whether Blood trapped", [
        ("native/core.h", "    if (!answer && !core_is_gone()) core_trapped(what);\n", "    (void)what;\n")]),
    "one-hook-ends-it": ("trap-before trap-after trap-locked-hook notes-trap", "the recording goes on without it", "a trap in the callback of a hook ends the recording", [
        ("native/ledger.c", "    if (core_refused_bytes || atomic_load(&core_stopped)) { core_trapped(name); return 0; }\n", "    if (name) { core_trapped(name); return 0; }\n")]),
    "goes-quiet": ("notes-trap", "no value is older than its hour", "a family that trapped is asked no more, and its marks still count", [
        ("native/shells.c", " core_family_refuse(family); }\n    ReleaseSRW", " atomic_store(&refused[family], 1); }\n    ReleaseSRW")]),
    "closes-over-the-witness": ("witness-slow", "the end waits for it", "the end closes the witness while somebody still writes it", [
        ("native/progress.c", "    for (u32 some; (some = atomic_load(&telling)) != 0;) WaitOnAddress(&telling, &some, sizeof some, INFINITE);\n    AcquireSRWLockExclusive(&held_lock);\n", ""),
        ("native/progress.c", "    core_hold(DETAIL, 0);\n    ReleaseSRWLockExclusive(&held_lock);\n", "    core_hold(DETAIL, 0);\n")]),
    "questions-trap-unheard": ("refused-asked", "it has stopped by name", "a trap in the thread of the recorder's questions stops nothing, and nobody misses the hours that it has spoilt", [
        ("native/dll.c", "!core_outlives_trap(QUESTIONS, spool_is_whole)", "!outlives_nothing()"),
        ("native/dll.c", "static HANDLE questions;\n", "static HANDLE questions;\nstatic int outlives_nothing(void) { (void)spool_is_whole; core_panicked(QUESTIONS, blood_last_trap_msg()); return 0; }\n"),
        ("spool/spool.blood", "{ if QUEUE.is_lost() { ", "{ if false && QUEUE.is_lost() { ")]),
    "only-the-first-tells": ("refused-slow", "it has stopped by name with its witness", "whoever had no memory tells of it only when nobody else stopped the recording before him", [
        ("native/ledger.c", "    if (first || core_refused_while_running) core_witness_failure(what);\n", "    if (first) core_witness_failure(what);\n")]),
    "questions-end": ("question-trap", "is answered all the same", "a trap at one question ends the answering", [
        ("native/dll.c", "!core_outlives_trap(QUESTIONS, spool_is_whole)", "core_outlives_trap(QUESTIONS, spool_is_whole) < 2")]),
    "writes-in-silence": ("slow-finish", "the status and the steps go on", "nobody hears of us while the last hours are written", [
        ("native/dll.c", "    if (!atomic_load(&core_stopped)) core_answer(tells, NULL, OWN);\n    if (told", "    if (waiting) return;\n    if (told")]),
    "trusts-the-order": ("overrun", "is lost, not mistaken for the next", "an unread hour is read without asking whether it is still that hour", [
        ("capture/reader.blood", "    if capture.loaded == 0 && hour.to_i64() != capture.hour { fail collector.core.Unreadable {} }\n", "")]),
    "loses-the-loss": ("unreadable", "each of", "an hour that couldn't be read counts as read", [
        ("native/ledger.c", "    if (!nothing) core_mark_everything();\n", "    if (!nothing) { core_mark_everything(); hours.settled = hours.ended; hours.written++; }\n")]),
    "numbers-from-zero": ("play", "event numbers go up by one from", "a session starts its numbers at zero", [
        ("native/ledger.c", "{ next_number = number; world =", "{ (void)number; world =")]),
    "keeps-depth": ("throw-3", "the thread is in no hook any more", "an exception leaves the batch depth raised, as today", [
        ("native/shells.c", "    if (rules->duty & WRITES) writer_leaves(call->thread, call->depth);\n    bump(", "    bump(")]),
    "keeps-ticking": ("throw-3", "the recorder may work again", "an exception leaves the hour under way", [
        ("native/shells.c", "    if (call->counted) core_hour_ends(call->row);\n    if (rules->duty == BATCH && call->depth == 0) core_batch_ends(call->thread);\n    if (rules->duty & WRITES) writer_leaves(call->thread, call->depth);\n    bump(", "    if (rules->duty == BATCH && call->depth == 0) core_batch_ends(call->thread);\n    if (rules->duty & WRITES) writer_leaves(call->thread, call->depth);\n    bump(")]),
    "lowers-on-escape": ("passing", "the DLL stays while Windows unwinds", "the in-flight count goes down when an exception passes", [
        ("native/shells.c", "    bump(&call->thread->passed[rules->family].escaped);\n", "    bump(&call->thread->passed[rules->family].left);\n")]),
    "counts-behind-gate": ("parked", "the DLL stays as long as one thread is still at the gate", "a thread at the gate isn't counted, as today", [
        ("native/shells.c", "    if (rules->duty & WRITES) writer_enters(call->thread, call->depth, rules->duty, rules->family);\n", "    if (rules->duty & WRITES) { atomic_fetch_sub(&call->thread->passed[rules->family].entered, 1); writer_enters(call->thread, call->depth, rules->duty, rules->family); atomic_fetch_add(&call->thread->passed[rules->family].entered, 1); }\n"),
        ("native/threads.c", "if (atomic_load(&arriving) || core_waiting()) return 1;", "if (atomic_load(&arriving)) return 1;")]),
    "no-look-at-code": ("standing", "the DLL stays as long as a thread stands in it", "nobody looks where the threads stand", [
        ("hook/publication.blood", "    for t in threads { if is_in(ours, t.ip) { return .Busy } }\n", "    let _ = ours.len() + threads.len()\n")]),
    "no-last-look": ("lingering", "done, but it stays", "nobody looks for threads that began in the DLL", [
        ("quiet.blood", "    while is_anyone_from(image) {", "    while false && is_anyone_from(image) {")]),
    "windows-keeps-callbacks": ("ending", "crash", "Blood's thread-end callbacks are registered with Windows, as Blood does", [
        ("native/threads.c", '__asm__("FlsAlloc")', '__asm__("core_unused_alloc")'),
        ("native/threads.c", '__asm__("FlsGetValue")', '__asm__("core_unused_get")'),
        ("native/threads.c", '__asm__("FlsSetValue")', '__asm__("core_unused_set")')]),
    "leaves-a-block": ("repeat", "no memory is left", "each recording leaves 64 bytes in the game's own heap", [
        ("native/heap.c", "if (reason == DLL_PROCESS_ATTACH) { core_handles_watch(); ", "if (reason == DLL_PROCESS_ATTACH) { core_handles_watch(); (void)HeapAlloc(GetProcessHeap(), 0, 64); ")]),
    "keeps-heap": ("repeat", "no memory is left", "the DLL's heap outlives it", [
        ("native/heap.c", "        HeapDestroy(heap);\n", "")]),
    "keeps-handle": ("repeat", "no handle is left", "the reader's handle is never closed", [
        ("native/gate.c", "void core_reader_close(void) { if (reader) core_let_go(reader); if (stirs)", "void core_reader_close(void) { if (stirs)")]),

    "clears-the-upper-halves": ("kinds", "behind a tap the upper halves", "a tap's observer is called without the entry that keeps the upper halves", [
        ("native/shells.c", "MIDDLE, core_keep_wide, site)", "MIDDLE, core_tapped, site)")]),
    "forgets-a-register": ("kinds", "a function whose hook jumps on finds every register", "an entry that jumps on doesn't put R10 back", [
        ("native/stubs.S", "    mov r10, [rsp + 0x48]\n", "")]),
    "hands-over-old-words": ("kinds", "what the callback before the game's function leaves alone", "the two words between the callbacks hold whatever lay on the game's stack", [
        ("native/shells.c", "    call->kept[0] = call->kept[1] = 0;\n", "")]),
    "frees-a-busy-call": ("inside-table", "the hook over that call stays while the call is under way", "the site of a call through a table changes while the call is under way", [
        ("hook/publication.blood", "    if h.counter == 0 && Passages.inside(h.owner) != 0 { return true }\n", "")]),
    "lets-strays-go": ("stray", "a change that nobody sees the end of stops the recording", "nobody minds a change outside of every hooked writer", [
        ("native/shells.c", "call->depth == 0 && core_batches_seen()", "call->depth == 9 && core_batches_seen()")]),
    "waits-for-the-first-update": ("paused", "a paused game has one frame", "the world we came into is first read when somebody plays on", [
        ("native/ledger.c", "    atomic_store(&core_world_waits, 1);\n", "")]),
    "reads-the-first-world-for-ever": ("paused", "a paused game has one frame", "every batch return reads the world we came into again", [
        ("native/ledger.c", "    atomic_store(&core_world_waits, 0);\n", ""),
        ("native/ledger.c", "loaded = !hour && !again && world != captured_world;", "loaded = !hour && !again;")]),
    "looks-and-goes-on": ("look-only", "asked only to look, it leaves by itself", "a look at the sites doesn't end the attach", [
        ("rehearsal.blood", 'if fault.phase == "look" { look_on(fault.ordinal)? }', 'if fault.phase == "look" { return }')]),
    "goes-on-after-a-trap": ("trap-hour", "the 50th ends the recording", "a trap in the reading of an hour is taken for an hour that can't be told", [
        ("runtime.blood", "{ rehearse(.Hour) }", "&& Rehearsal.reach(.Hour) != 0 { return .Unreadable }")]),
    "forgets-the-tail": ("straggler-tail", "its half-done change was never read", "only the hooked function is searched for, not those that it ends in", [
        ("functions.blood", "    while next < known.len() {", "    while false && next < known.len() {")]),
    "keeps-the-unread-hour": ("load", "and none is lost to a load", "a save is loaded over an hour that nobody has read", [
        ("native/gate.c", "void core_read_before_load(void) { read_in_time(hour_waits, 1); }", "void core_read_before_load(void) {}")]),
    "a-load-waits-for-nobody": ("load-often", "hours is lost to them", "a save that is loaded while an older hour is told takes the one that waits with it", [
        ("native/gate.c", "void core_read_before_load(void) { read_in_time(hour_waits, 1); }", "void core_read_before_load(void) {}"),
        ("native/gate.c", "static int must_wait(u32 question) { return !is_answered(question) &&", "static int must_wait(u32 question) { return !is_answered(question) && !hour_waits() &&")]),
    "throws-the-first-hour-away": ("written", "the hour behind it is no loss", "nothing is kept of the hour that the recording has already, so the next one stands on nothing", [
        ("spool/campaign.blood", "    let .Some((branch, _)) = campaign.resumed else { return .None }\n", "    let .Some((branch, _)) = campaign.resumed else { return .None }\n    if branch != 0 { return .None }\n")]),
    "forgets-the-fourth-event": ("written", "the next one finds the events of the first", "an event of the recorder that nobody here uses isn't held, and is gone with his first program", [
        ("core/runtime.blood", "    open_event(.Idle, session.config.idle_event)?\n", "")]),
    "one-refusal-ends-the-run": ("written-disk", "one refusal costs one hour", "an hour that the disk refused ends the stretch, so those on their way behind it are lost with it", [
        ("spool/campaign.blood", "is_spooled: false, failed: .None, troubles: [.Disk]", "is_spooled: false, failed: .Some(NOT_WRITTEN), troubles: [.Disk]")]),
    "tells-it-again-as-loaded": ("written-unread", "and not those that were read at the second try", "the first hour of a world is read at the second try as if no hour had ended, so it is missing on one branch and there on another", [
        ("native/ledger.c", "again = !hour && is_owed(),", "again = 0 && is_owed(),")]),
    "carries-into-the-next-world": ("load-unseen", "has all its values and none of the world before it", "marks and the reader's tables outlive their world", [
        ("native/ledger.c", "take_hour();\n    ReleaseSRWLockExclusive(&lock);\n    core_mark_everything();\n", "take_hour();\n    ReleaseSRWLockExclusive(&lock);\n"),
        ("runtime.blood", "        collector.capture.forget()\n", "")]),
    "loads-through-the-gate": ("load-while-reading", "the load waits until the old world is read", "a hook that sees a load doesn't wait at the gate", [
        ("native/core.h", "    VOIDS = WRITES | 16", "    VOIDS = 16 ")]),
    "counts-loads-as-hours": ("load", "each of", "a world before its first update counts as an hour", [
        ("native/ledger.c", "    frame->hours = !capture->loaded;\n", "    frame->hours = 1;\n")]),
    "misses-the-loaded-world": ("load", "frames show a world before its first update", "a loaded world is first read when its first hour is over", [
        ("native/gate.c", "    read_in_time(core_world_unread, 0);\n", "")]),
    "forgets-the-events-world": ("load", "each event says in which world it happened", "an event doesn't say where it belongs", [
        ("native/ledger.c", "    event->world = clock ? core_played_world(clock, world) : world;\n", "    event->world = 0;\n")]),
    "wants-the-beginning": ("kinds", "each of", "a hook whose function is known only by the one call of it stays out", [
        ("hook/hook.blood", "    if code[0] != 0xe8 || kind == .PushFrame { return .None }\n", "    if code[0] != 0xe8 || kind != .PushFrame { return .None }\n")]),
    "never-rests": ("cores", "the crew that helped to read it rests", "the readers' crew stays as wide as beside the game while an hour is told", [
        ("native/gate.c", "static void slow_down(void) {\n    crews_rest();\n", "static void slow_down(void) {\n    crews_beside();\n")]),
    "vouches-without-the-one": ("refused-alone", "the forts are read whole at each", "a table doesn't know that a hook of another family changes it", [
        ("testgame/hooks.def", "MARKS(fort_marks, forts, USES(widenings), USES(points))", "MARKS(fort_marks, forts, USES(points))")]),
    "misses-what-nobody-shows": ("refused-family", "the other table is still carried", "a family that only the scripted map of a mod needs is refused where there is no such map", [
        ("hookup.blood", "            if is_needless(family_name(family), session.config) { continue }\n", "")]),
    "forgets-the-scripted-map": ("refused-alone", "is asked for", "a family that a scripted map needs is left out without a word", [
        ("hookup.blood", "if is_controllers { !maps.all_controllers && maps.controller_states.is_empty() } else { !maps.victory_point }", "true")]),
    "vouches-without-hooks": ("refused-family", "its table is read whole at each", "the marks of a family that isn't there still count", [
        ("native/shells.c", "if (marked_by[table].families[i] == family) core_marks_blind(table);", "if (marked_by[table].families[i] == family + 100) core_marks_blind(table);")]),
    "leaves-the-dependent": ("refused-family", "its whole family stays out, and so do the names", "a family stays although one that it stands on is missing", [
        ("hookup.blood", "        if Core.family_needs(other, family) != 0 {", "        if Core.family_needs(other, family) == 9 {")]),
    "any-family-ends-it": ("refused-family", "ready although a function of the stocks isn't there", "every family is essential", [
        ("hookup.blood", "    if Core.family_essential(family).is_some() {", "    if Core.family_essential(family).is_some() || true {")]),
    "sees-batches-without-a-hook": ("refused-family", "and that batches were unproven", "batches count as seen although their hook is missing", [
        ("unseen.blood", "Core.admit(if sees_batches() { 1 } else { 0 })", "Core.admit(1)")]),
    "stays-on-the-core": ("cores", "the reader is kept off both halves of the core", "the reader runs wherever Windows likes", [
        ("native/cores.c", "if (sets[i].core != core) others[n++]", "if (sets[i].core != core && !count) others[n++]")]),
    "leaves-the-reader-slow": ("cores", "stands two steps above the game", "a reader that has told an hour goes to sleep at the game's own priority", [
        ("native/gate.c", "        atomic_store(&is_calm, 0);\n        raise_reader();\n", ""), ("native/gate.c", "    rise();\n    wake_reader();\n", "    wake_reader();\n")]),
    "lowers-the-reader": ("still-reading", "behind the closed gate the reader is no slower than the game", "the reader runs below normal, as in Rust", [
        ("native/gate.c", "static void raise_reader(void) { SetThreadPriority(reader, THREAD_PRIORITY_HIGHEST); }", "static void raise_reader(void) { SetThreadPriority(reader, THREAD_PRIORITY_BELOW_NORMAL); }"),
        ("native/gate.c", "    SetThreadPriority(reader, THREAD_PRIORITY_HIGHEST);\n    return", "    SetThreadPriority(reader, THREAD_PRIORITY_BELOW_NORMAL);\n    return")]),
    "trusts-one-reading": ("still-classes", "a priority that reads wrong for a moment costs nobody the reader", "the reader has to read as raised at the first look", [
        ("native/gate.c", "    return GetThreadPriority(reader) != THREAD_PRIORITY_NORMAL;\n", "    return GetThreadPriority(reader) == THREAD_PRIORITY_HIGHEST;\n")]),
    "gives-writers-no-time": ("slow-writer", "a writer that is under way gets the time it needs", "a capture beside the game gives up after two milliseconds, whether it keeps anybody waiting or not", [
        ("native/gate.c", "hinders_since = placement == HELD ? now() : 0;", "hinders_since = now();")]),
    "waits-for-ever": ("slow-writer", "somebody comes to the gate, and the capture gives up", "a capture waits for a writer although it keeps somebody waiting", [
        ("native/gate.c", "if (hinders > patience && (", "if (placement == HELD && hinders > patience && (")]),
    "gives-the-tired-no-time": ("busy-writer", "gets the time it needs, though somebody waits", "a writer that has only lost its processor gets no more time than one that sleeps", [
        ("native/gate.c", "(hinders > longest || !all_get_on(held, most_ns))", "(hinders > longest || !all_get_on(held, 0))")]),
    "reads-beside-at-any-price": ("still-reading-limited", "the game's own thread reads", "a reader that can't be raised reads beside the game", [
        ("native/gate.c", "    if (can_be_raised()) return 1;\n", "    if (can_be_raised() || reader) return 1;\n")]),
    "counts-no-exceptions": ("exceptions", "the status counts the game's own exceptions", "nobody watches for exceptions", [
        ("native/exceptions.c", "    handler = AddVectoredExceptionHandler(1, (PVECTORED_EXCEPTION_HANDLER)(void *)pages);\n", "    (void)handler;\n")]),
    "parks-the-game": ("trap-nested", "the game's own thread plays on", "a trap that Blood has no way out of stops its thread for good", [
        ("native/guard.c", "    if (core_anchor) core_give_up(&core_anchor);\n", "    (void)core_give_up;\n")]),
    "falls-with-the-game": ("bad-pointer-hook", "crash", "nobody stands around our own code when the processor refuses to go on", [
        ("native/stubs.S", "    .seh_handler core_falls, @except\n", "")]),
    "tells-no-witness": ("files", "the witness tells of a failure", "nobody writes the failure witness", [
        ("native/progress.c", "    if (!file || atomic_exchange(&witnessed, 1)) return;\n", "    if (file || atomic_exchange(&witnessed, 1)) return;\n")]),
    "loses-a-step": ("files", "the steps the recorder looks for are there", "a step is missing in `progress`", [
        ("native/dll.c", "    core_step(\"ready\", NULL, -1);\n", "")]),
    "ignores-the-refusal": ("not-continued", "it leaves by itself", "a campaign that can't be continued doesn't end the recording", [
        ("native/dll.c", "u32 core_is_called_off(void) { return atomic_load(&called_off); }", "u32 core_is_called_off(void) { return atomic_load(&called_off) == 9; }")]),
    "takes-damage-for-a-cut": ("damaged-length", "a damaged length is not taken for the end", "a length that can't be right is taken for a record that was cut off", [
        ("records.blood", "    if std.bytes.load_u32_le(bytes, at + 4) != ~len {", "    if false && std.bytes.load_u32_le(bytes, at + 4) != ~len {")]),
    "never-asks-again": ("blind", "the next batch return reads it, though nobody plays on", "a world that couldn't be read is never asked for again", [
        ("native/ledger.c", "        atomic_store(&core_world_waits, hours.open);\n", "")]),
    "hides-an-unread-world": ("blind", "the recording says that a world is missing", "a world that nobody could read isn't counted", [
        ("native/ledger.c", "    worlds_unread += refused_world != 0;\n", "")]),
    "praises-an-empty-recording": ("blind", "the error is reported", "a recording without a frame, whose world couldn't be read, ends well", [
        ("native/dll.c", "    if (account.worlds_unread && !account.frames) core_stop(", "    if (account.worlds_unread && !account.frames && account.lost) core_stop(")]),
    "drops-events-with-the-frame": ("first-frame", "the next one has all that happened until then", "the events of a frame that found no memory go with it", [
        ("native/ledger.c", "    core_free(frame);\n    if (!nothing) core_mark_everything();\n", "    core_free(frame);\n    if (!told) drop_events(&numbered, events_handed);\n    if (!nothing) core_mark_everything();\n")]),
    "leaves-the-hour-under-way": ("last-hour", "the hour that was under way is recorded", "calling off doesn't wait for a running update", [
        ("native/ledger.c", "    u32 unread = hours.running || atomic_load(&core_hour_waits);\n", "    u32 unread = atomic_load(&core_hour_waits);\n")]),
    "counts-the-backlog-as-lost": ("backlog", "hours that wait for it aren't lost", "an hour that isn't written yet counts as lost", [
        ("native/ledger.c", "(hours.open || spool ? hours.queued : 0);", "(hours.open > 1 ? hours.queued : 0);")]),
    "forgets-who-waits": ("still-hurried", "takes it again", "a reader gives its priority up although somebody waits for the next hour already", [
        ("native/gate.c", "    if (somebody_needs_it()) { raise_reader(); hurry_reader(); }\n", "    (void)somebody_needs_it;\n"),
        ("native/gate.c", "        if (sleeps) raise_reader();\n", "")]),
    "waits-by-address": ("still-steps", "the others go on when the gate opens", "the gate waits by address, as it did", [
        ("native/gate.c", "    int sleeps = atomic_load(&turns) == turn;\n    if (sleeps && reader && !is_reader && !atomic_load(&for_a_stop)) {\n        sleeps = WaitForSingleObject(own->wakes, LOOKS_AGAIN_MS) == WAIT_TIMEOUT && atomic_load(&turns) == turn;\n        if (sleeps) raise_reader();\n    }\n    if (sleeps) WaitForSingleObject(own->wakes, core_patience());\n", "    (void)own, (void)raise_reader;\n    if (atomic_load(&turns) == turn) WaitOnAddress(&turns, &turn, sizeof turn, core_patience());\n"),
        ("native/gate.c", "        if (atomic_exchange(&t->sleeps, 0)) SetEvent(t->wakes);\n", "        if (atomic_exchange(&t->sleeps, 0)) WakeByAddressAll(&turns);\n")]),
    "sleeps-without-a-look": ("still-steps", "it hangs", "a waiter doesn't look once more behind saying that he sleeps", [
        ("native/gate.c", "    int sleeps = atomic_load(&turns) == turn;\n    if (sleeps && reader && !is_reader && !atomic_load(&for_a_stop)) {\n        sleeps = WaitForSingleObject(own->wakes, LOOKS_AGAIN_MS) == WAIT_TIMEOUT && atomic_load(&turns) == turn;\n        if (sleeps) raise_reader();\n    }\n    if (sleeps) WaitForSingleObject(own->wakes, most);\n", "    (void)turn, (void)most, WaitForSingleObject(own->wakes, core_patience());\n")]),
    "looks-again-and-again": ("still-batches", "gets out of its batch all the same", "a thread that may be in a batch is looked at every millisecond, whether it had a turn or not", [
        ("unseen.blood", "if Core.has_run_since(thread, had_run) != 0 {", "if Core.has_run_since(thread, had_run) < 2 {"),
        ("unseen.blood", "priv const LONGEST_WAIT_MS: i64 = 64", "priv const LONGEST_WAIT_MS: i64 = 1")]),
    "keeps-the-gate-shut": ("still-late-out", "goes on with the rest of the game", "a stop that is let go keeps the gate shut until its own thread is back", [
        ("native/stand.c", "    hooks_goes_on();\n", "")]),
    "counts-from-the-first-try": ("still-late-then-busy still-late-then-busy-out still-late-then-inside", "after the threads didn't stop in time for six seconds", "the five seconds for somebody in the way begin with the first try, though nobody could see him yet", [
        ("hookup.blood", "    if p.seen is .None { p.seen = .Some(now) }\n", "    if p.seen is .None { p.seen = .Some(p.since) }\n")]),
    "counts-out-early": ("still-inside", "the DLL stays as long as a call is in its last steps", "a call counts as out before our part behind it", [
        ("native/shells.c", "    after(call, rules);\n    count_out(call, rules->family);\n", "    count_out(call, rules->family);\n    after(call, rules);\n")]),
    "leaves-the-counter-asked": ("exceptions", "is still asked", "the exception counter stays registered with Windows", [
        ("native/exceptions.c", "    if (handler) RemoveVectoredExceptionHandler(handler);\n", "")]),
    "leaves-them-standing": ("trap-standing", "crash", "nobody starts the game's threads again after a trap while they stand still", [
        ("native/stand.c", "        while (ResumeThread(thread) == (DWORD)-1 && WaitForSingleObject(thread, 0) != WAIT_OBJECT_0) {}\n", "")]),
    "looks-again-after-a-trap": ("trap-look", "it stays loaded and says why", "a look around that trapped is tried again until it doesn't", [
        ("quiet.blood", "            if seen == .Trapped { return", "            if false && seen == .Trapped { return")]),
    "frees-at-once": ("undone", "crash", "the code of hooks that stood in the game for a moment is freed at once", [
        ("hookup.blood", "    take_back(mut hooks, out, mut crowd)?\n", "    take_back(mut hooks, out, mut crowd)?\n    if !out.is_empty() { collector.hook.leave_nest(nest.place(), table) }\n")]),
    "a-stop-for-each-family": ("still-full", "all hooks are placed in one stop", "the game stands still once for every family", [
        ("hookup.blood", "    swap(mut hooks, mut groups, true, mut crowd)\n", "    for i in 0..groups.len() { swap(mut hooks, mut groups[i..i + 1], true, mut crowd) }\n")]),
    "asks-every-thread": ("still-asleep", "who sleeps needn't say where he stands", "sleeping threads have to say where they are too, and nobody can be raised", [
        ("hook/publication.blood", "    t.is_asked = !still_sleeps(t)\n", "    t.is_asked = true\n")]),
    "raises-nobody": ("still-full", "ready before the processor had time again", "every thread has to say where it is, at its own priority", [
        ("hook/publication.blood", "    t.is_asked = !still_sleeps(t)\n", "    t.is_asked = true\n"),
        ("native/stand.c", "    SetThreadPriority((HANDLE)thread, THREAD_PRIORITY_TIME_CRITICAL);\n", "")]),
    "takes-everyone-for-asleep": ("busy-family", "its family stays out by name", "nobody is asked where he stands", [
        ("hook/publication.blood", "    t.is_asked = !still_sleeps(t)\n", "    t.is_asked = false\n")]),
    "trusts-an-old-look": ("still-woken", "it stands in the bytes of one hook", "a thread that slept a moment ago is taken for one that sleeps", [
        ("hook/publication.blood", "    t.sleeps && ask_scheduler(t, mut known, mut cycles) && known.state != RUNS && known.switches == t.switches && cycles == t.cycles\n", "    let _ = ask_scheduler(t, mut known, mut cycles)\n    t.sleeps\n")]),
    "waits-for-its-turn": ("still-queued", "nobody waits for a thread that waits for its turn", "a thread that can't be raised is waited for until the time is over", [
        ("hook/publication.blood", "            if threads[i].is_slow && !is_out_of_queue(threads[i]) {\n", "            if threads[i].is_slow && threads[i].handle == 0 {\n")]),
    "forgets-who-slept": ("still-asleep", "who sleeps needn't say where he stands", "the look behind the stop doesn't know who slept before it", [
        ("unseen.blood", "    let known = crowd.sleeper(id)\n", "    let known: Option<collector.hook.Thread> = .None\n")]),
    "never-lets-go": ("still-late", "the game goes on long before that is over", "nobody watches how long the game stands", [
        ("native/stand.c", "    if (!atomic_compare_exchange_strong(&state, &holding, LET_GO)) return 0;\n", "    if (!atomic_compare_exchange_strong(&state, &holding, HOLDING) || !holding || holding) return 0;\n")]),
    "changes-a-running-game": ("still-late-list", "it tries again, and says so each time", "the hooks are written although everybody runs again", [
        ("hook/publication.blood", "            if Stand.may_change() == 0 { return .TooLong }\n", "            let _ = Stand.may_change()\n")]),
    "keeps-them-raised": ("still-full", "each thread has its own priority again", "whoever was raised to answer stays raised", [
        ("native/stand.c", "        if (atomic_load(&held[i].raised)) SetThreadPriority(thread, held[i].own);\n", "")]),
    "stops-again-at-once": ("busy-family", "the game runs a hundred times as long as it stood", "a try that failed is made again after a millisecond", [
        ("hookup.blood", "RUNS_FOR_EACH_STOP / 1000 + 1,", "RUNS_FOR_EACH_STOP / 1_000_000_000 + 1,")]),
    "looks-at-every-stack": ("still-asleep", "who sleeps needn't say where he stands", "who sleeps has to say where he stands before the hooks count", [
        ("unseen.blood", "    if sleeps_elsewhere(thread, w, crowd) { return", "    if sleeps_elsewhere(thread, w, crowd) && w.ours.begin == 0 { return")]),
    "forgets-who-sleeps-inside": ("straggler", "its half-done change was never read", "a sleeping thread is in no hooked function, whatever its stack says", [
        ("unseen.blood", "{ if collector.hook.is_in(w.writers, word) || collector.hook.is_in(w.batch, word) { return false } }", "{}")]),
    "looks-without-raising": ("still-full", "nobody waits for the driver's threads", "a thread whose stack is looked at keeps its own priority, and sleepers are asked too", [
        ("unseen.blood", "    if sleeps_elsewhere(thread, w, crowd) { return", "    if sleeps_elsewhere(thread, w, crowd) && w.ours.begin == 0 { return"),
        ("native/walk.c", "own < THREAD_PRIORITY_TIME_CRITICAL && SetThreadPriority(thread, THREAD_PRIORITY_TIME_CRITICAL)", "own == THREAD_PRIORITY_TIME_CRITICAL + 1")]),
    "takes-open-for-closed": ("undone", "that page is closed again too", "a page of the game that didn't close stays writable", [
        ("hook/publication.blood", "        if hooks[i].protection == 0 { hooks[i].protection = was_before(hooks, hooks[i].site, before) }\n", "        hooks[i].protection = before\n")]),
    "takes-a-shared-page-for-open": ("standing", "each page of its code is closed again", "a family forgets that another one has opened the same page", [
        ("hook/publication.blood", "    if before != EXECUTE_READ_WRITE && before != EXECUTE_WRITE_COPY { return before }\n", "    if before != 0 { return before }\n")]),
    "sees-a-batch-that-went": ("undone", "and that batches were unproven", "batches count as seen although their hook was taken out again", [
        ("unseen.blood", "{ Core.family_is_there(family) != 0 && Core.family_refused(family) == 0 }", "{ Core.family_is_there(family) != 0 }")]),
    "names-the-last-hour": ("witness-hook", "names no hour", "the witness names the hour that was read last, whoever fails", [
        ("native/core.h", "extern __declspec(thread) i64 core_attempted_hour;", "extern i64 core_attempted_hour;"),
        ("native/progress.c", "__declspec(thread) i64 core_attempted_hour = NO_HOUR;", "i64 core_attempted_hour = NO_HOUR;"),
        ("native/ledger.c", "        core_attempted_hour = NO_HOUR;\n", ""),
        ("native/gate.c", "        core_attempted_hour = NO_HOUR;\n", ""),
        ("native/gate.c", "    core_attempted_hour = NO_HOUR;\n    core_phase = phase;\n", "    core_phase = phase;\n")]),
    "trusts-the-flush": ("cold-unfelt", "nobody whose stores still waited for memory was overlooked", "a flush that does nothing is taken for one that works", [
        ("native/gate.c", "        is_felt = times == FLUSHES;\n", "        is_felt = 1 + 0 * times;\n")]),
    "writers-dont-fence": ("cold-unfelt", "nobody whose stores still waited for memory was overlooked", "a writer finishes his stores only when he comes back from the gate", [
        ("native/shells.c", "    if (depth == 0 && atomic_load_explicit(&core_fences, memory_order_relaxed)) atomic", "    if (depth == 0 && inside == 0 && atomic_load_explicit(&core_fences, memory_order_relaxed)) atomic")]),
    "fences-too-late": ("still-fences", "each time he has finished his own stores before he looks at the gate", "a writer looks at the gate first and finishes his stores then", [
        ("native/shells.c", "    tell_inside(t, depth, deeper);\n    while (depth == 0 && (atomic_load_explicit(&core_gate, memory_order_acquire)",
         "    tell_inside(t, 1, deeper);\n    u32 shut = atomic_load_explicit(&core_gate, memory_order_acquire);\n"
         "    atomic_thread_fence(memory_order_seq_cst);\n    for (; depth == 0 && (shut"),
        ("native/shells.c", "(first && !asked && hour_is_due() == DUE))) {",
         "(first && !asked && hour_is_due() == DUE)); shut = atomic_load_explicit(&core_gate, memory_order_acquire)) {")]),
    "takes-the-answer-the-wrong-way": ("cold-unfelt", "the collector has found that out", "a flush that is felt is taken for one that isn't, and the other way round", [
        ("native/gate.c", "    if (flush_is_felt()) atomic_store(&core_fences, 0);\n", "    if (!flush_is_felt()) atomic_store(&core_fences, 0);\n")]),
    "says-nothing-of-the-fence": ("cold-unfelt", "the collector has found that out", "the status says always that no writer finishes his own stores", [
        ("status.blood", "writers_fence: gate.fences != 0\n", "writers_fence: gate.fences > 1\n")]),
    "counts-the-whole-computer": ("cores-four", "the crew is as large as on a computer with these", "the cores of the whole computer are counted, not those that the game may use", [
        ("native/cores.c", " && ours >> set->CpuSet.LogicalProcessorIndex & 1", "")]),
    "counts-no-cores": ("cores", "the crew knows how many cores there are", "the crew is started before anybody has read the cores", [
        ("native/cores.c", "    core_cores_read();\n    *processors = 0;\n", "    *processors = 0;\n")]),
    "asks-the-longest": ("still-untold", "one who doesn't answer for long is not waited for", "whoever is silent for seconds counts for all of them", [
        ("hook/publication.blood", "std.num.min(one, most)", "one")]),
    "looks-too-seldom": ("still-comes-and-goes", "somebody who comes and goes is not taken for one who stays", "the game runs a hundred times as long as it stood, however few looks fit into five seconds then", [
        ("hookup.blood", "longest_for_somebody(p) / TRIES", "longest_for_somebody(p)")]),
    "forgets-a-late-stop": ("still-together", "get twice the time after each stop that was too short", "a stop that was too short isn't followed by a longer one", [
        ("native/stand.c", "if (atomic_load(&untold)) hooks_need(", "if (atomic_load(&untold) && !hooks_is_late()) hooks_need(")]),
    "gives-the-silent-more-time": ("still-untold", "one who doesn't answer for long is not waited for", "a stop is followed by a longer one though only one thread kept silent", [
        ("native/stand.c", "waited_for_one(second.QuadPart) ? 0 : ", "waited_for_one(second.QuadPart) == 2 ? 0 : ")]),
    "learns-anew-each-time": ("still-together", "what the stops of the beginning have shown still holds at the end", "each change of hooks begins with the short time again", [
        ("native/stand.c", "{ stood = (Stood){0}; }", "{ stood = (Stood){0}; needed = 0; }")]),
    "lets-them-wait-at-the-end": ("still-late-out", "somebody waits for the end", "after a stop that took too long the game runs a hundred times as long, though somebody waits for the end", [
        ("hookup.blood", "priv const LONGEST_PAUSE_MS: u64 = 1000", "priv const LONGEST_PAUSE_MS: u64 = 5000")]),
    "never-strikes-ours-off": ("still-namesake", "it is a thread of the game all the same", "a thread of ours that has ended stays on the list of those that needn't stop, and a thread of the game has its number", [
        ("native/stand.c", "if (atomic_load(&ours[i]) == GetCurrentThreadId()) atomic_store(&ours[i], 0); }", "if (atomic_load(&ours[i]) == 1) atomic_store(&ours[i], 0); }")]),
    "looks-past-our-own": ("still-ours-inside", "as long as it stands in the DLL that stays", "the look whether anybody is in the DLL leaves our own threads out", [
        ("hook/publication.blood", "(round.purpose != .Look && Stand.is_ours(id) != 0)", "Stand.is_ours(id) != 0")]),
    "comes-back-without-a-fence": ("still-fences", "each time he has finished his own stores before he looks at the gate", "a writer that comes back from the gate looks at it before his stores are through", [
        ("native/shells.c", "\n        tell_inside(t, depth, deeper);\n", "\n        tell_inside(t, 1, deeper);\n")]),
    "stops-only-for-two-ticks": ("still-untold", "all hooks are placed", "where nobody tells who sleeps a stop gets no more time than elsewhere", [
        ("native/stand.c", "atomic_load(&untold) && 2 * needed > usual ? 2 * needed : usual;", "usual;")]),
    "names-no-hour": ("witness-reading", "the witness names the hour that was being read", "the witness never names an hour", [
        ("native/progress.c", "        if (!at && core_attempted_hour != NO_HOUR) {\n", "    if (core_attempted_hour == NO_HOUR - 1) {\n")]),
    "holds-the-game-until-told": ("tell-writes", "the gate is open", "the gate opens only when the hour is told", [
        ("native/gate.c", "    u32 closing = atomic_exchange(&reads_behind, 0);\n    if (!closing) return;\n", "    u32 closing = atomic_load(&reads_behind);\n    if (atomic_load(&core_gate) || !closing) return;\n")]),
    "a-load-takes-what-was-read": ("tell-load", "the hour that was read before the load is recorded", "an hour counts for the world that there is when it was told", [
        ("native/ledger.c", "same = here || atomic_load(&read_world) == capture->world;", "same = here;")]),
    "opens-whatever-is-shut": ("tell-stop", "stays shut when the hour is told", "a capture opens the gate at its end, whoever has shut it", [
        ("native/gate.c", "core_mark_everything();\n    open_gate(closing);\n", "core_mark_everything();\n    open_gate(atomic_load(&core_gate));\n")]),
    "leaves-before-it-is-told": ("tell-held", "the hour that was told then is recorded", "the way out doesn't wait for an hour that is still told", [
        ("native/gate.c", "atomic_load(&core_gate) || core_telling(); }", "atomic_load(&core_gate); }"),
        ("native/gate.c", "atomic_load(&core_gate) || core_telling(); Sleep(1)) {", "atomic_load(&core_gate); Sleep(1)) {"),
        ("native/gate.c", "int is_busy = atomic_load(&core_gate) || atomic_load(&telling);", "int is_busy = atomic_load(&core_gate) != 0;"),
        ("native/ledger.c", "hours.running || hours.reading || atomic_load", "hours.running || atomic_load")]),
    "takes-one-wait-for-another": ("still-call-then-inside", "has his own five seconds", "a call that was under way has used up the time of whoever is found behind it", [
        ("quiet.blood", "else { is_out_of(mut for_calls, false) }", "else { is_out_of(mut for_somebody, false) }")]),
    "knows-of-no-reading": ("images", "knows of it, and can wait", "a hook that doesn't wait at the gate hears nothing of a capture", [
        ("native/gate.c", "atomic_load(&core_own->inside) ? atomic_load(&reads_behind) : atomic_load(&core_gate); }", "atomic_load(&core_own->inside) ? atomic_load(&reads_behind) : 0; }")]),
    "wants-every-family": ("files", "a family that the recorder doesn't want stays out", "nobody asks the recorder which families it wants", [
        ("hookup.blood", " is .Some(why) {\n                keep_out(family, \"construction\", why,", " is .Some(why) && why == \"\" {\n                keep_out(family, \"construction\", why,")]),
    "takes-too-early": ("hour-pending", "the hour stays pending until the writers are out", "the hour is taken before the writers are out", [
        ("native/gate.c", "    core_reach(AT_GATE);\n    u32 out = writers_are_out(placement);",
         "    u32 taken = atomic_exchange(&core_hour_waits, 0);\n    core_reach(AT_GATE);\n"
         "    u32 out = writers_are_out(placement);\n    if (taken) atomic_store(&core_hour_waits, 1);")]),
    "lowers-before-it-opens": ("opens-first", "the gate was open before it gave its priority up", "the reader gives its priority up behind the closed gate", [
        ("native/gate.c", "    is_torn = !open_gate(closing);\n    if (is_reader) slow_down();\n", "    if (is_reader) slow_down();\n    is_torn = !open_gate(closing);\n")]),
    "raises-the-game": ("still-own-pace", "nobody touches the priority of the game's thread", "whoever ends a batch goes before all others for a moment", [
        ("native/gate.c", "    if (reader) ask_reader(&wants_beside);\n", "    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);\n    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);\n    if (reader) ask_reader(&wants_beside);\n")]),
    "lets-it-in-while-told": ("tell-next", "no value is newer than its hour", "a batch begins although an hour waits to be read, because the one before it is still told", [
        ("native/gate.c", "(hour_waits() || world_waits()) && may_read(); }", "(hour_waits() || world_waits()) && !atomic_load(&telling) && may_read(); }"),
        ("native/ledger.c", "    if (atomic_load(&core_hour_waits) && hours.is_late < how) hours.is_late = how;\n", "    (void)how;\n")]),
    "answers-an-older-question": ("tell-next", "right behind the telling, and the batch still waits", "the end of the telling counts as an answer to who came while it went on", [
        ("native/gate.c", "    if (is_reader && atomic_load(&core_gate) == closing) atomic_store(&answered, answers);\n", ""),
        ("native/gate.c", "        if (may_read() && anything_waits()) read_hour(BESIDE, closing); else open_gate(closing);\n        return;\n    }\n    atomic_store(&answered, question);\n",
         "        if (may_read() && anything_waits()) read_hour(BESIDE, closing); else open_gate(closing);\n    }\n    (void)question;\n    atomic_store(&answered, atomic_load(&asked));\n")]),
    "looks-at-one-page": ("refused-family", "each page of its code is closed again", "a page that a site only reaches into counts as one that was open before we came", [
        ("hook/publication.blood", "(h.site + h.checked - 1) / PAGE_BYTES", "h.site / PAGE_BYTES")]),
    "lets-writers-in": ("after-batch", "a writer right behind the batch that ended an hour waits for it", "only batches wait for the hour, and no writer outside of them", [
        ("native/shells.c", "    int first = depth == 0 && duty != HOUR;\n", "    int first = depth == 0 && duty == BATCH;\n")]),
    "keeps-silent": ("held-up", "is recorded and says so", "an hour that was held up looks like any other", [
        ("native/ledger.c", "placement, loaded, again ? LATE : hour ? hours.is_late : IN_TIME};", "placement, loaded, IN_TIME};")]),
    "writes-over-an-hour": ("tell-next", "waits until the third is told", "an update begins although the hour before it can't be read yet", [
        ("native/gate.c", "    if (!waits() || !may_read() || atomic_load(&goes_without)) return;\n    atomic_fetch_add(&kept_waiting, 1);\n    do {", "    if (!waits() || !may_read() || atomic_load(&goes_without) || atomic_load(&telling)) return;\n    atomic_fetch_add(&kept_waiting, 1);\n    do {")]),
    "waits-for-a-reading": ("cut-short", "it hangs", "the game waits for a reading for as long as it takes", [
        ("native/gate.c", "    if (has_end && reader_stands(w)) { go_without(); return; }\n", "    if (has_end && reader_stands(w) && !w) { go_without(); return; }\n")]),
    "cuts-the-slow-short": ("slow-reader", "every hour is recorded", "a reading that gets on is cut short like one that stands still", [
        ("native/gate.c", "    w->silent = moved != w->moves ? 0 : w->silent + step;\n    w->idle = moved != w->moves || ran != w->ran ? 0 : w->idle + step;\n", "    w->idle += step;\n")]),
    "forgets-who-computes": ("slow-reader", "every hour is recorded", "a reader that only computes counts as one that stands still", [
        ("native/gate.c", "moved != w->moves || ran != w->ran ? 0", "moved != w->moves ? 0")]),
    "a-pause-is-a-load": ("cut-short", "nobody has loaded a save", "the world counts as another one for the recording too when the game went on without the reader", [
        ("native/ledger.c", "static void other_world(void) {\n    AcquireSRWLockExclusive(&lock);\n    world++;\n", "static void other_world(void) {\n    AcquireSRWLockExclusive(&lock);\n    played = ++world;\n")]),
    "takes-a-torn-reading": ("cut-short", "no hour has a value of another", "an hour that the game went on in the middle of is recorded", [
        ("native/gate.c", "        if (is_torn || (atomic_load(&core_gate) != closing && !atomic_load(&telling))) answer = answer ? UNREADABLE : answer;\n", ""),
        ("native/gate.c", "    return !is_torn;\n}", "    return 1;\n}"),
        ("native/ledger.c", "same = here || atomic_load(&read_world) == capture->world;", "same = here || atomic_load(&read_world) != 0;")]),
    "settles-a-torn-reading": ("cut-steps", "each name is told once", "the reader isn't told that the game went on in the middle, and lets go of what comes again", [
        ("core/runtime.blood", "{ Core.reading_is_over() != 0 }", "{ Core.reading_is_over() < 2 }")]),
    "asks-and-goes-on": ("trap-errand", "the status counts both", "whoever asked for a round goes on without the part that a trapped job has kept", [
        ("workers/crew.blood", "    if is_whole { assert crew.run(door, jobs) }\n", "    is_whole = is_whole && crew.run(door, jobs)\n")]),
    "keeps-the-spoilt-reader": ("trap-part trap-tell", "the hours behind them are there", "nobody begins a new reader behind a trap", [
        ("capture/reader.blood", "    if READER.is_lost() && !begin_anew() { return .Failed }\n", "")]),
    "tells-them-again": ("trap-tell trap-job", "what it trapped on is told to nobody again", "the events that a reader has trapped on are handed to the next one", [
        ("native/gate.c", "        if (is_broken) core_hour_is_broken();\n", "        if (is_broken) core_mark_everything();\n")]),
    "never-gives-up": ("trap-again", "a trap in each hour stops the recording", "the recording goes on however often a reading traps", [
        ("native/ledger.c", "++breaks_in_a_row == BREAKS_IN_A_ROW || all == BREAKS_IN_ALL", "++breaks_in_a_row == UINT32_MAX || all == UINT64_MAX")]),
    "never-listens-again": ("cut-short", "the hours behind it are whole", "once the game went on without a reading no hook is heard any more", [
        ("native/ledger.c", "    other_world();\n    atomic_store(&core_watching, 1);\n", "    other_world();\n")]),
    "waits-for-the-telling": ("cut-short", "it hangs", "an update waits for the telling of the hour before for as long as it takes", [
        ("native/gate.c", "&& may_read() && !atomic_load(&goes_without); }", "&& may_read(); }")]),
    "misses-a-write": ("notes", "no value is older than its hour", "the short way writes the notes that touch and doesn't keep them", [
        ("hook/note.blood", "    short.close(note.way, plan.size())\n", "    short.close(note.way, if plan.is_told != 0 { plan.size() } else { 0 })\n")]),
    "believes-it-came-out": ("notes", "no value is older than its hour", "a callback that compares behind the gate is always told that nothing changed", [
        ("core/noted.blood", "    before.is_some() && engine.memory.Memory.word(address, width) == before\n", "    before.is_some() && engine.memory.Memory.word(address, width).is_some()\n")]),
    "counts-six-arguments": ("notes", "notes are written on the short way", "the note of a hook with six arguments says that it holds them all", [
        ("native/shells.c", "        *rule = (NoteRule){.count = rules->count < MOST_ARGUMENTS ? rules->count : MOST_ARGUMENTS};\n        for (u32 k = 0; k < rule->count; k++)", "        *rule = (NoteRule){.count = rules->count};\n        for (u32 k = 0; k < rule->count && k < MOST_ARGUMENTS; k++)")]),
    "forgets-the-pass": ("notes", "no value is older than its hour", "nobody hears that a pass came by, which left a hook out", [
        ("native/notes.c", "        if (!count || !passed[hook]) continue;\n", "        if (count || !passed[hook]) continue;\n")]),
    "plays-too-late": ("notes", "no value is older than its hour", "the notes of an hour are played behind its look", [
        ("native/gate.c", "core_events_cut(), core_notes_play() && (core_events_number(),", "core_events_cut(), (core_events_number(),"),
        ("native/gate.c", "        core_frame_settle(answer, &capture);\n", "        core_frame_settle(answer, &capture);\n        core_notes_play();\n")]),
    "tells-by-arrival": ("notes", "no call is missing", "events are numbered as they arrive, those of notes behind all others", [
        ("native/ledger.c", "    put_in_order(&now);\n", "    (void)put_in_order;\n")]),
    "takes-what-the-passed-one-told": ("notes-passed", "stands in its place among his notes", "the reader leaves a sleeping writer's notes for the next hour, but not what he told himself", [
        ("native/ledger.c", " || waits_with_notes(order)) {", ") {\n        (void)waits_with_notes;")]),
    "tells-in-the-notes-moment": ("notes-coarse", "no call is missing", "on a clock that stands still for 100 ns an event has the same moment as the note behind it", [
        ("native/notes.c", "    if (is_steady) return clock;\n", "    return clock;\n")]),
    "sees-nobody-halfway": ("notes-halfway", "stands in no hour that doesn't say so", "nobody looks whether the held thread is in the middle of a function that wrote only a note", [
        ("native/gate.c", "    own->halfway = core_within_note(own);\n", "    own->halfway = 0;\n    (void)core_within_note;\n")]),
    "lets-the-next-batch-in": ("next-batch", "the next batch waits until the hour before it is read", "a batch begins although an hour waits to be read", [
        ("native/shells.c", "    int first = depth == 0 && duty != HOUR;\n", "    int first = depth == 9;\n")]),
    "trusts-what-was-copied": ("notes", "the kept picture of the game holds what the game holds", "the pass forgets a change of bytes that nobody looked at", [
        ("list.c", "|| d->is_gone ? LOOKED : COPIED;", "|| d->is_gone ? LOOKED : SAME;")]),
    "keeps-the-clock": ("notes", "the game got its own results from every call", "RDX isn't put back after the clock was read into it", [
        ("hook/note.blood", "        short.code.push_bytes([0x49, 0x8b, 0x53, plan.size().to_u8()])\n", "")]),
    "takes-the-latest-world": ("notes-worlds", "each event says in which world its call was", "an event counts for the world that there is when it is told", [
        ("native/ledger.c", "    event->world = clock ? core_played_world(clock, world) : world;\n", "    event->world = world;\n")]),
    "loses-an-hour": ("never-over", "no hour is lost for it", "an update writes over an hour that nobody could read, because a writer never comes out", [
        ("native/gate.c", "last = placement == HELD && atomic_load(&is_last);", "last = 0;"),
        ("native/gate.c", "    } while (last && waits() && may_read());\n", "    } while (0);\n")]),
    "trusts-a-half-done-hour": ("notes-halfway", "no value is", "what was half done as an hour was read counts as read", [
        ("native/gate.c", "    if (atomic_exchange(&reads_past, 0)) core_mark_everything();\n", "    atomic_exchange(&reads_past, 0);\n")]),
    "helps-nobody-out": ("starved", "it is helped out", "a writer that lost its processor in the middle of a hook keeps its own priority", [
        ("native/threads.c", "own < THREAD_PRIORITY_HIGHEST && SetThreadPriority(thread, THREAD_PRIORITY_HIGHEST) ? own", "own == THREAD_PRIORITY_TIME_CRITICAL + 1 ? own")]),
    "keeps-it-raised": ("starved", "has its own priority again", "whoever was helped out stays raised", [
        ("native/threads.c", "GetThreadPriority(t->helped) == THREAD_PRIORITY_HIGHEST) SetThreadPriority(t->helped, t->own_priority);", "GetThreadPriority(t->helped) == THREAD_PRIORITY_ERROR_RETURN) SetThreadPriority(t->helped, t->own_priority);")]),
    "lets-the-other-batch-go-on": ("under-way", "makes nobody late", "a batch of another thread goes on although an hour waits to be read", [
        ("native/shells.c", "    if (depth != 1 || !core_may_stand_aside(t)) return 0;\n", "    if (depth != 9 || !core_may_stand_aside(t)) return 0;\n")]),
    "leaves-the-short-way-open": ("under-way", "makes nobody late", "notes are written on the short way although the hour is over", [
        ("native/notes.c", "        if ((u64)InterlockedCompareExchange64(t->cursor_at, 0, (LONG64)at) == at) break;\n", "        break;\n")]),
    "names-no-nested-change": ("nested", "went on in the middle of a function says so", "another thread changes things behind an hour's end, in the middle of a function that began before it, and nobody says so", [
        ("native/shells.c", "        else if (hour_is_due() == DUE) core_hour_is_late(LATE);\n", "")]),
    "misses-what-is-told-late": ("looked-at", "stands in no hour that doesn't say so", "a hook that only looks tells something behind an hour's end, and nobody says so", [
        ("native/shells.c", "    if (hour_is_due() == DUE && !core_is_no_writer(t)) core_hour_is_late(LATE);\n", "    (void)t;\n")]),
    "misses-a-look-in-a-change": ("looked-outside", "makes the hour late", "a hook that only looks, in the middle of a change outside of every batch, tells something behind an hour's end, and nobody says so", [
        ("native/shells.c", "    if (hour_is_due() == DUE && !core_is_no_writer(t)) core_hour_is_late(LATE);\n", "    if (hour_is_due() == DUE && atomic_load(&t->in_batch)) core_hour_is_late(LATE);\n")]),
    "asks-only-as-a-look-begins": ("looked-at", "also when the look began before it", "a look that began before an hour's end and tells behind it is only asked for as it begins", [
        ("native/shells.c", "    if (!(rules->duty & WRITES) && rules->after) looker_enters(call->thread);\n", "")]),
    "tells-it-an-hour-early": ("looked-outside", "stands in the next hour", "what a thread in no writer tells behind an hour's end stands in that hour", [
        ("native/ledger.c", "event->number > end) {", "event->number > end && !end) {")]),
    "writes-over-a-note": ("numbered", "is told once", "a thread that opened its short way as an hour ended closes it without the lock, while whoever ended the hour still writes down where it stood; that moment is made longer, by another length each time", [
        ("native/notes.c", "== DUE) close_own(t);\n", "== DUE) { (void)close_own; set_cursor(0); }\n"),
        ("native/notes.c", "        atomic_store(&t->paused_at, at);\n", "        static u32 longer;\n        for (u32 i = 1u << longer++ % 12; i; i--) YieldProcessor();\n        atomic_store(&t->paused_at, at);\n")]),
    "loads-over-the-hour": ("load-inside", "takes no hour with it", "a save that is loaded in the middle of a change takes the unread hour with it", [
        ("native/shells.c", "    if (duty == VOIDS) core_read_before_load();\n", "    if (duty == VOIDS && depth <= 1) core_read_before_load();\n")]),
    "reads-a-dead-thread": ("killed", "crash", "the place of a killed thread is read and nobody catches the fault", [
        ("native/notes.c", "__try { at = close_cursor(t); } __except (EXCEPTION_EXECUTE_HANDLER)", "__try { at = close_cursor(t); } __except (EXCEPTION_CONTINUE_SEARCH)")]),
    "forgets-that-the-hour-is-over": ("straggler", "says that later values may be in it", "an hour that ends before the first capture isn't known to be over, so the batches behind it go into it without a word", [
        ("native/gate.c", "{ if (hour_waits()) core_hour_is_over(); return; }", "return;")]),
    "waits-for-the-helper": ("helps", "the reader does that job again", "a job that somebody has begun counts as done only when he is through", [
        ("list.c", "else if (who == NOBODY) does(l, s->table, turn, NULL);", "else if (who == NOBODY) { while (!atomic_load(&turn->done)) {} takes_down(l, s->table, turn); }")]),
    "forgets-who-looks": ("helps", "stays, he alone", "nobody knows of a helper that lost his processor that he may still be looking at the list", [
        ("list.c", "    atomic_fetch_add(&s->inside, 1);\n", ""), ("list.c", "    atomic_fetch_sub(&s->inside, 1);\n", "")]),
    "takes-any-game": ("refuse", "another game is refused", "nobody looks whether it is the game the recorder looked at", [
        ("session.blood", "    if hashed(module_path(0)?)? != session.start.exe {", "    if false && hashed(module_path(0)?)? != session.start.exe {")]),
    "takes-any-dll": ("refuse", "another DLL is refused", "nobody looks whether it is the DLL the recorder copied", [
        ("session.blood", "    if hashed(module_path(module)?)?.sha256 != session.start.collector_sha256 {", "    if false && hashed(module_path(module)?)?.sha256 != session.start.collector_sha256 {")]),
}


PATIENCE = {"leaves-them-standing": 40}


def place(folder, file):
    """Where a file of the core lies in a build's sources: C in the DLL's own package, Blood in the collector's."""
    if file == "list.c":
        return folder / "pkg" / "collector" / "native" / file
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
