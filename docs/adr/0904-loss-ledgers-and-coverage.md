# 0904. Loss ledgers and coverage

Equipment, air, building and naval loss, drain and transfer ledgers, with the coverage each total needs.

## Separate observed quantities, partial coverage and presentation totals

### Equipment and production

Equipment loss totals identify the country slot and raw holder, the source and variant. Drains, convoys and lend-lease accumulate from their first accepted observations. The Combat Log also retains expired rows under their original keys until a return or expiry of the log's retention window. Freed lines can preserve their known amounts in the aggregate. Unknown freed amounts, overflow or a withheld drain affect coverage. A lend-lease exchange ending after its last read leaves a lower bound from its last observed interval. A country coverage row keeps land admission, units outside orders groups, resolved ownership, restarted convoy counters and ended exchanges. The run row keeps refusal and coverage independent by source, including the first and withheld drain hours and unresolved countries.

Sunk ship multiplicity is an observed count, not a sum of periodic snapshots. Use a checked signature of the recorded entry and retain the maximum witnessed multiplicity at its sinking hour. A new complete input after a gap or holder change observes the currently listed entries again. The naval loss projection separately accumulates increases between consecutive complete lists and signed convoy bucket changes. Attacker attribution needs a direct sinking witness. Tag resolution and unknown entries are evaluated at the supplying read. For each input kind preserve the complete baseline, current completeness and the first lost interval caused by retention or missing retention metadata.

Production totals keep the latest contributed output for each producer, design and purpose after its line leaves the census. Select the lowest raw country id resolving to its own slot. Unit counts stay a lower bound while a row is inexact or its last count went unseen. Applied factory IC and its unknown-purpose portion have independent coverage and reason. Keep the design and archetype spellings after the definition disappears. Quantities can be grouped by producer and type with or without refits, with a world row for totals and a distinct archetype for unclassified designs. Preserve the first missing hour and reason for units and factory IC by input source. Rocket observation also tracks its producer and resets coverage on a restart. When joining line and rocket totals use the later start and latest production read, retained by a shared clock row. Unknown type still prevents proof of an individual archetype total, and unrepresented archetypes use a distinct remainder row.

Dockyard repair rate is the in-use count times one dockyard's output. Keep total first and allocate by current selected designs only when the naval bases' counts reconcile. Otherwise the design rows are absent and the unattributed rate is unknown. Trade-flow sums pair seller and buyer holder identities with resource identity. Keep an explicit unresolved side and refuse totals outside the representable signed range.

### Fuel and construction

Build a fuel day from applied updates when their award day is known. Keep fixed5 gain and consumer receipts and Q15 transfer and burn values at their source precision. The native rolling-window totals can substitute only across the complete governing interval of the same active land-owning country. Preserve the reason applied data was unavailable and reject overlap with an already kept day. The displayed terms include applied gain sources, unidentified ring gain, the signed transfer classes and conversion and tank clamps. Demand totals preserve the native wrapping daily projection as well as widened sums of part projections, with and without clamping. A failed pack propagates its reason independently of the output's other measures.

The construction project view begins with its first queue read or a separate output witness and ends once the final state is settled. Keep the initial owner, target, cost and ordinal, current assignment and remaining work, and witnessed construction or repair increments with their dates. Distinguish observed work, work added to a queue and possible work no read accounted for. An output-only line has no queue witness. A dedicated one-hour end row retains the life summary so indexing all ends does not replay the project's entire history. Its evidence separately names whether new work or repair was seen and whether output since creation was observed. Apply counts to the holder identity, work kind and building type and state or railway endpoints. Persistent spending rows can remain lower bounds because some lines ended without exact output. Keep the explicit unknown state or type and refuse overflow.

[Derived ledger schemas](../../crates/replay-rows-derived/src/lib.rs)

## Separate equipment loss and transfer evidence by its native source

The land Combat Log keeps the native variant, group and reason for equipment by calendar month. Its fixed5 amount accumulates from the hour of the first write. Reasons distinguish combat loss, the three attrition reasons and combat recovery. A country's recent complete read lets the next slice inspect the two latest entries of each array. Otherwise it reads the retained list. A removed row represents expiry or removal of its log rather than a reversal of losses. Publish final rows observed at the daily prune and repeat if publication was uncertain. A retention setting below one refuses coverage because it can remove a month that still changes. The viewing-country operand and runtime feature bit explain native admission. Admission alone leaves orders-group membership and prune observation to establish coverage. Ship and convoy events have separate witnesses, and the land table supplies no air losses.

The equipment destruction drain records signed net removals over consecutive hourly samples. Negative amounts are gains or corrections. Historical amounts remain usable with their original identity even when coverage and reason were absent. Dedicated zero-key markers with a nonempty reason denote the refused supplemental writer group (`SupplementalUnavailable`) or an observed-but-uncounted startup or branch transition interval (`PartialInterval`). Look for supplemental markers even in an hour with no amount rows, and refuse a partial-interval marker combined with loss rows. A complete empty drain establishes zero only for the hooked writers. Other losses, including convoy-pool and lend-lease losses, scrapping and inter-pool transfers, have different coverage. Unknown writer causes remain counted without guessing a known cause or dropping the amount. Resolve the equipment domain for scripted stockpile fractions through recorded variant, content and lexical identity. Planes take precedence, then ships and convoys, then land. Unresolved identity leaves the domain unknown.

