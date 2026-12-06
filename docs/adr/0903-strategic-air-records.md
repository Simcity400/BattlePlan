# 0903. Strategic air records

Retained air combat records and the strategic air sides composed from recorded scores.

## Reconstruct retained air combat from the last witnessed daily visit

The collector reads a holder's ordered own and foreign air-combat vectors. A daily pass can prune them between reads. At a midnight sample the pass already used the newly reached hour. It subtracts the loaded signed timeout with wrapping 32-bit arithmetic and removes only the leading run older than the cutoff. A later out-of-order record remains after the first kept record.

For each holder, use the latest pass after the branch's first sample whose roster included the container country. Earlier passes are subsumed by the later cutoff. A pass after that country's last visit leaves the holder alone. AirDailyRoster provides the eligibility on each side of the tick. If those reads disagree, whether the pass visited the country is unknown. A recorded holder with no visiting pass retains its stored vectors. A caller without this roster proof cannot assume the current daily pass pruned a country without a state.

Cap the replay pruning cutoff at the pass hour because a negative timeout can move the native cutoff past that hour. The pass could remove pre-existing records, but it cannot have seen a record created after it. Applying this capped cutoff to either a pre-pass or post-pass row reproduces the retained sequence without reading live memory.

The strategic-air damage grids scan newest records first and stop at the first too-old record. Each matching record must overlap the selected mission mask and match the classification byte. The view scans one side's vector and damage channel, then the other side's counterpart, in that order. Wrapping per-cause totals preserve the native arithmetic. After each scan, a positive sum of plane high-water marks renormalizes cause 3 to its fixed5 ratio, including the sentinel results. A subsequent scan can renormalize it again. A cause outside the eleven entries refuses the result. In presentation, cause 4 includes cause 9, and cause 9 receives no separate line. The air grid selects its unclassified mission group. The ground grid combines classified mission groups in native order with the side-specific selected causes.

[Air combat retention and totals](../../crates/replay-derive/src/air_region_derive.rs)

## Keep strategic air sides anchored to historical participation

The recording has bilateral war participation. Distinct shared enemies establish that groups fight alongside one another. Merge those allied groups before placing lone countries or reading scores, and prevent a merge when any members are directly hostile. An enemy of a lone country already assigned to a side cannot join it. Lone-country ties count the enemies a side leader also fights and then take the numeric faction anchor. A faction's first eligible leader follows recorded order. Duplicate faction membership cannot supply a reliable partition, and an unobserved roster or unresolved member withholds assignment.

Side identity follows historical ally components and earliest recorded war participation, with numeric ID or tag as the deterministic tie-breaker. A later low-ID ally cannot displace an established anchor. When an anchor is present, the historical identity stays with its side. If the anchor leaves, the surviving earliest participant takes it, which lets a lone remnant keep the same key. Indexed interval queries read only group runs active at the selected hour. The hostility index maintains neighbours on current component roots so a failed merge is cheap, and a successful merge only moves the smaller component's neighbours.

Composition stores the identity of a supplying row instead of baking a score into the derived cell. The recorded region owns the value. A read distinguishes unavailable data, a country without a strategic-air object and known zero. A side with a leader demands the leader's scores. Leaderless groups consider their members. A cell carries each scoring side's place, its supplying country and that country's raw row key. The fallback and region cells use stable roster places. The recorder's daily composition and the dashboard share the same selection logic.

[Side assignment](../../crates/game-base/src/air_superiority/assignment.rs) · [Air-score composition](../../crates/game-base/src/air_superiority/compose.rs)
