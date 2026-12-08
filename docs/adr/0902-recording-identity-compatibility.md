# 0902. Recording identity and compatibility

How recorded identity, content identity and acquisition boundaries are checked, and how table and format versions are admitted or refused by name.

## Keep recording compatibility explicit at the wire boundary

Writers publish the current format. Readers accept the proven compatibility horizon and check container signatures independently of row and spool versions. A changed or retired table is refused by name under the formats for which its contract cannot be read. Byte-boundary information can skip an incompatible row while preserving neighboring fields. A format that predates a required record layout refuses the file by name, including in recovery paths where damaged records can normally be withheld.

Prepared row and value codecs are independent of frame envelopes. Prepared endpoint patches are absolute typed patches. Recording wire deltas apply to their own operands and require the original numeric baseline and range checks. Legacy weather data can retain a temperature pass without a witness when its old checksum occupied those bytes. Current writers require the witness. Checkpoints preserve the missing witness so an unsupported temperature still refuses by name. Weather source words distinguish updated and held, with held clock words allowed only on held rows. Province accumulator keys must be positive, unique and ascending so a search cannot silently miss or select the wrong value. An empty modifier list and a refused read remain distinct.

The recorded identity is checked on write and read. Pre-mode sessions are decoded as full capture because their format recorded all tables and had no mode byte. An unrecognized coverage policy is preserved so the viewer can name it in its refusal. For unit combat references a host packet is bound to the hourly row, while a historical stamp brings its own hour. The codec refuses trailing bytes from retired packet fields.

Map presentation deltas separate the singleton key from the current field mask. The opaque packet length precedes the option tag and fields. Tests keep native null separate from absence in nested launch sources and keep independent literal-zero predecessor fields. An inserted numeric delta starts from zero, and applying it again to an existing extreme value must still honor the decoder's range checks. Direct field serialization and row-level validation have different boundaries, so movement snapshots and deltas still validate the complete row.

Fixtures use field-specific valid key extrema where enum tags leave bit patterns unused. They use current packet and display-step semantics and keep old-only words for historical paths. Truncation tests reuse the result for identical fixture encodings. Character input snapshots and deltas refuse contradictions between a reference and its operands. Current missing data, independently recorded refusals, empty lists, absent legacy fields, false settings and recorded zeros stay separate. Country appearance tests also keep exact floating-point bit patterns, including NaNs, signs of zero and infinities, and preserve the independent cosmetic color and appended 2D culture fields.

Present combat hover inputs follow the retired side parts and store detail at display precision while preserving the no-progress sentinel and exact operands needed by CAS. Current rows prefer those inputs and older ones may still supply CAS operands through historical side parts. A field-local refused input does not become an empty breakdown. Division status and panel statistics keep independent layouts so panel values do not consume room reserved for movement operands. An unjoined member can supply its own copied combat values, and it otherwise needs a division row to resolve them. Native order and repeats in movement speed keys are preserved. Naval base lists use their full native length and order. Sparse arrays preserve that length while omitting zero runs. A gap in the array is a recorded zero, and an index beyond its count has no entry.

[Format admission](../../crates/replay-data/src/format.rs) · [Recorded identity](../../crates/replay-data/src/identity.rs) · [Prepared checkpoints](../../crates/replay-data/src/checkpoint.rs) · [Weather compatibility fixtures](../../crates/replay-data/src/extended_rows/naval_weather/tests.rs) · [Unit combat reference fixtures](../../crates/replay-data/src/extended_rows/unit_combat_references/tests.rs)

## Keep table identity, framing and admission independent

The table registry binds a table's wire ID, row type and operation descriptor. Wire IDs are positions in the original registry. Append new tables after the entire registry, including the derived entries, and keep retired IDs as tombstones. Playback indexes the tables densely without relying on a key's wire width. The registry golden records the complete ordered ID, name, key width and field sequence. The test compares it line by line because a Windows checkout can provide CRLF.