Lend-lease exchange rows preserve the daily delivered and sunk cumulative totals by variant, with interval coverage ending at the last read of an exchange that disappears. The current agreement can saturate or reset its totals on amendment. Keep the actual occurrence quantities separately in `MarketEvents`, using a distinct baseline and ordered amendment and schedule records. Preserve status and ordered manifest independently from agreed price or price levels. A holder's unchanged market domain carries from its previous complete writer coverage, including empty holders. Retired auto-acceptance columns preserve earlier framing. Pending requests and accepted contracts have different kinds.

The market occurrence stream keeps changes in deliveries, loss, fuel, schedules, requests, contracts, payments and removals in their own kinds. Preserve the reached cumulative amount separately from the hour or revision delta. Difference rare final snapshots before amendment or removal. A missing amount uses the reserved refusal kind with the affected amount's mode and ordinal. Other event rows remain complete at a keyframe, and the refusal payload supplies no amount. Agreement schedules are read from agreements independently of draft-action resets.

[Loss and transfer rows](../../crates/replay-rows-economy/src/schema.rs)

## Give event ledgers branch-local identity and explicit coverage

Air losses and building damage use branch-local increasing event ordinals. The saved game hour dates the application even if the recorder drains it later. A complete empty interval proves zero events. The first interval and intervals with lost events cannot support totals. The daily update roster covers every canonical country so observed false and no witness remain distinguishable.

Air-loss rows carry the signed requested fixed5 amount and identify whether it is an own loss or credit for an enemy loss. The game's daily counters can book more than the actual removals when a wing pool is exhausted. One write increments the family base and the cause-specific counter, including both contributions when the cause is zero. The recorded physical daily cursor identifies the affected slot across midnight. Resolve country references at the event frame and regions through that recording's inventory. Refuse saturation to avoid presenting a known wrong total.

Building damage retains the source class and the native cause separately. An absent wing admits an event with no attacker. With a wing, use its effective country. Use the location controller as the victim and retain a null country when the controller is unknown. Preserve the distinction between province structures and state structures, including a known absent state for a province building. The signed health difference and credited budget may differ after modifiers and clamps. A health gain is a negative removal. Playback resolves type tokens from the recording.

Equipment loss causes and division deletion dispositions are separate stable values. Scripted division and national reductions keep separate labels. Temporary volunteer or exile transfers have no loss cause and remain active until reappearance or deletion. Gameplay deletion records can have no lost equipment after returns, merges or HQ transfers. Rejected spawns, false intelligence and load or teardown cleanup provide no gameplay witness. A complete deletion interval lets playback compare its census against authoritative disappearance witnesses. The division identity is a full handle, and the expeditionary owner is captured before deletion clears it.

