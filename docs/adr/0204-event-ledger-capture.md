# 0204. Event ledger capture

Owned event ledgers, nuclear strike, air-loss and building-damage observers, and the output log that the ledgers draw from.

## Assemble event ledgers from owned observations

The host dispatches leader and ledger capture and owns their loan and table assembly. Ledger workers project owned increments without following game pointers. Each air-loss row keeps the original event's hour, even if a later frame drains it. A projection that exhausts allocation reports failure instead of publishing the partial result.

The event feed prepares a snapshot at the observer boundary, then seals it after that hour's country census so its markers describe the same hour. A successful seal clears the prepared state. If sealing unwinds, the outstanding prepared state lets the failure name the right hour. A failed preparation is already sampled and keeps its original refusal when sealing or joining is attempted. The spool encodes and acknowledges the sealed handoff.

Market state and market events have separate coverage. Country, contract and agreement state needs either a certified projection or a full snapshot. Every admitted event stands alone, including an event that names an unavailable holder amount. A complete event table survives a keyframe even when state reconstruction fails. A loss of spool continuity invalidates observation without requiring a game-clock jump. The next census owns recovery and preserves the first refusal through off-slot recovery. Writer notifications from unrelated variable stores do not authorize reads of those stores. An unobserved exception in a context that may change held variables requires a refresh of those contracts before they can be carried again.

Nuclear damage pairs an after-read with its own damage call's before-read for the same handle and class. The same unit can appear in multiple calls within a strike. An unmatched before-read is counted as unobserved damage. An unmatched after-read follows a refusal already recorded by the failed before-read, so it creates no second row or refusal. A changed class is reported separately instead of being treated as a pair.

[Leader capture](../../crates/collector-leaders/src/lib.rs), [Event feed](../../crates/collector-ledger-tables/src/event_feed.rs), [Market](../../crates/collector-ledger-tables/src/market.rs), [Native admission tests](../../crates/collector-ledger-tables/src/market/native_admission_tests.rs), [Nuclear strikes](../../crates/collector-ledger-tables/src/nuclear_strikes.rs)

## Carry complete output entries and preserve missing strike parts

Production and construction share an atomic output log. Its ring is sized off-thread and can change only at an empty drain boundary without an active writer. A writer gets a ring slot only when its prior entry has been consumed. When the slot is unavailable, the entry goes to the lock-free spill. Allocation failure records the first missing index and invalidates the affected interval. The log tracks attempted demand across the ring and spill so sizing accounts for complete bursts.

The drain samples the cursor before checking for active writers. A zero active count then settles all entries below that cursor. The returned slice starts after entries already handed over and reports demand for all waiting entries. A missing ring entry or a failed spill remains a named storage loss at its first missing index. Ring writes remain under their active guard through the last store. If a drain relinquishes an interval while a writer is storing and a newer entry can reuse the slot, that writer ends observation. Only the drain locks the held spill entries, and it does so after writers have pushed entries below the cursor. Demand usually settles quickly, so a cheap load avoids a locked maximum update for unchanged values.

The event ledger keeps native callback storage separate from an empty spare the spool offers. Native overlap invalidates the interval before a second claim can certify it. Spool-only loss uses an atomic marker, leaving the draining or writing game thread in control of the store. This includes a loss after the drain transfers its events and while it still holds the store. The first clean boundary ends that loss. A still-unresolved native call also compromises the interval that follows. Consumer state acquires a fresh census after an incomplete interval, independently of writer cadence. Event identities seed from retained recordings before hook publication and continue monotonically across private clock recovery in the same attachment, even where the recorder keeps publishing hours. Demand reflects observed census and callback overflow growth, and held capacity is kept when an older pooled frame carries less.

A nuclear impact opens a strike on the calling thread. The notification closes it before scripted effects run, preventing unrelated changes on that thread from entering its outcome. Unit damage is paired before and after each native call by its zero-based call number. A matching failed after-read cannot double-count a missing unit. Other observers forward war-support changes, destroyed healthy building levels, and signed equipment pool differences by variant. The war-support guard keeps the value from before the native call and pairs it with its result when dropped. The aircraft equipment observer also records crew loss under the owner attributed by the writer. Hook observations use storage prepared off-thread. Synthetic tests serialize the ledger's driver and read their heap-owned fixtures with the usual guard.

An unavailable forwarder, missing read or unobserved call leaves its strike part explicitly refused. Missing strike operands, storage failure or conflicting calls invalidate the interval. A native exception propagates through the original call; its retained flight prevents early detach, and the strike scope closes so later writers cannot attach to it.

[Shared output log](../../crates/collector-observers/src/output_log.rs) · [Strike observer](../../crates/collector-observers/src/nuclear_strikes.rs) · [Event ledger](../../crates/collector-observers/src/event_ledger.rs)

`EventLedger::mark_stranded` runs only at a proven serial capture boundary or during detach after native work. A nonzero active count then identifies an unresolved flight. `Spill::release` requires all writers and the drain to have left.

The strike observer's native impact and notification entries read only the strike and province arguments in RCX and RDX. Their wrappers forward R8 and R9 unchanged through `run`.

## Preserve native event refusal and unwind behavior

Air losses that the writer would not store go directly to the original. The other calls retain their original argument, return and unwind behavior while the observer acquires the recording operands. A withheld gather steps through the guarded serial reads once, preserving the row and first-refusal behavior of the serial path. A generic capture in another execution context cannot consume the observer's in-flight ledger claim.

Building damage records signed downward health changes. Attribution is consulted only when the change qualifies. An observed absence of an aircraft wing preserves the damage event without counting an unreadable wing. A missing interval remains unavailable, while an unresolved execution preserves partial recovery. Sizing benefits from a building census shared with nuclear strike capture, and demand can still grow when that census is unavailable.

The native unwind fixtures run through the production observation paths with authored callers and native handlers, outside a Rust catcher. They exercise real unwind metadata. Returning from the synthetic handler permits test teardown. Production teardown keeps the owner when a callback is still stranded.

`air_losses::air_loss_entry` keeps argument and return slots independent of `CallContext`, which starts at `CONTEXT_OFFSET`. It copies the RSI and RDI values before entering Rust and leaves those registers unchanged. Its `.seh_stackalloc` covers the complete owned frame. `building_bombing::building_damage_entry` calls native code outside Rust and includes the owned snapshot and change guards in its unwind allocation. The reference build relocates the RBX home-slot store. The synthetic stack in `assembly_wrapper_has_real_unwind_metadata_for_native_call_stack` fills the native R15, RDI and RSI push slots in that order and separately fills the RBX caller home save. The observer families' `Hooks::new` require the authenticated executable, exclusive ownership and a drained restore before release.

Postern 1.20.2 inlines the damage step into `ApplyDamage`. Its entry saves RSP in RAX and stores the fourth argument in its home slot. The bombing observer owns this entry and holds the building, territory, rail and raid change guards across the native call, including calls without a bombing event. If the entry is unavailable, the building family falls back to fresh reads.

[Aircraft loss observer](../../crates/collector-observers/src/air_losses.rs), [Building damage observer](../../crates/collector-observers/src/building_bombing.rs)
