# 0902. Panel results and research

Recorded operands and evidence behind panel results such as flags, stability, war support, command power and research.

## Keep the evidence behind power, research and stability results

Payment totals distinguish recurring native-day records from one-off balance changes. The first read describes holdings at the run's start. Accumulate changes after it. Close a daily cost when its open day ends and close gains when the next daily application arrives. Preserve payments, unknown charges, uncovered entries, realized signed moves, latest native and read identities and the lag of an observed daily payment. Daily credits and nonpayment balance moves have separate counts. The gains row keeps actual gain, amount clipped by the cap and uncovered applications. Only cumulative measures carry. An amount that leaves i64 stays unknown. Observed balance drops are independent log rows, keyed by currency, raw owner and read hour.

Payment items are numbered in first-observed order by recorded typed operands, currency, kind, cause and cost component. They keep the first payment witness, including epoch and sequence or cost ordinal. Ability upkeep shares an item. Open native-day parts classify against recorded content and show only over continuous coverage beginning at midnight. Balance changes are immediate, and a published daily item is the day's latest witnessed cost. Command-power hold allocations keep both hashes and the first operand set. Drop the allocation set on a discontinuity, unmatched refund, unknown or zero native total, or a held sum above the total. Coverage tracks reasons and the first continuous hour by currency, independently from daily-cost mismatch and unmatched gain flags.

Research assignments follow an exact definition occurrence in each holder's slot at its supplying reads. Lane zero holds the most recent assignment, with additional lanes only for older assignments awaiting evidence of completion. A late completion can settle an earlier lane. A discontinuity can end coverage with no known outcome. Explicit holder and slot coverage rows live through hours covered by a supplying read. Experience daily changes need an input read exactly 24 hours earlier on a continuous branch. Gross gains independently need all 24 complete hourly intervals. The run's game-score parts keep fixed5 values or a reason with each unavailable component.

Compute stability and war support from the native sliced operands, and join the current command-power row when the calculation uses its allocation. Stability detail reports each formula term, modifier line, unpaired remainder and clamp so the displayed total can be checked. Unknown terms or line coverage withhold the parts. If the total is complete, an absent part is zero. Source identity retains script token, proved definition and scope and relevant character operands at the first read. An unpaired line keeps the label under the recorded language, or records the original bytes with a display refusal. Threat totals accumulate the recorded country contributions before the display clamp. Threat events identify a source by both raw references, date, reason and occurrence among equals. Entries mark an appearance, change or drop after the baseline. A drop without a current link can retain the last resolved slot and native ordinal.

[Derived evidence schemas](../../crates/replay-rows-derived/src/lib.rs)

## Reproduce panel and flag results from recorded operands

Flag selection uses a country's tag, cosmetic tag, original-or-own tag and ruling ideology group. Selection resolves a playing or observed country's reference through the recorded country links, then uses the last country row at the canonical slot. The appearance and ruling party belong to that object and are shared across aliases. A non-positive reference names no object. An empty cosmetic tag means no cosmetic override, and an empty ideology group token is still a group. A missing exact original tag withholds just that part of the lookup, preserving the other operands. A recorded name tag cannot stand in for that exact suffix. The recorder and app resolve these keys through the content stack while the collector supplies committed rows.

Stability and war support reproduce the game's fixed-point operations. The popularity term uses wrapping multiplication and retains the game's overflow sentinel for parity. The interception term sums, converts to Q15, scales, converts to fixed5 and then clamps to the impact. Maximum command power uses the same frame's command-power row for the maximum, multiplier and allocation. Without that row these operands are unavailable. The displayed value subtracts allocated power, and its reported terms are operands of the calculation.

Intelligence ranges operate on recorded truth in Q15, recorded intelligence and the applicable content. They are independent of panel state, local selection and a captured caption. Fixed5 square root converges using integer arithmetic because floating-point rounding can move a displayed endpoint across an integer. An exact path needs neither the monthly jitter seed nor its unused spread define. Counts round Q15 bounds and keep the signed low 32 bits. Fuel keeps the Q15 bounds. A zero quantity can be available.

[Flag operands](../../crates/replay-data/src/country_flags.rs) · [Stability arithmetic](../../crates/replay-data/src/country_stability.rs) · [Intelligence ranges](../../crates/replay-data/src/intel_estimates.rs)

## Reconstruct research from the exact observed slot and definition

Research inputs and applied bonuses use the owner's slice hour and the slot's exact technology. Repeated handles make the template occurrence essential. Historical rows with no occurrence cannot select among repeats. For the indexed technology table, nonzero applied-bonus count admits the instance to the save. An empty read leaves the keyed definition inventory unchanged. A complete nonempty read replaces it, and a partial read replaces its own keys. Definition keys have no owner or separate read hour.

Keep arithmetic operands in their stored representation so analytics applies eligibility, clamping and aggregation. Shared country inputs use the maximum slot index. Other ordinals resolve within their owner and slot. Topic and source records keep native cached values, exact category strings, feature metadata and loaded defines. For the multiplexed records, interpret their operands by kind.

| Research modifier kind | Operand meaning |
| --- | --- |
| Sharing group | Base and country bonus, member count, native group id and group token |
| Sharing member | Current level and template maximum, group ordinal and raw member reference. Keep each roster occurrence |
| Missing sharing member | Member identity and template maximum of an absent technology instance |
| Sharing predecessor | Native classifier and member ordinal. An empty set stays empty |
| Sharing filter and category | Category hash and exact string. Filters also carry group ordinal |
| Sharing doctrine | Native doctrine byte. A nonzero value bypasses member and category dependencies |
| Sharing roster | A header with raw −1 and count equal to roster length witnesses the country-wide read. Following rows retain native group ids, including duplicates |
| Scientist and scientist category | Selected category count, and the cached category value and category identity. An absent cached category is zero |
| Modifier metadata | Definition flags, native feature-eligibility flags, feature selector and modified-value ordinal |
| Grant counter | A signed next id in the inventory scope at maximum slot index minus one. Its presence witnesses the complete, possibly empty inventory |
| Speed and cost grants | Grant id bits, native roster ordinal and stored name. Speed and ahead reduction are fixed5. The cost grant holds fixed5 cost reduction and zero auxiliary value |
| Grant uses | Signed uses and active claims, with the cost-grant flag and grant id. Cost grants have zero claims |
| Grant technology and category | The grant's id and kind and the linked token. Technology entries also hold exact template index. Retain ordered occurrences, including duplicates |

[Research row codecs](../../crates/replay-rows-politics/src/schema.rs)
