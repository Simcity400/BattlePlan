"""The controls: each breaks one mechanism of the core on purpose, and names the check that must then fail. `run.py controls`
builds and runs them."""

CONTROLS = {
    "no-gate": ("parked", "the game's thread and another one wait at the gate", "writers don't wait at the gate", [
        ("native/shells.c", "while (depth == 0 && atomic_load_explicit(&core_gate, memory_order_acquire)) {", "while (0) {")]),
    "no-look-at-writers": ("play", "no value is torn", "a capture doesn't wait for writers under way", [
        ("native/gate.c", "if (t != held && atomic_load(&t->inside)) return 1;", "if (t != held && !t) return 1;")]),
    "reads-halfway": ("within", "the half-done change was not read", "a capture reads in the middle of its own thread's writer", [
        ("native/gate.c", "atomic_load(&held->inside) & HALFWAY) return 0;", "atomic_load(&held->inside) & 0) return 0;")]),
    "no-marks": ("play", "no value is older than its hour", "changed rows are not marked", [
        ("native/marks.c", "    if (row < 0 ||", "    if (row != EVERY_ROW) return;\n    if (row < 0 ||")]),
    "unnamed-is-nothing": ("unnamed", "neither change is missing", "a row that no callback names counts as unchanged", [
        ("native/shells.c", "        core_mark(rules->marks, call->row);\n    }\n", "        if (call->row != EVERY_ROW) core_mark(rules->marks, call->row);\n    }\n")]),
    "remembers-lost-frames": ("frame-memory", "the next frame has what the lost one held", "the values of a frame that found no memory count as told", [
        ("capture/reader.blood", "    if !collector.core.stage(encode_frame(frame)) { return false }\n", "    let ready = collector.core.stage(encode_frame(frame))\n"),
        ("capture/reader.blood", "names.drop_front(frame.names.len()) }\n    true\n}\n", "names.drop_front(frame.names.len()) }\n    ready\n}\n")]),
    "takes-too-early": ("double-hour", "no hour is recorded twice", "the hour is taken when it is asked for, before the writers are out", [
        ("native/gate.c", "wanted = closing && may_read() && waits() && !atomic_load(&telling);", "wanted = closing && may_read() && (waits == hour_waits ? atomic_exchange(&core_hour_waits, 0) : waits());"),
        ("native/gate.c", "        atomic_fetch_add(&refused, 1);\n", "        atomic_fetch_add(&refused, 1);\n        atomic_store(&core_hour_waits, 1);\n"),
        ("native/ledger.c", "u32 hour = atomic_exchange(&core_hour_waits, 0), loaded = !hour && world != captured_world;", "u32 hour = hours.ended != 0, loaded = !hour && world != captured_world;")]),
    "forgets-running-hours": ("inside-update", "that hour is counted, and lost", "an hour still under way at the end isn't counted", [
        ("native/ledger.c", "    hours.ended += hours.running;\n", "")]),
    "leaves-ended-threads": ("exit-inside", "no value is torn", "a thread that ends in the middle of a writer goes unnoticed", [
        ("native/threads.c", "    if (atomic_load(&t->inside)) core_stop(ESCAPED, \"a hooked call\", \"its thread ended in the middle of it\");\n", "")]),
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
        ("native/ledger.c", "hours.written += hours_in_hand; hours.queued -= hours_in_hand; hours_in_hand = 0; }\n", "}\n"),
        ("native/ledger.c", "        hours.queued -= hours_in_hand;\n", "        hours.queued -= hours_in_hand;\n        hours.written += broken ? 0 : hours_in_hand;\n")]),
    "forgets-the-reason": ("blocked", "the error is reported", "why a write failed is written over", [
        ("native/ledger.c", "    else if (!*words) core_join(", "    else core_join(")]),
    "leaves-gate-shut": ("quit-reading", "a late call finds the gate open", "the gate stays shut when the process ends", [
        ("native/dll.c", "if (process_exit) core_gate_ends(); else core_threads_end();", "if (!process_exit) core_threads_end();")]),
    "trap-keeps-certificate": ("stale-trap", "no frame has the old value", "a trap goes unnoticed, and the row that it left unnamed counts as unchanged", [
        ("native/shells.c", "        core_mark(rules->marks, call->row);\n    }\n", "        if (call->row != EVERY_ROW) core_mark(rules->marks, call->row);\n    }\n"),
        ("native/core.h", "    if (!answer && !atomic_load_explicit(&core_gone, memory_order_relaxed)) core_trapped(what);\n", "    (void)what;\n")]),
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
        ("native/ledger.c", "void core_event(Event *event) {\n    AcquireSRWLockExclusive(&lock);", "void core_event(Event *event) {\n    if (!TryAcquireSRWLockExclusive(&lock)) return;")]),
    "trap-ignored": ("trap-after trap-read trap-locked-read trap-write trap-runtime", "the trap stops the recording", "nobody asks whether Blood trapped", [
        ("native/core.h", "    if (!answer && !atomic_load_explicit(&core_gone, memory_order_relaxed)) core_trapped(what);\n", "    (void)what;\n")]),
    "trusts-the-order": ("overrun", "is lost, not mistaken for the next", "an unread hour is read without asking whether it is still that hour", [
        ("capture/reader.blood", "    if capture.loaded == 0 && hour.to_i64() != capture.hour { fail collector.core.Unreadable {} }\n", "")]),
    "loses-the-loss": ("unreadable", "each of", "an hour that couldn't be read counts as read", [
        ("native/ledger.c", "    if (!nothing) core_mark_everything();\n", "    if (!nothing) { core_mark_everything(); hours.settled = hours.ended; hours.written++; }\n")]),
    "numbers-from-zero": ("play", "event numbers go up by one from", "a session starts its numbers at zero", [
        ("native/ledger.c", "{ next_number = number; world =", "{ (void)number; world =")]),
    "keeps-depth": ("throw-3", "the thread is in no hook any more", "an exception leaves the batch depth raised, as today", [
        ("native/shells.c", "    if (call->counted) core_hour_ends(call->row);\n    if (rules->duty & WRITES) writer_leaves(call->thread, call->depth);\n    bump(", "    if (call->counted) core_hour_ends(call->row);\n    bump(")]),
    "keeps-ticking": ("throw-3", "the recorder may work again", "an exception leaves the hour under way", [
        ("native/shells.c", "    if (call->counted) core_hour_ends(call->row);\n    if (rules->duty & WRITES) writer_leaves(call->thread, call->depth);\n    bump(", "    if (rules->duty & WRITES) writer_leaves(call->thread, call->depth);\n    bump(")]),
    "raises-the-game": ("held", "its thread keeps its own priority", "the game's thread is raised while it reads, as in Rust", [
        ("native/gate.c", "    u32 phase = core_phase, closing = atomic_load(&core_gate);\n", "    u32 phase = core_phase, closing = atomic_load(&core_gate);\n    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);\n")]),
    "lowers-on-escape": ("passing", "the DLL stays while Windows unwinds", "the in-flight count goes down when an exception passes", [
        ("native/shells.c", "    bump(&call->thread->escaped[rules->family]);\n", "    bump(&call->thread->left[rules->family]);\n")]),
    "counts-behind-gate": ("parked", "the DLL stays as long as one thread is still at the gate", "a thread at the gate isn't counted, as today", [
        ("native/shells.c", "    if (rules->duty & WRITES) writer_enters(call->thread, call->depth, rules->duty, rules->family);\n", "    atomic_fetch_sub(&call->thread->entered[rules->family], 1);\n    if (rules->duty & WRITES) writer_enters(call->thread, call->depth, rules->duty, rules->family);\n    atomic_fetch_add(&call->thread->entered[rules->family], 1);\n"),
        ("native/threads.c", "if (atomic_load(&arriving) || core_waiting()) return 1;", "if (atomic_load(&arriving)) return 1;")]),
    "no-look-at-code": ("standing", "the DLL stays as long as a thread stands in it", "nobody looks where the threads stand", [
        ("hook/publication.blood", "    for t in threads { if is_in(ours, t.ip) { return .Busy } }\n", "    let _ = ours.len() + threads.len()\n")]),
    "no-last-look": ("lingering", "done, but it stays", "nobody looks for threads that began in the DLL", [
        ("quiet.blood", "    while is_anyone_from(image) {", "    while false && is_anyone_from(image) {")]),
    "windows-keeps-callbacks": ("ending", "crash", "Blood's thread-end callbacks are registered with Windows, as Blood does", [
        ("native/threads.c", '__asm__("FlsAlloc")', '__asm__("core_unused_alloc")'),
        ("native/threads.c", '__asm__("FlsGetValue")', '__asm__("core_unused_get")'),
        ("native/threads.c", '__asm__("FlsSetValue")', '__asm__("core_unused_set")')]),
    "keeps-heap": ("repeat", "no memory is left", "the DLL's heap outlives it", [
        ("native/heap.c", "        HeapDestroy(heap);\n", "")]),
    "keeps-handle": ("repeat", "no handle is left", "the reader's handle is never closed", [
        ("native/gate.c", "void core_reader_close(void) { if (reader) CloseHandle(reader); }", "void core_reader_close(void) {}")]),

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
        ("native/ledger.c", "loaded = !hour && world != captured_world;", "loaded = !hour;")]),
    "looks-and-goes-on": ("look-only", "asked only to look, it leaves by itself", "a look at the sites doesn't end the attach", [
        ("rehearsal.blood", 'if fault.phase == "look" { look_on(fault.ordinal)? }', 'if fault.phase == "look" { return }')]),
    "goes-on-after-a-trap": ("trap-hour", "the 50th ends the recording", "a trap in the callback of an hour is taken for an hour that can't be told", [
        ("boundary.blood", "    rehearse(.Hour)\n", "    if Rehearsal.reach(.Hour) != 0 { return true }\n")]),
    "forgets-the-tail": ("straggler-tail", "its half-done change was never read", "only the hooked function is searched for, not those that it ends in", [
        ("functions.blood", "    while next < known.len() {", "    while false && next < known.len() {")]),
    "keeps-the-unread-hour": ("load", "no frame gives a new world out as the hour that was lost", "an unread hour outlives its world", [
        ("native/ledger.c", "    hours.lost_to_load += atomic_exchange(&core_hour_waits, 0);\n", "")]),
    "carries-into-the-next-world": ("load-unseen", "has all its values and none of the world before it", "marks and the reader's tables outlive their world", [
        ("native/ledger.c", "atomic_exchange(&core_hour_waits, 0);\n    ReleaseSRWLockExclusive(&lock);\n    core_mark_everything();\n", "atomic_exchange(&core_hour_waits, 0);\n    ReleaseSRWLockExclusive(&lock);\n"),
        ("runtime.blood", "        collector.capture.forget()\n", "")]),
    "loads-through-the-gate": ("load-while-reading", "the load waits until the old world is read", "a hook that sees a load doesn't wait at the gate", [
        ("native/core.h", "    VOIDS = WRITES | 16", "    VOIDS = 16 ")]),
    "counts-loads-as-hours": ("load", "each of", "a world before its first update counts as an hour", [
        ("native/ledger.c", "    frame->hours = !capture->loaded;\n", "    frame->hours = 1;\n")]),
    "misses-the-loaded-world": ("load", "frames show a world before its first update", "a loaded world is first read when its first hour is over", [
        ("native/gate.c", "    read_in_time(core_world_unread);\n", "")]),
    "forgets-the-events-world": ("load", "each event says in which world it happened", "an event doesn't say where it belongs", [
        ("native/ledger.c", "    event->world = world;\n", "    event->world = 0;\n")]),
    "wants-the-beginning": ("kinds", "each of", "a hook whose function is known only by the one call of it stays out", [
        ("hook/hook.blood", "    if code[0] != 0xe8 || kind == .PushFrame { return .None }\n", "    if code[0] != 0xe8 || kind != .PushFrame { return .None }\n")]),
    "never-rests": ("cores", "the crew that helped to read it rests", "the readers' crew stays as wide as beside the game while an hour is told", [
        ("native/gate.c", "static void slow_down(void) {\n    core_readers_rest();\n", "static void slow_down(void) {\n    core_readers_beside(atomic_load(&game_runs_on));\n")]),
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
    "keeps-the-reader-fast": ("tell-writes", "the reader goes before nobody", "the reader tells a step above the game", [
        ("native/gate.c", "    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);\n", "")]),
    "lowers-the-reader": ("still-reading", "behind the closed gate the reader is no slower than the game", "the reader runs below normal, as in Rust", [
        ("native/gate.c", "{ SetThreadPriority(reader, THREAD_PRIORITY_ABOVE_NORMAL); }", "{ SetThreadPriority(reader, THREAD_PRIORITY_BELOW_NORMAL); }")]),
    "trusts-one-reading": ("still-classes", "a priority that reads wrong for a moment costs nobody the reader", "the reader has to read as raised at the first look", [
        ("native/gate.c", "    return GetThreadPriority(reader) != THREAD_PRIORITY_NORMAL;\n", "    return GetThreadPriority(reader) == THREAD_PRIORITY_ABOVE_NORMAL;\n")]),
    "gives-writers-no-time": ("slow-writer", "a writer that is under way gets the time it needs", "a capture beside the game gives up after two milliseconds, whether it keeps anybody waiting or not", [
        ("native/gate.c", "hinders_since = placement == HELD ? begun : 0;", "hinders_since = placement == HELD || begun ? begun : 0;")]),
    "waits-for-ever": ("slow-writer", "somebody comes to the gate, and the capture gives up", "a capture waits for a writer although it keeps somebody waiting", [
        ("native/gate.c", "        if (hinders_since && at - hinders_since > patience) return 0;\n", "        if (hinders_since && placement == HELD && at - hinders_since > patience) return 0;\n")]),
    "reads-beside-at-any-price": ("still-reading-limited", "the game's own thread reads", "a reader that can't be raised reads beside the game", [
        ("native/gate.c", "    if (can_be_raised()) return 1;\n", "    if (can_be_raised() || reader) return 1;\n")]),
    "counts-no-exceptions": ("exceptions", "the status counts the game's own exceptions", "nobody watches for exceptions", [
        ("native/exceptions.c", "    handler = AddVectoredExceptionHandler(1, (PVECTORED_EXCEPTION_HANDLER)(void *)pages);\n", "    (void)handler;\n")]),
    "parks-the-game": ("trap-nested", "the game's own thread plays on", "a trap that Blood has no way out of stops its thread for good", [
        ("native/guard.c", "    if (core_anchor) core_give_up(&core_anchor);\n", "    (void)core_give_up;\n")]),
    "tells-no-witness": ("files", "the witness tells of a failure", "nobody writes the failure witness", [
        ("native/files.c", "    if (!file || atomic_exchange(&witnessed, 1)) return;\n", "    if (file || atomic_exchange(&witnessed, 1)) return;\n")]),
    "loses-a-step": ("files", "the steps the recorder looks for are there", "a step is missing in `progress`", [
        ("native/dll.c", "    core_step(\"ready\", NULL, -1);\n", "")]),
    "ignores-the-refusal": ("not-continued", "it leaves by itself", "a campaign that can't be continued doesn't end the recording", [
        ("native/dll.c", "u32 core_is_called_off(void) { return atomic_load(&called_off); }", "u32 core_is_called_off(void) { return atomic_load(&called_off) == 9; }")]),
    "takes-damage-for-a-cut": ("damaged-length", "a damaged length is not taken for the end", "a length that can't be right is taken for a record that was cut off", [
        ("records.blood", "    if std.bytes.load_u32_le(bytes, at + 4) != ~len {", "    if false && std.bytes.load_u32_le(bytes, at + 4) != ~len {")]),
    "asks-for-the-world-first": ("double-world", "no hour is recorded twice", "whoever asked for a world gets a world, though an hour has ended since", [
        ("native/ledger.c", "u32 hour = atomic_exchange(&core_hour_waits, 0), loaded = !hour && world != captured_world;", "u32 loaded = world != captured_world, hour = loaded ? 0 : atomic_exchange(&core_hour_waits, 0);")]),
    "never-asks-again": ("blind", "the next batch return reads it, though nobody plays on", "a world that couldn't be read is never asked for again", [
        ("native/ledger.c", "        atomic_store(&core_world_waits, hours.open);\n", "")]),
    "hides-an-unread-world": ("blind", "the recording says that a world is missing", "a world that nobody could read isn't counted", [
        ("native/ledger.c", "    worlds_unread += refused_world != 0;\n", "")]),
    "praises-an-empty-recording": ("blind", "the error is reported", "a recording without a frame, whose world couldn't be read, ends well", [
        ("native/dll.c", "    if (account.worlds_unread && !account.frames) core_stop(", "    if (account.worlds_unread && !account.frames && account.lost) core_stop(")]),
    "drops-events-with-the-frame": ("first-frame", "the next one has all that happened until then", "the events of a frame that found no memory go with it", [
        ("native/ledger.c", "    core_free(frame);\n    if (!nothing) core_mark_everything();\n", "    core_free(frame);\n    if (!told) drop_events(events_handed);\n    if (!nothing) core_mark_everything();\n")]),
    "leaves-the-hour-under-way": ("last-hour", "the hour that was under way is recorded", "calling off doesn't wait for a running update", [
        ("native/ledger.c", "    u32 unread = hours.running || atomic_load(&core_hour_waits);\n", "    u32 unread = atomic_load(&core_hour_waits);\n")]),
    "counts-the-backlog-as-lost": ("backlog", "hours that wait for it aren't lost", "an hour that isn't written yet counts as lost", [
        ("native/ledger.c", "    u64 pending = hours.open ? ", "    u64 pending = hours.open > 1 ? ")]),
    "lowers-before-it-opens": ("opens-first", "the gate was open before it gave its priority up", "the reader gives its priority up behind the closed gate", [
        ("native/gate.c", "    open_gate(closing);\n    if (is_reader) slow_down();\n", "    if (is_reader) slow_down();\n    open_gate(closing);\n")]),
    "raises-whoever-shuts-it": ("still-closing", "nobody changes the priority of the thread that plays the hours", "the game's thread raises itself to shut the gate", [
        ("native/gate.c", "    u32 closing = close_gate();\n    int wanted = closing && may_read() && waits() && !atomic_load(&telling);\n    if (wanted) reads(); else open_gate(closing);\n", "    int own = GetThreadPriority(GetCurrentThread());\n    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);\n    u32 closing = close_gate();\n    int wanted = closing && may_read() && waits() && !atomic_load(&telling);\n    if (wanted) reads(); else open_gate(closing);\n    SetThreadPriority(GetCurrentThread(), own);\n")]),
    "sleeps-among-the-others": ("still-closing", "already when it is woken", "the reader sleeps at the game's own priority", [
        ("native/gate.c", "        raise_reader();\n        has_told();\n", "        has_told();\n")]),
    "leaves-it-to-the-first": ("still-lost", "whoever comes to the gate wakes it", "only the one who shut the gate wakes the reader", [
        ("native/gate.c", "    if (atomic_load(&asked_for) == closing) wake_reader();\n", "")]),
    "waits-by-address": ("still-steps", "the others go on when the gate opens", "the gate waits by address, as it did", [
        ("native/gate.c", "    WaitForSingleObject(opens(closing), INFINITE);\n", "    WaitOnAddress(&core_gate, &closing, sizeof closing, INFINITE);\n"),
        ("native/gate.c", " SetEvent(opens(number));", " (void)number, WakeByAddressAll(&core_gate);")]),
    "forgets-who-waits": ("still-hurried", "takes it again", "a reader gives its priority up although an update waits for what it tells", [
        ("native/gate.c", "    if (atomic_load(&kept_waiting)) hurry_reader();\n", "")]),
    "looks-again-and-again": ("still-batches", "gets out of its batch all the same", "a thread that may be in a batch is looked at every millisecond, whether it had a turn or not", [
        ("unseen.blood", "if Core.has_run_since(thread, had_run) != 0 {", "if Core.has_run_since(thread, had_run) < 2 {"),
        ("unseen.blood", "priv const LONGEST_WAIT_MS: i64 = 64", "priv const LONGEST_WAIT_MS: i64 = 1")]),
    "takes-one-gate-for-another": ("tell-stop", "stays shut when the hour is told", "every closing of the gate looks like the one before", [
        ("native/gate.c", "atomic_fetch_add(&closings, 2) | 1", "atomic_fetch_add(&closings, 0) | 1")]),
    "keeps-the-gate-shut": ("still-late-out", "goes on with the rest of the game", "a stop that is let go keeps the gate shut until its own thread is back", [
        ("native/stand.c", "    hooks_goes_on();\n", "")]),
    "opens-another-gate": ("still-late-out", "keeps its gate shut", "the end of a stop opens the gate, whoever has shut it", [
        ("native/gate.c", "{ open_gate(atomic_exchange(&for_a_stop, 0)); }", "{ atomic_store(&for_a_stop, 0); open_gate(atomic_load(&core_gate)); }")]),
    "counts-from-the-first-try": ("still-late-then-busy still-late-then-busy-out still-late-then-inside", "after the threads didn't stop in time for six seconds", "the five seconds for somebody in the way begin with the first try, though nobody could see him yet", [
        ("hookup.blood", "    if p.seen is .None { p.seen = .Some(now) }\n", "    if p.seen is .None { p.seen = .Some(p.since) }\n")]),
    "counts-out-early": ("still-inside", "the DLL stays as long as a call is in its last steps", "a call counts as out before our part behind it", [
        ("native/shells.c", "        after(&call, rules); \\\n        count_out(&call, FAMILY_##family); \\\n", "        count_out(&call, FAMILY_##family); \\\n        after(&call, rules); \\\n")]),
    "leaves-the-counter-asked": ("exceptions", "is still asked", "the exception counter stays registered with Windows", [
        ("native/exceptions.c", "    if (handler) RemoveVectoredExceptionHandler(handler);\n", "")]),
    "leaves-them-standing": ("trap-standing", "crash", "nobody starts the game's threads again after a trap while they stand still", [
        ("native/stand.c", "        while (ResumeThread(thread) == (DWORD)-1 && WaitForSingleObject(thread, 0) != WAIT_OBJECT_0) {}\n", "")]),
    "looks-again-after-a-trap": ("trap-look", "it stays loaded and says why", "a look around that trapped is tried again until it doesn't", [
        ("quiet.blood", "            if seen == .Trapped { return", "            if false && seen == .Trapped { return")]),
    "frees-at-once": ("undone", "crash", "the code of hooks that stood in the game for a moment is freed at once", [
        ("hookup.blood", "    take_back(mut hooks, out, mut crowd)?\n", "    take_back(mut hooks, out, mut crowd)?\n    for family in out {\n        let (first, end) = lines_of(family)?\n        for i in first..end { let _ = hooks[i].remove() }\n        Core.family_stands(family, 0)\n    }\n")]),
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
        ("native/files.c", "__declspec(thread) i64 core_attempted_hour = NO_HOUR;", "i64 core_attempted_hour = NO_HOUR;"),
        ("native/ledger.c", "        core_attempted_hour = NO_HOUR;\n", ""),
        ("native/gate.c", "        core_attempted_hour = NO_HOUR;\n", "")]),
    "trusts-the-flush": ("cold-unfelt", "nobody whose stores still waited for memory was overlooked", "a flush that does nothing is taken for one that works", [
        ("native/gate.c", "        is_felt = times == FLUSHES;\n", "        is_felt = 1 + 0 * times;\n")]),
    "writers-dont-fence": ("cold-unfelt", "nobody whose stores still waited for memory was overlooked", "a writer finishes his stores only when he comes back from the gate", [
        ("native/shells.c", "    if (depth == 0 && atomic_load_explicit(&core_fences, memory_order_relaxed)) atomic", "    if (depth == 0 && inside == 0 && atomic_load_explicit(&core_fences, memory_order_relaxed)) atomic")]),
    "fences-too-late": ("cold-unfelt", "nobody whose stores still waited for memory was overlooked", "a writer looks at the gate first and finishes his stores then", [
        ("native/shells.c", "    tell_inside(t, depth, deeper);\n    while (depth == 0 && atomic_load_explicit(&core_gate, memory_order_acquire)) {", "    u32 shut = depth == 0 && atomic_load_explicit(&core_gate, memory_order_acquire);\n    atomic_signal_fence(memory_order_seq_cst);\n    tell_inside(t, depth, deeper);\n    for (; shut; shut = atomic_load_explicit(&core_gate, memory_order_acquire)) {")]),
    "takes-the-answer-the-wrong-way": ("cold-unfelt", "the collector has found that out", "a flush that is felt is taken for one that isn't, and the other way round", [
        ("native/gate.c", "    if (flush_is_felt()) atomic_store(&core_fences, 0);\n", "    if (!flush_is_felt()) atomic_store(&core_fences, 0);\n")]),
    "says-nothing-of-the-fence": ("cold-unfelt", "the collector has found that out", "the status says always that no writer finishes his own stores", [
        ("status.blood", "writers_fence: gate.fences != 0\n", "writers_fence: gate.fences > 1\n")]),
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
        ("native/shells.c", "        core_wait_at_gate();\n        tell_inside(t, depth, deeper);\n", "        core_wait_at_gate();\n        tell_inside(t, 1, deeper);\n")]),
    "stops-only-for-two-ticks": ("still-untold", "all hooks are placed", "where nobody tells who sleeps a stop gets no more time than elsewhere", [
        ("native/stand.c", "atomic_load(&untold) && 2 * needed > usual ? 2 * needed : usual;", "usual;")]),
    "names-no-hour": ("witness-reading", "the witness names the hour that was being read", "the witness never names an hour", [
        ("native/files.c", "        if (!at && core_attempted_hour != NO_HOUR) {\n", "    if (core_attempted_hour == NO_HOUR - 1) {\n")]),
    "holds-the-game-until-told": ("tell-writes", "the gate is open", "the gate opens only when the hour is told", [
        ("native/gate.c", "    u32 closing = atomic_exchange(&reads_behind, 0);\n    if (!closing) return;\n", "    u32 closing = atomic_load(&reads_behind);\n    if (atomic_load(&core_gate) || !closing) return;\n")]),
    "a-load-takes-what-was-read": ("tell-load", "the hour that was read before the load is recorded", "an hour counts for the world that there is when it was told", [
        ("native/ledger.c", "same = here || atomic_load(&read_world) == capture->world;", "same = here;")]),
    "shuts-it-while-told": ("tell-next", "nobody waits", "the next hour shuts the gate although the reader is busy", [
        ("native/gate.c", "    if (!waits() || !may_read() || atomic_load(&telling)) return 0;\n", "    if (!waits() || !may_read()) return 0;\n"),
        ("native/gate.c", "wanted = closing && may_read() && waits() && !atomic_load(&telling);", "wanted = closing && may_read() && waits();")]),
    "waits-for-a-batch": ("tell-next", "though the game does nothing more", "an hour that ended meanwhile waits for the next batch", [
        ("native/gate.c", "        while (taken) taken = goes_on();\n", "        (void)taken, (void)goes_on;\n")]),
    "writes-over-an-hour": ("tell-next", "waits until the third is told", "an update begins although the hour before it can't be read yet", [
        ("native/gate.c", "    if (atomic_load(&telling)) {\n        atomic_fetch_add(&kept_waiting, 1);", "    if (atomic_load(&telling) == 9) {\n        atomic_fetch_add(&kept_waiting, 1);")]),
    "opens-whatever-is-shut": ("tell-stop", "stays shut when the hour is told", "a capture opens the gate at its end, whoever has shut it", [
        ("native/gate.c", "    core_phase = phase;\n    open_gate(closing);\n", "    core_phase = phase;\n    open_gate(atomic_load(&core_gate));\n")]),
    "leaves-before-it-is-told": ("tell-held", "the hour that was told then is recorded", "the way out doesn't wait for an hour that is still told", [
        ("native/gate.c", "atomic_load(&core_gate) || core_telling(); }", "atomic_load(&core_gate); }"),
        ("native/gate.c", "atomic_load(&core_gate) || core_telling(); Sleep(1)) {", "atomic_load(&core_gate); Sleep(1)) {")]),
    "takes-one-wait-for-another": ("still-call-then-inside", "has his own five seconds", "a call that was under way has used up the time of whoever is found behind it", [
        ("quiet.blood", "else { is_out_of(mut for_calls, false) }", "else { is_out_of(mut for_somebody, false) }")]),
    "knows-of-no-reading": ("images", "knows of it, and can wait", "a hook that doesn't wait at the gate hears nothing of a capture", [
        ("native/gate.c", "atomic_load(&core_own->inside) ? atomic_load(&reads_behind) : atomic_load(&core_gate); }", "atomic_load(&core_own->inside) ? atomic_load(&reads_behind) : 0; }")]),
    "wants-every-family": ("files", "a family that the recorder doesn't want stays out", "nobody asks the recorder which families it wants", [
        ("hookup.blood", " is .Some(why) {\n                keep_out(family, \"construction\", why,", " is .Some(why) && why == \"\" {\n                keep_out(family, \"construction\", why,")]),
    "takes-any-game": ("refuse", "another game is refused", "nobody looks whether it is the game the recorder looked at", [
        ("session.blood", "    if hashed(module_path(0)?)? != session.start.exe {", "    if false && hashed(module_path(0)?)? != session.start.exe {")]),
    "takes-any-dll": ("refuse", "another DLL is refused", "nobody looks whether it is the DLL the recorder copied", [
        ("session.blood", "    if hashed(module_path(module)?)?.sha256 != session.start.collector_sha256 {", "    if false && hashed(module_path(module)?)?.sha256 != session.start.collector_sha256 {")]),
}


PATIENCE = {"leaves-them-standing": 40}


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
