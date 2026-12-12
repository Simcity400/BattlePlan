# 0208. Capture gate and schedules

When the collector's captures run: the gate that holds writers during a read, hook timing, and the publication schedules of country and state tables.

## Hook diagnostics separate collector timing from the native original

### Capture gate

The collector needs a settled simulation state while it reads. Game writers arrive through the command batch and the hooked writers it reaches. A writer arriving during a capture waits unless it is a collector reader or every reader of that writer's fields uses an observation from capture start. A family can revoke that exemption at a particular entrance and wait through the same path, including the same diagnostics. Waiting gives the capture a hurry signal, and a waiting thread retains the collector until it exits. The waiter increments the count before testing state. The capture clears state before testing the count, so sequentially consistent ordering makes either the waiter see the completed capture or the capture see the waiter. A bounded wait also rechecks for a missed wake.

Wait counters are cumulative from attach. Slots distinguish their families, with later callers sharing the final slot. Tests isolate the writer family, exemption and thread marker from other tests using the process-wide gate.

`end` passes the address of the process-lifetime, aligned `u32` in `STATE` to `WakeByAddressAll`. `wait_out` passes the same address to `WaitOnAddress`, with a local `u32` comparison value that stays live throughout the call and a comparison size of `size_of::<u32>()`. The timeout bounds a missed wake.

### Timing and status

Each installed hook family owns a timing identity and a gate slot. Keep hourly boundaries separate from the between-tick detours that happen within the native hourly call. Ordinary detours time their originals separately. Interior taps have no original call inside the span. When assembly or C++ owns the native call, time the entry and return halves and omit the interval between them. A mixed family can have both original calls and pre-observers. The return half does not add a callback count.

Thread ownership keeps the slot single-writer and cache-aligned. Calls beyond the owned slots use atomic increments in a shared slot. The first and every selected later call are sampled per thread and family. Time every hourly boundary because it runs once per game hour. Sampled timing reads occur after the instructions they close. Keep the span on its owning thread and keep its `Hook` allocation phase until it drops. Code outside the timing span can take that phase by itself. Separate diagnostic call counters share thread ownership, and concurrent status reads can include different observation times. Their diagnostic counts cannot certify acquisition.

At startup, the production timing path estimates overhead using the fastest empty span and the fastest span with an empty timed original. Both values are published together. Each sampled call caps the estimate at its observed detour. Status scales each slot by its own calls per sample, then sums slots. The timer adjustment is approximate and may subtract some collector work, so keep raw figures and label the adjusted values `approximate_*`. Calibration uses TSC and QPC with a minimum interval to bound read skew. The first origin wins and is established before the hooks can run.

`Family` aggregates related entry points into metrics, including advice and character roles, diplomacy, script flags and variables, construction and production, military transport and members, doctrine and world operands, and naval and land events. A family with its own status reuses that key. Preserve separate identities for political-power taps, event-feed provenance, and `CommandBatch` so their counts remain attributable.

Borrowed status construction allocates no heap storage. JSON formatting streams without building an intermediate string. A reused buffer keeps a sticky allocation failure out of serde's boxed I/O-error path. In `LossyBytes::fmt`, `from_utf8_unchecked` receives only the prefix ending at `Utf8Error::valid_up_to()`, which the preceding `from_utf8` checked.

The consuming packages exercise the shared collector test helpers. In their harness, allocation denial wraps the prepared-buffer child interval and keeps its own independent count per test thread. Process setup, thread creation, paths and recovery stay outside this interval. Per-call timing takes the median after a warmup. `reserve_test_stack` sets `RUST_MIN_STACK` only from a test executable CRT initializer before `main`, while the calling thread is the only thread that can access the process environment.

[Capture gate](../../crates/collector-timing/src/capture_gate.rs) · [Hook timing](../../crates/collector-timing/src/hook_timing.rs) · [Status formatting](../../crates/collector-status/src/status.rs) · [Test allocator](../../crates/collector-test-support/src/lib.rs)

## Country and state capture follow their own publication schedules

### Slow tables

