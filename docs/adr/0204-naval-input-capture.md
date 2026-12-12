# 0204. Naval input capture

Naval counter, combat, management and shared navy-pass inputs read from authenticated naval censuses.

## Share the original navy pass and classify new division handles by counter

The host owns the native navy pass and its loans. The country counters job reads the physical navy manager slots once, including aliases and observed nulls. The mission ledgers borrow those authenticated slots until the pass completes. A failed slot is not retried by a borrower. Slot zero's original control also supplies the reserved country's launch naval bases. Launch reads do not depend on a country root or any retired route-preview input. Launch refusal leaves the mission loan and other slots independent. Sizing hints come from the live manager, and the worker can grow from the original acquired header before publishing that hour.

Between the daily DivisionEquipment walks, equipment acquisition includes divisions minted past that walk's two ID counters. Unit handles take the old counter value before incrementing, so the saved unit counter itself qualifies. Dynamic registry handles increment first, so their saved counter is already used. The handle's type selects its counter and the other counter is irrelevant. An unreadable or negative unit count cannot establish a mark. When the daily walk runs it covers all divisions.

[Navy inputs](../../crates/collector-naval-movement/src/country_naval_movement_inputs.rs), [New division capture](../../crates/collector-new-divisions/src/new_divisions.rs)

## Hold naval counter inputs at the scope that certifies them

One authenticated fleet walk reads fleet and task-force rosters and the independent counter inputs. The task force's fixed fields come from one guarded gather shared by the readers. The capture's first-combat memo is separate from the division and railway captures and is cleared between captures. Port mission inputs use a separate text arena so their growth and refusals cannot consume the cached-name pool. Port rows preserve independent unavailable fields and the acquisition order.

Mission-region IDs and the fresh ETA location terms are held only for an observed native world occurrence. Fleet leaders and receiver censuses need their own certificates. The reader takes a receiver certificate before reading or serving a census. A capture may keep that census after completion only if the certificate still matches. Each capture takes the prior held census set before it starts. A refused or interrupted part cannot return those censuses or claim unavailable data as an empty set. Census entries are ordered by identity for lookup. Fleet-region retention checks the certificate on both sides of a fresh read, and compacts retired entries only when they substantially outnumber the live ones.

Native reads, certification and the dependent refusal state are settled before sending the owned tail to FIFO decode. A later sibling failure preserves a completed walk's refusals. The acquired owner set is eligible as a certificate only with a complete movement outcome. The capture clears temporary owners on every exit, including a staged prefix that is never published. Projection refuses repeated task-force handles because one task force belongs to one fleet roster. Its supply display preserves the sign of a nonzero amount smaller than half a display step.

A fleet header read that races its writer cannot use the newer token, even if the old entry is cached. The next quiet observation retries the header and does not treat that refusal as a permanent empty value.

`phase_data` gives `QueryPerformanceFrequency` a writable output pointer to a live local for the duration of the call.

[Naval counter capture](../../crates/collector-naval-counters/src/naval_counters.rs)

## Select naval combat inputs from an owned census

The host owns the naval part's dispatch, loans and table assembly. The hourly province walk preserves vector order and the native entry classes. It reads every province on an unobserved or changed epoch or header. Otherwise it reads the previously populated provinces and the ones whose combat vectors were marked. Only the hourly path consumes marks or takes the pool's shared held walk. The sizing path walks without touching those observations. The held walk is returned only after a complete read. Transfer scratch sizes from every nonzero occurrence before deduplication because the compacted row count would understate the demand.

The acquisition worker grows naval details and retained result arenas from readable observations. It replenishes the other pooled frames from counts and used lengths without trusting failed headers or allocator slack. Naval sides, linked carrier bases and live planes are selected by the full census. The dense carrier-base inputs retain first-reference order and appear once per base. The capture uses per-task-force doctrine, commander and location memos and a per-capture weapon metadata memo. Serving a memo emits the same rows in the same order as a fresh walk. Bench fixtures mutate values in place between calls to prevent mistaking equal pointers and counts for a certificate. The synthetic scale fixtures separately exercise quiet, typical and broad changes through the real capture callback.