The compatibility catalogue records the first proven format for each table, nested record and framing kind. Its audited baseline is #302, with #323, #325, #328, #341 and #343 checked against the baseline through row and typed codec changes. A table established at the proven horizon can be older. Changes below the horizon do not participate in reader admission. Table lifetimes and frame framing versions advance independently. Common catalogue passes must retain a later field, layout or attribution that another pass already declared.

Each historical read uses its own recorded field count and nested format. A field appended in an admissible layout is missing in older captures. A raw or opaque suffix that has no missing representation requires whole-layout admission. Whole-field tombstones retain their original framing, and a nested retirement is interpreted using the nested record's source format. Skipping an incompatible row checks only the framing already proven for that format, including opaque byte lengths, without constructing today's row from it. Retired tables keep their framing for discard and are reported by name. File-level framing failure withholds the entire affected block.

### Historical cases

The format numbers below are row formats: the version each spool record carries, admitted from 91. They apply where rows are decoded at their recorded row format. They are not a promise that old published files open: a published recording is always an `H4COLUMN` file of format 19 or later, written at the current row format, and older published containers are refused by name ([1418](1418-recording-cutover-and-form-cache.md)).

- The initial exact combat scalar aliases and province and factory-efficiency aliases were superseded by private-copy aliases without keeping their public markers. Private display aliases keep a literal value when there is no recorded exact demand. An alias can leave a table's prefix unchanged while a later daily cadence changes its meaning.
- The supply footer is recorded at display precision. Row formats 99–101 stored exact amounts, and rows at those formats still decode unscaled. Two provisional format-102 cases held the former tombstone's empty payload or exact amounts before the retirement. The former is missing. The latter is scaled to native units at the specified step. Neither provisional encoding shipped. The restored field can re-emit a historical tombstone byte for byte when a reader works through finalization. An ordinary missing field still cannot be written as a restored tombstone.
- The nested naval discriminator for a native null preserves the historical unavailable/list boundary. The mission layout includes its raw spotting suffix, and shared immutable headquarters membership keeps the owned-value framing.
- ResearchTechnologies changed key meaning at the same key width. The historical five-field payload still has enough framing to skip safely. Wing naming changed the meaning of an existing packed family. Movement terms added army and attack speed to the `combat` payload.
- Directed wars switched to derivation from the hour's WarRelations in provisional row format 102. Spool captures with a witnessed packet still answer from it when their layout admits it. Withholding that field leaves the containing table's framing readable.
- Row format 135 appends the raid air menu and the AirCombatRecord equipment suffix. The older RaidAirScores layout predating format 104 is still refused. Row formats 137 and 142 append fields without moving layout refusal boundaries. Hourly hosts that stopped writing the read hour keep their table framing and interpret the changed nested packet using its source format.
- The split reserved transport tables and nearest-cache tables were introduced and retired within their provisional formats. No published build wrote them. Older arrival-time, attrition, selected-attack and transport tables had actual payloads, which the catalogue can discard by name. The retired hover modifier tables and `OwnedWargoals` were retained only for tooltip paths. AirRegionCombat combines the retired air-region history and damage sources.
- LandCombatDivisionModifiers keeps ordered entries per combat, side and member. The old per-side member list retains its opaque framing as a tombstone. Older combat side operands used for CAS keep their historical anti-air and prevented lanes. Current encodings read organisation loss from the sum, using the same wrapping addition as the 24 native samples. The marked committed count distinguishes the sum layout from the historical count and sample sequence.
- EquipmentDestruction's signed net amounts retain historical positive values. Missing appended fields remain missing. The equipment-loss log variants that can rewrite rows or insert a key a second time remain state.

### Complete rows and updates

An append-only log row is complete on first publication, and its key appears once in a run. The recorder can track a count per log. A forgotten entry is carried by the log's own stream. The observed 13-year fixture separated true logs from state by writes after insertion, row changes and reinserts. The measures below retain the evidence supporting the state entries. LandEventCoverage, MapEvents and EventFeedHistory overwrite their single row each hour.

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

