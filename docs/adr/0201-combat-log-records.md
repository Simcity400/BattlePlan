# 0201. Combat log records

Combat-history observation and recovery, and equipment-loss records kept through prune and publication retry.

## Resume combat history from an exact owned baseline after loss

The combat-history observer appends owned occurrences without waiting or following unrelated histories. It uses a prepared lane where possible and can grow from a fallible spill. Demand from a refused or spilled lane informs the next worker preparation. The single worker installs storage only at a drained, quiescent boundary. An unobserved event, refused or escaped native write requires a fresh quiet baseline, and hooks with a possible unwind path retain their executable storage.

The producer records group creation at the append site, keeping ordinary lookups free of observer work. The normal result route obtains the affected current month's metadata directly. Event sequence counters refuse before wrapping or reaching lane-reserved mark bits. Writer guards finish within the hook's phase, and reclaims wait for quiescence. The family publishes as a unit so partial observer installation cannot certify an interval.

`emit` tests handoff only after its native call has entered the active writer count. That count keeps the loaded lane alive until the append completes.

A complete owned baseline can publish even when its incremental cache refuses to grow. Recovery replaces partially drained state, and row counts are confirmed when an event batch is projected. Native addresses remain private to the reducer for the current baseline and session. Destruction removes their associations. The reducer returns typed identities and native ordinals. Reverse counts certify unchanged references, so validation visits changed slots and references only. Projection works from owned conversion data, and a prefix prune rekeys only its affected collection. Unchanged certified snapshots share their allocation with the encoder.

Observer rows take stable labels from the encoder's complete prior baseline and compare occurrence identity independently of values. The full combat and side scope the key. A table-wide high-water mark assigns new labels in occurrence order. Removing an earlier child leaves labels of surviving child families and parents stable. A genuine counter reset remains visible as a value change. Reusable scratch sorts small keys and row ordinals. Native indexes and handles keep their full widths.

[Event observer](../../crates/collector-combat-log/src/history_events.rs) · [Owner](../../crates/collector-combat-log/src/history_capture.rs) · [Reducer](../../crates/collector-combat-log/src/history_reducer.rs) · [Projection](../../crates/collector-combat-log/src/history_projection.rs) · [Row labels](../../crates/collector-combat-log/src/observer_projection.rs)

## Keep final combat-log records through prune and publication retry

CombatLogEquipment records the game's equipment-loss and recovery records by country, group, reason, month and variant. Most read at the country's slice. The sample at the last hour before the daily tick also selects groups whose logs are about to be pruned. A country receives a full read when it has no complete read in the session, the clock moved backwards or the retained month window no longer covers its previous read.

A group can disappear during the update after an hourly sample. Observing the prune entry captures each departing log's complete final values before the game's prune runs. The original call forwards its argument and result unchanged. The producer reserves a contiguous range in the installed log or takes an owned spill when a whole reservation cannot fit. The count walk reads demand without reading amount values. If the read exceeds its initial count, the complete row set is retried into a spill. A failed spill or an unobserved prune names the interval's loss. Producer-side storage grows from measured native demand. The hourly consumer drains spills and installed entries in reservation order, discarding only wrong-session or unfilled reservations.

The sample load signal ties the shared capture store and observed final rows to one branch. A changed signal or earlier sample resets the store. A final row selects its owner for publication. Its group identity stays unique after the live log disappears. A complete capture retains those finals for a day so a same-session full refresh or a publication refusal can offer them again. A failed Slow job, dropped frame, or unpublished table marks reads for invalidation without taking the store lock on the game thread. An unreadable viewing state stays unavailable on its hourly table. The original visited owner census is reserved before updating published read hours.

The Slow worker completes during the callback, so captures use one production store serially. Tests use separate thread-local stores. A test that opts into the shared synthetic prune log holds its test lock. A quiet detach releases retained native-observer storage explicitly because static owners do not drop on library unload. Published snapshots keep their independent shared lifetime.

`observe` receives the manager whose prune is about to run on this thread, so its guarded read sees that live object before deletion. `record` enters the active count before testing the handoff and loading the log. Its atomic reservation gives that writer exclusive row and signal indices. `Log::rows_mut` forms a slice only from the element pointers in that range because sibling writers own the remaining elements. Each reserved slot is marked, with no session signal for rows that failed or were never written. `Log` can therefore share storage across threads under its reservation protocol. Only the hourly `drain` and detach replace the installed log. Drain accepts a slot only after checking for writer quiescence and uses the row only when its mark provides the expected session.

[Combat log capture](../../crates/collector-combat-log/src/combat_log.rs) · [Prune observation](../../crates/collector-combat-log/src/combat_log_prune.rs)
