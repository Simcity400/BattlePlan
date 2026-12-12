# 0902. Recording identity and compatibility

How recorded identity, content identity and acquisition boundaries are checked, and how formats and retired tables are refused by name.

## Keep recording compatibility explicit at the wire boundary

Writers publish the current format and readers accept only that format, checking container signatures independently of row and spool versions. A retired table is refused by name. Any other row format refuses the file by name, including in recovery paths where damaged records can normally be withheld.

Prepared row and value codecs are independent of frame envelopes. Prepared endpoint patches are absolute typed patches. Recording wire deltas apply to their own operands and require the original numeric baseline and range checks. Every recorded temperature pass carries its witness, and writing a pass without one is refused. Weather source words distinguish updated and held, with held clock words allowed only on held rows. Province accumulator keys must be positive, unique and ascending so a search cannot silently miss or select the wrong value. An empty modifier list and a refused read remain distinct.

The recorded identity is checked on write and read, and every session records its capture mode. An unrecognized coverage policy is preserved so the viewer can name it in its refusal. A unit combat reference packet takes its hourly host row's hour, and the codec refuses any bytes after the packet's count and references.

Map presentation deltas separate the singleton key from the current field mask. The opaque packet length precedes the option tag and fields. Tests keep native null separate from absence in nested launch sources and keep independent literal-zero predecessor fields. An inserted numeric delta starts from zero, and applying it again to an existing extreme value must still honor the decoder's range checks. Direct field serialization and row-level validation have different boundaries, so movement snapshots and deltas still validate the complete row.

Fixtures use field-specific valid key extrema where enum tags leave bit patterns unused. They use current packet and display-step semantics. Truncation tests reuse the result for identical fixture encodings. Character input snapshots and deltas refuse contradictions between a reference and its operands. Current missing data, independently recorded refusals, empty lists, false settings and recorded zeros stay separate. Country appearance tests also keep exact floating-point bit patterns, including NaNs, signs of zero and infinities, and preserve the independent cosmetic color and appended 2D culture fields.

Present combat hover inputs follow the retired side parts and store detail at display precision while preserving the no-progress sentinel and exact operands needed by CAS. A field-local refused input does not become an empty breakdown. Division status and panel statistics keep independent layouts so panel values do not consume room reserved for movement operands. An unjoined member can supply its own copied combat values, and it otherwise needs a division row to resolve them. Native order and repeats in movement speed keys are preserved. Naval base lists use their full native length and order. Sparse arrays preserve that length while omitting zero runs. A gap in the array is a recorded zero, and an index beyond its count has no entry.

[Format admission](../../crates/replay-data/src/format.rs) · [Recorded identity](../../crates/replay-data/src/identity.rs) · [Prepared checkpoints](../../crates/replay-data/src/checkpoint.rs) · [Weather fixtures](../../crates/replay-data/src/extended_rows/naval_weather/tests.rs) · [Unit combat reference fixtures](../../crates/replay-data/src/extended_rows/unit_combat_references/tests.rs)

## Keep table identity, framing and admission independent

The table registry binds a table's wire ID, row type and operation descriptor. Wire IDs are positions in the original registry. Append new tables after the entire registry, including the derived entries, and keep retired IDs as tombstones. Playback indexes the tables densely without relying on a key's wire width. The registry golden records the complete ordered ID, name, key width and field sequence. The test compares it line by line because a Windows checkout can provide CRLF.

The compatibility catalogue lists the retired tables, which are refused by name, and the retired fields whose positions the current layout keeps. Retired fields stay in place as tombstones that current writers fill with their zero or empty value. File-level framing failure withholds the entire affected block.

### Complete rows and updates

An append-only log row is complete on first publication, and its key appears once in a run. The recorder can track a count per log. A forgotten entry is carried by the log's own stream. The observed 13-year fixture separated true logs from state by writes after insertion, row changes and reinserts. The measures below retain the evidence supporting the state entries. LandEventCoverage, MapEvents and EventFeedHistory overwrite their single row each hour. The equipment-loss log variants that can rewrite rows or insert a key a second time remain state.