Province victory points retain their position after the three legacy owner, controller and state words. The witnesses for attack operands can be absent in current rows without losing the recorded operands that an older row held. Area labels, null areas, refused labels or operands, and a complete empty contact list remain distinct on the wire. Battle sound snapshots retain coordinate bits, repeated members, and their order so a movement can change only its affected fields. The historical six-field weather fixture independently records snow, permanent snow, two display bytes, temperature at the row's hour and raw mud in little-endian order.

A row's codec owns its field order and missing mask. The table declares top-level field gaps, and each nested value type declares its own gaps. Inspection borrows typed rows through the registry. Wire walkers check counts, masks and framing without decoding row values. Only canonical delta encodings are admitted, so re-encoding a read yields the same bytes. Validating borrowed changes checks their recorded fields before reconstruction performs typed nested operations and baseline arithmetic. The encoder validates replacement types, indices and unchanged keys before any table can change its baseline. Installation returns the displaced rows so the writer can recycle their storage. Full row enumerations share unwind cleanup across variants, which avoids expanding every pairing.

For a table known complete outside a supplied key set, the restricted encoder visits only ascending changed rows and keys, and compares equal rows exactly as the whole-table encoder does. Its notes of encoder-written spans are canonical by construction. Reconstruction may borrow those spans without reparsing them. The regression fixtures compare resulting bytes, deletions and decoded changes against the full-table path and check that an out-of-domain row is refused.

Historical goldens assemble the bytes independently of today's encoders. In the published 18-field arrival snapshot, the opaque fields at positions 5 and 14 through 16 have a byte-length envelope separate from the vector element count. The scalar sequence begins with speed modifier, base, optional organisation, optional fuel and current speed. After the terrain vector come fort, snow, river and leader terms, class, three optional rail terms, the three opaque lists and the sample hour. This fixture establishes enough framing to discard the retired rows. The division status mask cost test isolates the third mask byte across 24 synthetic hours while preserving every other encoded byte. Sparse loss fixtures exercise synthetic country counts beyond vanilla.

Readers communicate named refusals using a plain-language table or field name. A field reason includes its owning table in the same terms.

[Registry and updates](../../crates/replay-data/src/rows.rs) · [Compatibility catalogue](../../crates/replay-data/src/rows/compatibility.rs) · [Restricted encoder](../../crates/replay-data/src/rows/restricted_changes.rs)

## Identify content and acquisition independently of the recording format

Keep identity types and validation below the recording-format crates so gamefile content can identify its inputs without depending on playback codecs. The mod stack is ordered and carries installed-byte hashes. A Workshop entry takes its remote identifier, and a local entry takes its descriptor file name. A missing declared version uses an empty value. A DLC descriptor's declared checksum is distinct from verification of the actual bytes. Require a known coverage policy before treating content as byte-equal. Recorder and collector builds and verification reports belong to individual sessions and do not change the content identity that lets them render together.

Identify a recorded session's acquisition boundary explicitly. `AfterHourlyUpdate` captures after the tick and the observed command batch attached to it. `EndOfHour` captures before the next tick increments the date and includes the commands of the previous hour. The timestamp witnesses use the process creation FILETIME and the session's performance-counter frequency. The recording's capture mode is shared by its sessions and controls which tables are expected. Collector validation errors must use an allocation-free representation inside an acquisition.

Playback derives a country's look from its recorded holder, colour and naming chain, with naming operands in the order of the holder and reached overlords. A flag can depend on the recorded cosmetic tag, original tag and the link selecting it, as well as the ruling party and ideology group. Missing rows and fields stay distinguishable from recorded empty values.

[Identity and sample boundaries](../../crates/replay-identity/src/lib.rs) · [Appearance operands](../../crates/replay-looks/src/lib.rs)
