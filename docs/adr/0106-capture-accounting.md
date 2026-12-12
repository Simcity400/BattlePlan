# 0106. Capture accounting, timing and the terminal witness

How capture charges reads, time and memory to tables, how slow hours are diagnosed, and how the first terminal failure is frozen.

## Charge each read to one table scope
Each native read is charged to a thread-local table scope. The first withheld site leaves that table unavailable for the session under its name. Clock is the fallback scope; its readers report their own refusals. Shared country authentication belongs to Countries and the shared unit census to Divisions. Consumers of an acquired payload do not charge its reads again. A job's capture guard encloses its panic boundary, so table guards unwind first and the caller's attribution is restored. A job's counts merge explicitly, once; the outer snapshot follows every source read and worker merge. Large count arrays use caller-provided storage, not the capture stack.

[Read accounting](../../crates/collector-memory/src/read_accounting.rs)

## Attribute concurrent work to the tables it supplies
Measure entry through dispatch separately from setup, the parallel region, and residual completion through enqueue. Observe the free-frame count before a capture takes or builds a frame, and count frame-growth wall only when it had to build one. A clockless frame assigns all body work to residual. Parallel markers, the longest join, the longest wait for a dependency and the longest dependency handler diagnose different causes of a slow hour. With no free frame, record each stage's holder count and maximum age and the spool step last started. Page operations and private-heap lock visits are broken out for the hold path's capture and acquisition workers only. Native-tick counters come from the original function's brackets, include ticks without a capture frame and exclude work outside that function.

Worker time overlaps, so add it to the supplying table's slot, not to the capture's elapsed wall. When one pass supplies several tables, charge only the anchor: divisions upgrade charges groups, strategic-air census charges statistics, session manager header charges world, construction queue charges building, occupation preview charges settings, supply traversal charges hubs, resource dictionary charges definitions, bases census charges bases, weather manager header charges regions. Production uses conveyors and licences for their shared paths. Each player table keeps its own timing. Map and order costs are added after their shared map-tick copy, and the StateResistance supplying-read witness is kept even when it rounds below clock resolution. Shared-walk measurements are charged to the leading table once.

A skipped table exports no walk time. CountryIntel is the exception: its loan can delay a scheduled walk, and that later walk is a real read whose measured cost the oracle uses to find the hour of observation. A delayed table that never ran has no cost.

Measure a frame whole under exclusive ownership and replace its previous total, so moving, reset or grown buffers cannot drift the sum. Core storage excludes map and extended allocations measured separately. Include actual executor reservations and optional help histories, count shared homes once at their high-water mark, and add separate held histories once. A forced full read publishes its cost and cause with the frame.

[Hourly metrics](../../crates/collector-capture/src/sampling.rs)

## Keep callback and spool timing separate
The callback histogram counts every recorded callback, including forced snapshots. For game-thread holds of at least 16 ms including entry time, status counts every occurrence and retains the first and slowest examples with their most expensive tables and phases. Variants drain statistics aggregate wall time and counts of designs read, unchanged designs, walked entries and source notes.

The spool records its own work above 100 ms; inter-frame work (sizing, flush, status) has no hour. QPC deltas name the most expensive steps on the spool and its helpers. The optional cycle sample separates CPU work from blocked wall time; a failed cycle lookup leaves it absent. The conversion breakdown exists only for a frame.

Spool phases wait out the game's hourly tick before starting, except the idle wait and phases explicitly admitted inside the tick. Gate wait has its own timing slot so it stays visible without inflating an operation's wall time.

[Slow-hours status](../../crates/collector-spool/src/slow_hours.rs) · [Phase accounting](../../crates/collector-workers/src/spool_phases.rs)

## Shared sizing and timing contracts for extended families
The host owns composition. Extended capture families share outcome, sizing, hourly-boundary and timing primitives without importing host jobs. The frame pool's steady count applies once the spool catches up; a backlog takes more frames and returns storage as it drains. The thread-local marker covers the native hourly tick after capture. A terminal capture failure invalidates scheduled reads and leaves carried samples intact. Raid status separates a path read that overlapped a writer from a row refused for an unproven leader owner.

Sizing an absent or empty world leaves its hint pending. The air family also waits for a manager whose country slots cover the country census, because slots are populated after the country roots. Timing distributions keep every sample for exact nearest-rank percentiles (small samples may share a rank) and cache the result until the next sample. Capture-cost fixtures use a synthetic busy world whose immutable bytes serve both a counted owned path and the guarded-copy timing path, so per-table demand stays independent of timing.

[Demand hints](../../crates/collector-extended-support/src/demand.rs) · [Timing distributions](../../crates/collector-extended-support/src/distribution.rs) · [Benchmark world](../../crates/collector-extended-support/src/bench_world.rs) · [Capture outcomes](../../crates/collector-extended-support/src/outcomes.rs)

## Freeze the first terminal witness without locks
The host installs the allocation callback, which claims the terminal witness once, completes it without allocating and then wakes the frame waiter. Bootstrap prepares the output file, contexts and diagnostic storage before worker admission. Queue changes prepare capacity before publishing under the queue lock. The terminal callback cannot take that lock, because allocation can fail reentrantly during a queue update; it freezes outstanding ranges before reading the committed watermark and may recover a newer watermark than its range snapshot.

The spool writer advertises the old committed prefix before writing and keeps its attempted hour until its commit hook returns; bytes written before the hook prove no new committed hour. Only a known committed frame hour for the same campaign, branch and load trims the outstanding range. A later non-frame record keeps that context's last frame hour; a different context does not inherit it. Fault injection counts only allocations in the selected phases; a thread that never entered a phase reports Unphased and spends no injection ordinal.

Soundness: `read_accounting::Capture::new` writes every field of `previous` before setting `open`, and `Capture::restore` checks and clears `open` before taking the initialized reference. In `terminal`, `borrow_context` keeps an initialized, immutable caller-owned context for the guard's lifetime, and `failure` reads `TERMINAL.record` only after the acquire check sees completed publication, after which the record is immutable. The test fault injector calls the stored observer in `injection::should_fail`; `observe_counted` provides the typed `fn()` pointer, and a null observer is never called. The capture-cost fixture keeps its bytes owned and alive for each read through the `LiveMemory` handle from `World::live`.

[Read accounting](../../crates/collector-memory/src/read_accounting.rs) · [Terminal witness](../../crates/collector-memory/src/terminal.rs)