| Table | Later cell writes | Changed rows | Reinserted keys | First changed field |
| --- | ---: | ---: | ---: | --- |
| CombatLogState | 1 | 1 | 0 | `prune_observed` |
| CombatLogGroups | 8,206 | 6,454 | 14,673 | `ordinal` |
| CombatLogMonths | 184,520 | 18,046 | 17,520 | `date` |
| CombatLogEquipment | 1,579,398 | 294,471 | 574,318 | `amount_raw` |
| CombatLogEnemyEquipment | 5,913,172 | 759,492 | 328,002 | `amount_raw` |
| CombatLogManpower | 300,566 | 10,326 | 2,964 | `losses_0` |
| CombatLogTemplates | 718,227 | 8,316 | 3,239 | `wins` |
| CombatLogReferences | 9,361,480 | 37,427 | 22,052 | `battle` |
| CombatLogBattles | 44,099 | 7,760 | 14,055 | `reference_count` |
| CombatLogBattleSides | 361 | 130 | 28,110 | |
| CombatLogBattleEquipment | 7,617 | 6,312 | 1,143,638 | |
| CombatLogBattleCountries | 101 | 100 | 32,261 | |
| EquipmentDestruction | 469,520 | 1,611 | 2,026,233 | |
| CountryExperienceGains | 2,514,233 | 447 | 1 | `complete` |
| DivisionEquipmentDeletions | 0 | 0 | 40 | |

Province victory points retain their position after the three legacy owner, controller and state words. The witnesses for attack operands can be absent without losing the recorded operands. Area labels, null areas, refused labels or operands, and a complete empty contact list remain distinct on the wire. Battle sound snapshots retain coordinate bits, repeated members, and their order so a movement can change only its affected fields.

A row's codec owns its field order and missing mask. The table declares top-level field gaps, and each nested value type declares its own gaps. Inspection borrows typed rows through the registry. Wire walkers check counts, masks and framing without decoding row values. Only canonical delta encodings are admitted, so re-encoding a read yields the same bytes. Validating borrowed changes checks their recorded fields before reconstruction performs typed nested operations and baseline arithmetic. The encoder validates replacement types, indices and unchanged keys before any table can change its baseline. Installation returns the displaced rows so the writer can recycle their storage. Full row enumerations share unwind cleanup across variants, which avoids expanding every pairing.

For a table known complete outside a supplied key set, the restricted encoder visits only ascending changed rows and keys, and compares equal rows exactly as the whole-table encoder does. Its notes of encoder-written spans are canonical by construction. Reconstruction may borrow those spans without reparsing them. The regression fixtures compare resulting bytes, deletions and decoded changes against the full-table path and check that an out-of-domain row is refused.

The division status mask cost test isolates the third mask byte across 24 synthetic hours while preserving every other encoded byte. Sparse loss fixtures exercise synthetic country counts beyond vanilla.

Readers communicate named refusals using a plain-language table or field name. A field reason includes its owning table in the same terms.

[Registry and updates](../../crates/replay-data/src/rows.rs) · [Retired tables and fields](../../crates/replay-data/src/rows/compatibility.rs) · [Restricted encoder](../../crates/replay-data/src/rows/restricted_changes.rs)

## Identify content and acquisition independently of the recording format

Keep identity types and validation below the recording-format crates so gamefile content can identify its inputs without depending on playback codecs. The mod stack is ordered and carries installed-byte hashes. A Workshop entry takes its remote identifier, and a local entry takes its descriptor file name. A missing declared version uses an empty value. A DLC descriptor's declared checksum is distinct from verification of the actual bytes. Require a known coverage policy before treating content as byte-equal. Recorder and collector builds and verification reports belong to individual sessions and do not change the content identity that lets them render together.

Identify a recorded session's acquisition boundary explicitly. `AfterHourlyUpdate` captures after the tick and the observed command batch attached to it. `EndOfHour` captures before the next tick increments the date and includes the commands of the previous hour. The timestamp witnesses use the process creation FILETIME and the session's performance-counter frequency. The recording's capture mode is shared by its sessions and controls which tables are expected. Collector validation errors must use an allocation-free representation inside an acquisition.

Playback derives a country's look from its recorded holder, colour and naming chain, with naming operands in the order of the holder and reached overlords. A flag can depend on the recorded cosmetic tag, original tag and the link selecting it, as well as the ruling party and ideology group. Missing rows and fields stay distinguishable from recorded empty values.

[Identity and sample boundaries](../../crates/replay-identity/src/lib.rs) · [Appearance operands](../../crates/replay-looks/src/lib.rs)