Retained results keep their primary rows even if optional commander context is absent or mandatory fields refuse a dependent detail row. A missing portrait preserves the original side handle. A transient batched fault can recover the same hit list from per-entry reads. A lasting fault keeps the result and error order of those per-entry reads.

Hover inputs walk each distinct reached accumulator once. Country and commander trees may instead be copied when the receiver's certificate held from before the read and still holds. An incomplete census or capture refuses the dependent trees and clears old holds. The diagnostic oracle reads fresh trees for comparison. Its table is empty when the feature is off. Projection prunes display trees per key, preserves names only on rendered leaves and retains a zero child if necessary to keep a root interior. A live side's weather entry keeps its display boundary even if its components print nothing.

`naval_details::member_phase_data` gives `QueryPerformanceFrequency` a writable output pointer to a live local for the duration of the call.

[Combat source vectors](../../crates/collector-naval-details/src/naval_combat_sources.rs), [Combat details](../../crates/collector-naval-details/src/naval_details.rs), [Retained results](../../crates/collector-naval-details/src/naval_result_details.rs), [Modifier trees](../../crates/collector-naval-details/src/naval_trees.rs)

## Carry naval management only under the selecting census

Management capture reuses the core and map census to authenticate fleets, task forces, ships and bases. A task force owned outside its fleet's country is still admitted by the core census. Observer callbacks mark only registered receivers. The current census covers new objects without turning steady-state refresh into an extra world walk. A full watch table refuses that hour, and the next hourly boundary can install an offered replacement. Census demand includes refused registrations so a short table can recover. A capture that cannot certify the observation withdraws its output by name and waits for the next valid census epoch instead of retrying the same failed selecting root every hour.

Spool gaps can invalidate held data without disabling the native observer. A recovery cut discards the old marks and gives a self-contained keyframe. Lifetime marks take precedence over value marks. A short or refused take cannot certify the marks it may already have consumed, and a lost or unwound publication requires a fresh seed. Native reads finish before loaning the owned snapshot for publication. A dropped loan releases its owned store without borrowing live memory.

The ship's recorded refit source link survives resolution or retirement of its destination. Resolution selects which progress to acquire. Fleet transfer clears the repair-parent association while keeping the rejoin relationship. A repair queue erase marks its base immediately when one ship leaves. Assignments proved bit-identical do not read the repair work again, and an unreadable comparison withdraws the hold. Recalculation that does not initialize progress is not a progress write. Settings and hourly calculations clamp the repair allocation independently, and split can be commanded without selecting repair mode. Batch installation refusals name every candidate site when a narrower culprit is unproven.

An unresolved source link still contributes to demand. Cancelling or pruning a work order need not clear the same native link, and a retired receiver is not read merely because it also has a value mark. A quiet publication shares the exact committed snapshot allocation and avoids growing per-entity state on every hour.

In `changes::changed`, the pinned native store is about to access the live receiver. The comparison uses guarded copies and withdraws the hold if the previous value cannot be read. `Hooks::new` requires authenticated, exclusively owned sites and whole stack-independent spans that no branch or return enters part way through. `Hooks::drop` releases the registries only after runtime restoration and executable-range drain.

The `split_only_command_marks_its_task_force_without_a_mode_write` fixture zero-initializes `Registers` because its fields are integer values. The selected descriptor only marks the receiver in those registers. `one_ship_erased_from_a_base_repair_queue_marks_that_base` and `naval_management_method_timing_excludes_its_native_original` own their original slots and install fixture functions with the method ABI. `fixture::undersized` clears both registries under the serial lock, which excludes notifications and capture.

[Repair bases](../../crates/collector-naval-management/src/bases.rs), [Management changes](../../crates/collector-naval-management/src/changes.rs), [Force publication](../../crates/collector-naval-management/src/forces.rs)
