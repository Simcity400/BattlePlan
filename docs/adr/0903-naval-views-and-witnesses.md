# 0903. Naval views and witnesses

Naval metrics, regional naval and air views, and the same-hour witnesses that qualify naval identities.

## Keep naval metrics faithful to their recorded source and ordering

Naval dominance uses the selected design's recorded definition weight, range, speed, carrier size and heavy attack. The strike contribution counts all retained accessible-list occurrences and applies the defined decay. Building counts wrap before their content coefficients, and air bases, radar and naval bases fold in that order. Enemy strike effects multiply raider power before the final bound. The display branch keeps its own text multiplier ordering. The fixed5 saturation guard applies to signed overflow, with native wrapping for intermediate products.

Regional mine vectors borrow each authenticated owner's sorted range and use the witness and final key to locate it. A missing owner stays unavailable even when the regional table is complete. A known owner can prove its sparse missing regions separately.

Naval mission counters combine the relevant roster owner, task force, location, fleet leader and the greatest nonnegative headquarters contribution. Ship weights and counts wrap before the terrain division. Weather reduction is clamped, and an unusable fuel numerator keeps the full native default. Range keeps the native minimum fraction and the second guarded division. The division guard recognizes the two lowest and the highest signed numerator sentinels. Escort efficiency uses the mission fleet's qualifying escort task forces on its exact group range with the mission owner's modifier. Raider efficiency takes qualifying raiders from its fleet and range and the task force's own and combined raiding factors. A regional escort ledger uses only its first registration for each fleet. An empty escort ledger, no escort entry or an invalid maximum convoy count uses the hidden sentinel. Raiding averages its reached registrations. A navy without a presence ring contributes full presence to display, while the raw absence sentinel stays distinct and does not trigger the alert by itself.

NavalSupremacy cached rows belong to their supplying midnight epoch. Control sums use directed owner status, independently of the viewer's explanatory roster. The explanatory group uses the viewer, its allies and family members as a unique set, then counts enemy and blockade occurrences in roster order and applies the minimum floor. The share divides friendly by the wrapping sum and returns zero on a zero denominator. One world can share its admission checks across viewers. A refused diplomacy input may withhold a populated region, while an empty region needs none of those inputs.

Positive faction membership is authenticated in both directions. Country0 may omit itself from its cached faction roster. Consult the target faction roster before a subject pointer. A null faction admits the singleton without a roster read. The positive subject census excludes Country0, so the exact hourly reverse and forward status packets supply those pointers instead. A positive raw alias must first resolve through the recorded links.

Repair selection uses queue occurrence order and keeps repeated full ship handles. An assigned selection stops demanding entries after the native result is established. Raw equality includes zero. Other aliases need their canonical links. The model's stored maximum HP has the native minimum of 0.001 HP. Critical damage can qualify an otherwise full-health ship and is required only when that entry reaches the check. A frame and a columnar walk share the same selection rule.

[Dominance operands](../../crates/replay-derive/src/naval_dominance_derive.rs) · [Mission calculations](../../crates/replay-derive/src/naval_mission_derive.rs) · [Mine vectors](../../crates/replay-derive/src/naval_mine_levels.rs) · [Control sides](../../crates/replay-derive/src/naval_region_control.rs) · [Repair selection](../../crates/replay-derive/src/naval_repairs.rs)

## Derive regional views from the recorded memberships and scores

Naval region control is recomputed when any relationship or supremacy input changes. Sum friendly currents over the viewing country's family and enemy currents over countries at war with it. Retain its own current and the pre-floor share inputs so the display can explain its minimum and control threshold from recorded content. A region can provide a common fallback row for viewers without a personal row. All-zero values apply only to a complete table with no applicable row. Refused control and share operands carry their own reasons. An unresolved owner contributing a nonzero current can withhold the viewer's own value.

Air region mission counts preserve registration order. A positive signed mask adds the wing's whole planes to each selected bit, including unnamed bits and zero planes. A negative accumulated count restarts at zero and later additions wrap in native width. A mission with no selected wing keeps unknown, while a complete region with no owner row has no registered wing. Separate projections record actual wing lists by registered region, mission region and air-theatre membership, with distinct coverage.

Daily air score summaries accumulate the last reading of each earlier game day. Keep only changes in current composition and let intervening quiet days take the same value. Owner rows preserve each raw holder and its scores by region. A negative score or an entry that has gone contributes zero. The all-region summary combines owners, while the sides comparison applies its recorded group inputs before taking the friendly score. Persistent rows let a later span recover the sum over its days.

[Derived regional schemas](../../crates/replay-rows-derived/src/lib.rs)

## Qualify naval identities with same-hour witnesses

Air-base registration preserves the order and repetition of the dense country-container vector and authenticates each slot against the indexed registration. Within each registration, the ordered pools partition the existing flattened wing vector; check every range and the final consumed length. The grouping key and the resolved content index have separate meanings. A null singleton has index zero, and resolved definitions name even empty pools. Carrier-only passive fuel values retain separate acquisition outcomes before daily scaling. A failed container packet leaves existing wing and capacity columns usable. A host name read successfully as empty, including for a null or stale host, is distinct from an acquisition failure. Convert exact retained name bytes through the recorded language and UTF-8 guards.

The owner may retain a repair rejoin reference after the destination retires. Resolve it from the same hour's complete task-force census before presenting it. A refit link also stays intact when its destination retires. Resolve it against same-hour refit-production identity and liveness, since daily production values cannot certify that identity. Preserve an unavailable census separately from a complete empty one and treat the native empty work order as zero.

Regional mine rows are sparse. The kind-zero length witness establishes the vector's extent and makes omitted amounts inside it known zero. Without that witness, an omitted index is unknown. Kind-one amounts keep signed fixed5 values.

Patrol inputs use one row per demanded full task-force identity and leave occurrence order and repeats in the mission ledger. A known zero target demands neither chance nor progress. Only a registered raider with a live convoy target reaches the visibility query. A failed query leaves its individual operand unavailable and keeps the ledger row. Standing naval accident reports retain native occurrence order in their keys.

[Carrier registration](../../crates/replay-rows-air/src/carrier_air.rs) · [Repair and refit](../../crates/replay-rows-naval/src/naval_management.rs) · [Mines](../../crates/replay-rows-naval/src/naval_mines.rs) · [Patrol inputs](../../crates/replay-rows-naval/src/naval_patrol.rs)
