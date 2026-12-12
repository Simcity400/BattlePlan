# 0906. Political and war state

What the recording keeps of political currencies, war goals and rosters, and occupation and raid target scope, and how each is observed.

## Distinguish political mutations, reconciliation and daily inputs

Use performed mutations as the evidence for spending. Both currencies share the observation sequence. The absent requested amount remains unknown. A clamp gets its own reconciliation entry against the observed balance. Completeness is certified per currency and independently of whether an interval contains events. Retain the observed midnight update with its original epoch and day. Fixed5 quantities are signed throughout. Computing the difference in `i128` preserves the result across both endpoints of the incoming signed `i64` balances.

Income components describe one daily net change and do not add mutation rows. Their ordinals preserve repeated relation and industrial organisation sources. A political transition keeps the old ideology independently of old party membership. Its cause comes from actual execution provenance. Election dates carry no cause. Raw country links, character handles and lexical tokens join their owning recorded tables, without reducing reference widths.

Keep fixed5 and Q15 conversions shared between the playback formula and the save oracle. The native gameplay conversion includes saturating and truncating operations. Save formatting of Q15 uses truncation toward zero, which is a separate conversion.

[Political event rows](../../crates/replay-rows-politics/src/politics_rows.rs) · [Fixed-point conversions](../../crates/replay-rows/src/fixed_point.rs)

## Keep owned wars, unused goals and their operands independent

The owned war roster keeps diplomacy vector order and includes retired occurrences. Goal handles retain native order and preserve unresolved entries. Perspective-dependent inputs use the recorded playing or observer country, including the cached subject predicate. Only an acquisition flag equal to one makes the representative's division, factory and subject inputs available. The game-provided default name prefix is recorded as a value. Directional participation ledgers use the owning relation's endpoint order, while each ledger retains its own endpoints. Captured-province first credit is separate from scalar scores, so adding a province does not rewrite the roster. Delivery history includes nonzero values for countries connected to the recorded war rosters, even outside the currently displayed side. The display gate runs at playback. Complete certified absence proves zero within the captured owners' domain.

The serialized country war-goal roster includes goals already attached to wars and keeps expired entries. Only the separate unused-goal roster establishes unused availability. Preserve native occurrence order for goal states, liberation countries, puppet countries, unused goal handles and selected justification states. The containing goal's ordinal identifies every kind other than the unused handles, which use zero. Country and state targets use their low 32 bits and unused goal keys retain full 64-bit handles. Use the recorded content for target terms and duration rules. Declaring a war requires its own action eligibility evidence.

A recorded justification end date takes precedence. Otherwise the displayed completion divides fixed-point remaining cost by the daily rate with half-away-from-zero rounding. This is a display projection with no inference about the next payment. Preserve the raw goal expiry even when the save serializer suppresses the value in the initial year.

[War overview](../../crates/replay-rows-wars/src/war_overview.rs) · [War goal inputs](../../crates/replay-rows-wars/src/wargoals.rs)

## Retain scope inputs and their independent acquisition results

Political runtime scalars share an authenticated acquisition, with six independent refusals. Preserve the packet's historical timestamp rule. The occupation roster includes a member even if its group law is null. Its scope country follows the current retained country identity and a failed read stays unavailable. Persist only the resolved operands of the garrison equipment pool. Strength uses its ordered required amounts. Quantity lookup depends on active identity and archetype lookup takes the first matching signed ID. Pool refusal remains distinct from an observed empty pool.

An occupation target addition keeps the state's native order and any empty localized key. Nonpositive selectors address every country. Hover effects retain already admitted accumulator entries and source order, including zeros. Sources are controller, state, relation and occupied country. A null relation proves zero. Each requested total can independently refuse a read, and source text remains in the capture language.

Raid scope fields keep the stored building type, location and country regardless of the selected source. Preserve each native null marker. The building type determines whether the location identifies a province or state. A provincial building can locate the arrow at its province. Target country is chosen from building, province, state, a resolved leader's captor and leader province in that order. A resolved captor's raw country suppresses fallback even if its word is zero. Target state uses explicit state, province, leader province and building state. A state building requires a positive location. A provincial location needs its state's pointer, where captured null and unreadable remain different.

Route capture keeps the ordered enemy vector with repeats and zero. It does not keep the local selection. The retired preview area's packet was replaced by explicit controller and owner area labels and selected controller nodes. An area's land count must agree with the set of provinces with that label, so storing both is unnecessary. The representative's static index can be read from content. Controller node contacts preserve native list order. A missing representative or contact list at the label is a refusal.

[Political runtime](../../crates/replay-rows-world/src/political_runtime.rs) · [Occupation inputs](../../crates/replay-rows-politics/src/politics_research.rs) · [Raid scope](../../crates/replay-rows-projects/src/raids_projects.rs) · [Route operands](../../crates/replay-rows-world/src/selected_routes.rs)
