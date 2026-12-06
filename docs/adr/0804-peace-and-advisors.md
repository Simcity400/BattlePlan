# 0804. Peace outcomes and advisors

Peace outcomes inferred from complete conference reads, and the oracle's comparison of peace bids and appointed advisors with the save.

## Infer peace outcomes from complete reads

The recorder samples conference rosters daily, so a single roster cannot establish the effects of a conference. `PeaceOutcomes` compares complete snapshots of identities, owners and wars. An open conference uses the most recent complete read before it, advanced while the conference is unfinalized. After the conference is finalized or disappears, the first complete later read can settle it. Overlapping sampled conferences prevent individual attribution. Reappearance after a conference went away opens a new span even if its ID is reused.

A territorial transfer requires two different known owners at war in the earlier snapshot and evidence that their war ended by the later one. A changed tag on the same underlying country, an unresolved or conflicting relation, or an incomplete read cannot certify a transfer. A complete later snapshot without the war pair can prove it ended. Consecutive complete hours also yield unclaimed outcomes for transfers no single sampled conference accounts for. Transfers are grouped by connected pairs, ordered by the least holder. New subjects of a winner, releases from a loser's territory and government changes of a loser are published alongside witnessed transfers. Government changes compare the ruling party, its token and a recorded leader ideology.

Outcome rows live at the later hour. Conference spans live at the hour that moved them. If both roster observation and settlement change a span during one hour, only the final row is set. Owners and existence can stay keyed by raw country IDs, while comparisons use tags. Ambiguous tag or slot mappings withhold attribution. Subject expiration can invalidate the current snapshot without a newly written subject row.

Incremental reads reuse the world in the current tables. A gap forces those tables to be read whole again. The resume blob keeps the prior complete read, tag numbering, first existence hours and open or waiting conferences with their earlier snapshots. Map keys are serialized in order to make identical state produce identical bytes. The writer primes itself from the commit hour so it can resume without emitting its already-written rows again. [Peace writer](../../crates/recorder-derive-politics/src/peace.rs) · [Comparison](../../crates/recorder-derive-politics/src/peace/compare.rs) · [Resume format](../../crates/recorder-derive-politics/src/peace/saved.rs)

## Preserve writer order and separate saved rows from event witnesses

The peace oracle compares saved bids independently of retained settlement outcomes. Use the writer’s group order and count only groups with actions. Across outcomes in one tick, native event sequence and transfer order determine the final state owner and subject recipient.

Conference queue cleanup runs before advancing the first remaining conference. A finalization can already be recorded while its conference remains resident, so a later disappearance can match that witnessed publication. The match must remain inside the relevant drain, or a busy interval specifically witnessed by the collector. A gap at branch start or explicit event loss can leave a finalizer unknown. Other losses and delayed publication do not extend coverage.

Modifier definitions have no save counterpart. Validate the captured table’s structure, including the shared eligibility callback, and report the lack of a save witness. Appointed advisors do have an hourly save projection. Compare ordered character and slot occurrences and resolve each idea through the saved advisor role for that character and slot. The role supplies the idea because the appointment payload omits it. Idea text is empty-omitted and invalid ordinals cannot establish an ordered comparison.

[Peace comparison](../../crates/recorder-oracle-peace/src/peace.rs) · [Modifier and advisor comparison](../../crates/recorder-oracle-modifiers/src/modifiers.rs)
