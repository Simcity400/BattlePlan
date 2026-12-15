# 0802. Force derivation

How the recorder derives air, land, naval and nuclear totals, military aid and casualties from the recording's own tables. Each table withholds on its own inputs, never on a neighbour's.

## Writers rebuild from their tables

The writers derive totals incrementally from the current tables. At a fresh hour, after a resume or after a discontinuity they reread their source tables and rebuild their indexes before applying changes, because a delta alone cannot establish a baseline. A change to country identities, links, holders, group context or a required table's completeness invalidates the affected state. Durable state lives in the input and output tables, so a resumed run matches an uninterrupted one without serializing indexes. Of these, only the air force composition writer persists state: its next signature number. Live counts change only when an observed input or a relevant identity changes.

## Air force composition

Each wing counts for its roster owner and its effective country; a positive override supplies the effective owner. Every live country has a totals row. An unresolved owner withholds that attribution for all countries. A negative plane word withholds that country's planes but keeps its wing count. Lost equipment coverage withholds wing composition while whole-plane and wing totals stay available.

Composition counts equipment in fixed-five units. A positive whole-plane quantity counts under its variant and the remaining recorded planes under the unnamed part. An invalid split keeps the total under the unnamed part and leaves variant totals unknown. A signature is the positive-quantity variants in ascending order. Each live signature gets a run-unique number, retired after its last wing leaves; a returning signature takes a new number.

[Air force](../../crates/recorder-derive-air/src/air_force.rs)

## Air missions and regions

Mission registrations join wings to owner slots and mission regions. Wings contribute in registration order, and only positive masks select mission bits. Per-bit plane arithmetic wraps like the game's and restarts a negative sum from zero before adding the next wing. Membership rows keep ordinal order for range reads in a regional drill-down. One failed join withholds both mission tables for the hour, holding their last rows until a complete read replaces them.

Wings by mission region come straight from wing rows, so a failed join does not withhold them: any wing with a mission region counts in the all-owner totals. A theatre counts a wing where its group's theatre and the wing's region are known, and drops it when the wing, membership, theatre or region goes away. The theatre filter follows changes to the theatre's region rows so a reader need not scan theatre tables at every hour.

[Missions](../../crates/recorder-derive-air/src/air_missions.rs) · [Wings by region](../../crates/recorder-derive-air/src/air_region_wings.rs) · [Theatre regions](../../crates/recorder-derive-air/src/air_theatre_regions.rs)

## Air loss and bombing ledger

Loss and bombing totals count appended events at the same reads as the ledger, so an interval read uses the totals instead of scanning earlier events. A complete or truncated log counts when country links are available; a read with unavailable inputs adds nothing. Identity resolves at the read that counts an event. Losses group by region and native cause and track whether the opposing country resolved. Aircraft-call bombing adds output to the attacker's dealt and the victim's taken columns. A total beyond signed 64-bit stays unrecorded. Lateness records the largest gap between event hour and read hour, including captured backlog.

[Loss ledger](../../crates/recorder-derive-air/src/air_ledger_totals.rs)

## Air activity timeline

Owner scores and region activity keep cumulative last-seen daily scores. Rows change only when scores change, so two endpoint reads give a span. Negative scores and vanished score entries contribute zero, as in the game's score arithmetic, and historic totals survive vanished entries.

The viewed side composition uses the recorded hour's leaders, faction membership and war pairs. Each owner resolves through link and tag-holder state with the same selection as the moment's composition. A slot with several tags uses its last tag; duplicate score owners resolve to the greatest raw id at that region. A faction side reads its leader's score, a lone country its own. An owner with a negative score contributes no pair, and a time with no known group history contributes no composed side activity.

[Composed region days](../../crates/recorder-derive-air/src/air_region_days.rs) · [Owner days](../../crates/recorder-derive-air/src/air_owner_days.rs) · [Regional activity](../../crates/recorder-derive-air/src/air_region_activity.rs)

## Military aid

Each sender's live division references are classified by channel. A volunteer's host is its division's logical owner. An expeditionary's host is the roster owner when the division's logical owner is the sender. Both lists skip null or dead references and count repetitions. Tallies come from the sender's `VolunteerHosts` vector and use the first listed count per host.

Missing data withholds per channel. Duplicate lists, unresolved hosts, missing expeditionary references or incomplete readings can withhold the sender's channel as one count-unknown row. An unassigned sender with a possibly nonempty list gets a channel-wide unknown row and no guessed pair rows.

[Military aid writer](../../crates/recorder-derive-economy/src/aid.rs)

## Land army totals

Each division counts under both its logical owner and its roster host; a positive expeditionary owner supplies the logical owner. Strength sums finite nonnegative current hit points in fixed-five units. Manpower uses the game's wrapping dword arithmetic. Battalion counts use template composition and skip the null sub-unit definition.

One unresolved owner withholds that attribution's totals for every country. Missing hit points, manpower or composition withholds that measure; unknown composition also removes the affected mix rows. A country with a complete observation and no divisions gets a recorded zero. A template edit revisits only that template's divisions; identity changes rebuild affected totals.

The same writer totals divisions, strength and manpower per army group in `ArmyGroupTotals`, keyed by country, attribution and army group. A division's army group is its orders group when that is an army group, else its army's parent when that is one; any other division counts under group 0, outside any army group. The groups need `OrdersGroups` whole: without it no group row is written, and any change to an orders group's kind or parent rebuilds the totals. An unknown hit point or manpower withholds that group's figure, never zero. A recording made before the table has no group rows, and the army views show their parts as not recorded.

[Army totals writer](../../crates/recorder-derive-land/src/army.rs)

## Casualties

Each war relation lifetime is keyed by the pair of country identities and its start hour. The row is deleted when the relation disappears; its final counters stay available to historical readers. A country's cumulative dealt and taken totals include ended lifetimes.

Unknown-attacker losses are copied across a victim's native relations, so the writer starts from a zero baseline and accepts a later increase only when every spanning relation agrees and a new relation's counter fits it. A negative increment, a disagreement, a missing spanning relation or a gap loses that unknown-attacker total for the rest of the run. Missing input, conflicting lifetimes, relations to oneself or unresolved identities withhold the hour. After a gap, an unobserved relation ending leaves both participants' historical totals partial. Values beyond signed 64-bit stay unrecorded.

[Casualty writer](../../crates/recorder-derive-land/src/casualties.rs)

## Navy

`NavyTotals` and `NavyClasses` count each ship independently for its roster owner and its task force's logical owner, in that order; a ship moving between forces changes both. A missing force or unresolved owner invalidates every country's totals for that attribution, and class rows wait until all of that attribution's ships resolve. A negative current hull strength withholds the hull sum for its country and class. Maximum hull strength uses the recorded model counter, at least 100 fixed-five units; incomplete model coverage or one missing counter withholds that sum. A live country with no ships still gets a totals row. The writer rebuilds when country slots, links or model completeness change.

[Navy writer](../../crates/recorder-derive-naval/src/navy.rs)

## Nuclear stockpiles

`CountryNukeTotals` adds the whole bombs shown for each type rather than rounding the country's aggregate. The native sentinel keeps amounts outside the finite range. A missing stock cell withholds the country's total and ready count until it is recorded. A live country with a complete read and no stockpile holds a recorded zero.

[Nuclear stockpile writer](../../crates/recorder-derive-air/src/nuke_totals.rs)