The collector host dispatches and assembles the Slow job. Factories read each canonical country's stored military, naval and civilian factory groups and civilian consumers hourly. Tactic unlocks are read whole every hour so the viewer can join a fresh list to its chosen perspective without duplicating the list in combat rows. Tactic registry and country pointer scratch stay private to capture. Published unlock spans belong to complete rows, and capacity demand includes rows that could not fit, even if a later read or conversion fails.

Faction theatres provide political-map pins, and the same hourly faction census supplies occupied faction advisor slots and token bytes. An absent commander is a valid observation. A job failure withholds both tables for the hour. The logistics snapshot reads the stored archetype surplus or deficit and counted stock on the first daily slot following the update. State building capacity and factory energy operands follow their daily slot, with group-specific refusals preserved. Modifier definitions are static between loader registrations. Full hours and a changed definition table pointer or count require a fresh read, with a failure surfaced for that scheduled read. The game thread supplies the current header-change flag before each dispatch. Advisory capacities grow with observed native demand and carry no row values.

### Doctrine changes

The current doctrine census seeds its baseline. Prepared receiver marks select terminal reads on the Slow worker, and parent membership is reconciled before child marks are consumed, so a retired child is no longer dereferenced. Grant occurrence snapshots retain expiry anchors. Expiry before a new grant is settled first, and later expiry counts then apply to the new row. Cost add and consumption notifications coalesce to terminal inventory after removal and compaction. The effective daily gain callback records the pre-store operand independently of the store mutex. The worker applies the last operand before later terminal refreshes, which can supersede it. Lost observation or conversion failure schedules a new baseline. The root uses the header authenticated by the tactic census. The shared projection is made on the first capture after a baseline. The spool recycles pending events and converts owned rows, and quiet hours share allocations.

The host registers `observe` with a pointer to a live `Mutex<Store>`. The callback can dereference that pointer, so the host retains the mutex from registration until all native callbacks have quiesced. `observe_cost_consumption` and `observe_gain` use the same registration lifetime and quiescence contract.

### Country stability and visibility

The Stability job is dispatched beside Slow. Stability inputs and modifier lines read the current slice, changed, new and unpublished countries, with a full read when the store cannot certify the result. The no-store inline path uses the slice. Tracked modifier keys are resolved once per definitions header, and a failed check keeps its original refusal. Writer marks use the native link-table bound for dynamic ids. The census can find new and unpublished countries without reading their stability. Capture accounts for unsuccessful speculative reads before propagating the serial failure. A country's failure before observation leaves that country's diagnostics without a contribution from previously used scratch.

Visibility provides the simulation DLC mask, active country and occupied-state modifiers, relation links, enemy lists and naval region access. The shared diplomacy walk creates both relation links and country wars, so its refusal applies to both. Other input failures stay independent. Naval region access and simulation feature switches are hourly. Quiet access can reuse a complete result while neither setter nor navy reset ran. A failed read leaves nothing to carry. Raw country visibility accumulators can carry under a matching epoch and census identity. Effective modifier definitions and eligibility still run in native country order for each hour. A lost certificate or changed census object takes a fresh observation, and an absent movement define or unit-order vector is reported as refused. Known empty links remain distinct from a failed arena.

### Supply trains

Supply train nodes, path vertices and inventory are read together for the same countries. The owner decision dated 2026-10-11 puts these decorative trains and panel operands on a daily slice, with immediate reads for new and unpublished countries and a complete read on full hours. A country census is the owner census. Part zero owns selection and the loaned fingerprint store. The one production part lets countries share route and endpoint observations. The typed fallback reads every country when it has no store. Returning an accepted failed request retains observed capacity demand for recycle and publishes no partial data.

Authenticated parent provinces can belong to another country, and a valid null province is recorded as stored. Other failed province checks refuse the node walk, with the last observation and hour copied together for diagnostics. Conversion checks that each access run exactly covers its value span, sorts by key, and refuses repeated engine ids. The spool merges complete rows for sampled owners into its held table by owner. Sliced rows never stand for the whole encoder baseline.

[Slow tables](../../crates/collector-slow-tables/src/lib.rs) · [Doctrine store](../../crates/collector-slow-tables/src/doctrines.rs) · [Stability](../../crates/collector-stability/src/country_stability.rs) · [Visibility](../../crates/collector-visibility/src/visibility.rs) · [Supply trains](../../crates/collector-supply-trains/src/supply_trains.rs)