Consumers begin counting at the first complete equipment interval. The initial partial interval intentionally contributes no count, while a later unobserved interval withholds totals. Historical recordings distinguish that startup case using the exact stored reason until the format and consumers support a typed witness. [Issue #76](https://github.com/Simcity400/BattlePlan/issues/76)

## A load's partial first interval keeps its lower bound, said with its cause and date

At a load each ledger discards what it holds between the parent's last read and the new world's first hourly update, and marks that interval partial: the drain at the first read of a newly loaded world (ADR 0101) refuses it. A run that starts at the very hour its parent last recorded (`Seam::same_hour`, the parent's last recorded hour and the run's first hour) shows that no hourly update ran between the two reads. So a ledger only the hourly update can feed would miss nothing in the discarded interval. A ledger that a player's command can feed while the game sits paused, before or after the load, can. In the 1.19.5 executable every ledger below can be fed that way, so each keeps its mark:

| Ledger and folds | Reached outside the hourly update by | Mark |
| --- | --- | --- |
| Air losses (`air.losses`) | The writer `0xcb96a0` (only caller `0xcb9940`) is reached from `CStrategicAir`'s building observer (secondary vtable slot 4, `0xcb8500` → `0xcb8160`), which destroys aircraft at a damaged air base as cause 4. `CBuilding::ApplyDamage` notifies it (`0x1163d70` → `0x1163760` → `0x1205540`, observer slot 4). `CDamageBuildingEffect::Execute` (`0x327130`) calls it with notification on, and `CSelectDecisionCommand` (`0x11e4b80` → `CDecisionStatus::ordinary_taken` → `CDecision::Execute`) runs a decision's effects inside the command. The coordinated-strike effect (`0x36e810`) and the raid damage effect (`0x4c23e0`) also reach the writer. | Kept |
| Air-mission and naval-air bombing (`air.bombing`, `air.bombing-totals`) | Naval air (`0x1a0e340`) runs only in naval combat. Air-mission damage (`0xfffad0`) is also reached from `CExecuteOperationCoordinatedStrike::Execute` (`0x36e810`), an effect that needs only an operation in scope. `CLaunchOperationCommand` (`0x1aba6c0` → `0x14a07f0` → `0x149bea0`) runs an operation-scoped effect block of the operation's definition inside the command, and a mod's operation may hold that effect there. | Kept |
| Building damage of other causes | `CAbortDismantleFacilityCommand`, `CRemoveBuildingLevelCommand` and building effects run inside commands. | Kept |
| Equipment destruction (`production.losses`, the Division Log) | Disbanding and deleting divisions, and the scripted equipment and stockpile reductions above, run in commands and effects. | Kept |
| Political power payments (`politics.power-spending`) | Decisions, advisers and the other spending commands pay inside the command. | Kept |
| Market events (`economy.market-ledger`) | Trade, lend-lease and request commands. Its lower bounds already name their hours. | Kept |

Naval result sources withhold only that hour's fields and leave no lasting bound.

### The hour of the load belongs to the run when the save carries the parent's reading of it

The run reads the hour of the load again, and a carried fold is handed the parent's state of the hour before (`carry::parent_records` takes `join.hour - 1`). Some folds sum a ledger that starts empty at a load (`Fold::takes_up_load_hour`, `Stream::takes_up_load_hour`); the table below lists them. Such a fold would lose what the parent counted in that hour. So `recorder-forms` also prepares it from the parent's own reading of the hour (`AtLoad`), and keeps that copy at the run's first hour when the recorded facts show the save carries that reading:

- **The run starts at the hour the parent last recorded** (`Seam::same_hour`). The saved game's clock is that hour, and the parent never read a later one.
- **The parent read that hour after its update, and the save came after the read.** The parent read the hour at the return of the frame that ran its hourly update (ADR 0101), and a save at that clock is written after the update. The run reads the game's save counters at its first hour: the allocation counters and synced random count the branch link compares (`branch_links::follows`). None of them is behind the parent's reading of that hour.
- **A save made before the parent's read is caught when a counter moved.** An autosave runs as a command (`CAutosave`) and can run in the update's own batch, before the batch returns. It misses whatever moved a counter between the save and the read, and the run then reads that counter behind. What the counters cannot see is a command between such a save and the read that moves no counter.

When a fact is missing, the fold is handed the hour before, and its bound says it may miss the hour of the load. That covers a clock not read on either side, a counter behind, and a reading not handed over.

With the reading handed over, nothing is counted twice. The run's ledgers start empty at a load, so what the run adds in that hour is only what it drained itself after the load. The bound that remains is what was done while the game sat paused at the load, before the save or after the load. The collector discards that.

A fold takes up the hour only when every total it sums starts empty at a load. A fold that sums a total the run reads again in full would count that hour twice.

| Folds | Their per-run totals at a load | Takes up the hour |
| --- | --- | --- |
| `air.losses`, `air.bombing`, `air.bombing-totals`, `politics.power-spending`, `production.losses` | Event ledgers drained from empty | Yes |
| `production.spending`, `production.construction`, `production.spending-months`, `production.spending-month-totals`, `production.produced`, `production.produced-types`, `production.produced-models`, `production.lines` | Line and construction output restarts from the run's first read (`output_continuity`, `Progress::Restart`) | Yes. Dockyard repairs in the month folds are summed from a rate the run reads again, so a month that takes up the hour skips that hour's repairs |
| `wars.scoreboard` | Equipment produced restarts as above; its other measures are read again whole | Yes |
| `naval.losses`, `naval.sunk-classes` | Sinkings count from the run's first list, which is the baseline | Yes |
| `land.leader-career`, `land.leader-choices` | Battle totals skip the run's first hour | Yes |
| `land.division-choices` | Kills count again from the damage rows the run reads at its first hour | No |
| `wars.casualty-totals`, `wars.casualty-pairs`, `wars.casualty-breakdown` | The game's own cumulative war counters, read again | No |
| `economy.trade-totals`, `economy.licence-totals`, `production.repairs` | Deliveries and rates read again each hour | No |

Where the mark stays, the bound says what it may miss and when. Each fold keeps the hours it could not count in its branch (`dataset::uncounted`) as runs of like hours, handed over with its state, with one of three causes:
- a load whose run starts at its parent's last hour and was handed the parent's reading of that hour: anything done while the game sat paused there, before or after the load;
- such a load whose run was handed the hour before: anything in the hour of the load as well;
- an hour no session read;
- an hour read only in part.

A run that starts the hour after its parent's last hour missed that hour's update, so its first hour reads as read only in part, never as a load. A table-wide hole that began at an hour is said from the hours counted since it, so its words grow with later loads. A hole a single country or source carries keeps its own words. The equipment loss coverage row starts again with each run, so a partial-interval drain is said from every hour the branch could not count, not from the run's own.

[Air and building ledgers](../../crates/replay-rows-air/src/air_ledger.rs) · [Division deletion and loss causes](../../crates/replay-rows-economy/src/equipment_destruction.rs)
