# 0804. Territory and occupation

Owned, controlled and occupied places and their totals, derived from recorded ownership and compared with the save's omission rules.

## Preserve territory and threat attribution across recording changes

Owned and controlled places credit their respective resolved holder. An occupied place credits the controller only when both countries are known and differ. Zero represents land no country holds. An unresolved link withholds the affected measures for every holder. The world-owned and world-controlled counts include every place independently of country links. Area comes from the recorded map, and absence of an area's value withholds that measure for any applicable sum involving the province. [Territory writer](../../crates/recorder-derive-world/src/territory.rs)

Regional territory uses the same ownership rule and adds entire province counts, victory points and areas. State totals instead sum exact fractions, using each state's roster of provinces. Provinces that lack a single matching region and states that lack any province go into the no-region bucket. A fraction with a reduced denominator outside the representable range withholds the state total. Inserted, deleted or reassigned provinces change the denominators and require a full rebuild even though other place changes can apply incrementally. A resume also rebuilds the attribution indexes from recorded tables. [Regional writer](../../crates/recorder-derive-world/src/territory_regions.rs)

`ThreatTotals` adds every country's contribution before the cap on displayed world tension. It includes negative values and withholds the sum if any contribution is unknown. The separate `ThreatEvents` writer establishes a baseline for the first read and after a gap. The source list compacts, so positions alone cannot identify events. A source's country pair, date, reason and ordinal among equal sources identify it without misreading a position change as a new listing. An event retains the source's resolved country when it was listed. It lives at the hour it was witnessed, and a resume reads the commit hour to recover the baseline without duplicating those events. [Threat total](../../crates/recorder-derive-politics/src/threat_totals.rs) · [Threat events](../../crates/recorder-derive-politics/src/threats.rs)

## Attribute hourly country totals from recorded ownership

Several writers derive country totals incrementally from the current recording tables. They rebuild their indexes after a resume or a discontinuity because a delta alone cannot establish a baseline. A change to country identities, attribution or the completeness of a required table also invalidates the affected indexes. These writers keep their durable state in their output and input tables, so a resumed run can match an uninterrupted one without serializing the indexes.

Navy and nuclear totals: [0802-force-derivation.md](0802-force-derivation.md#navy).

### Occupation

`OccupierTotals` assigns actively resistant states with a positive occupied-country reference to the state's controller. It uses the game's wrapping fixed5 sums so the query can divide each sum by the state count. An unresolved controller or absent state makes the sums and counts unknown for all occupiers. Held states are the union of occupied and garrisoned states. An incomplete garrison read falls back to the observed occupied states, and `held_complete` requires a known garrison for each occupied state. Effective occupation law stays in the query because its triggers must be evaluated there. [Occupation writer](../../crates/recorder-derive-world/src/occupation.rs)

## Interpret jurisdiction and rosters under the save's omission rules

Province names and state names are gated by the stored length, and their written prefix can be empty after first-NUL serialization. Province owners are inferred from states because the province record has no owner field. An explicitly saved controller can compare directly. The province serializer omits signed nonpositive controllers and the loader supplies an omitted controller from its owner. A state's serializer omits a controller when its raw or canonical identity equals the positive owner's, and it can explicitly write zero. These rules compare the projection and preserve the stored identities. [Core oracle](../../crates/recorder-oracle-core/src/core.rs) · [Country rosters](../../crates/recorder-oracle-country-rosters/src/country_rosters.rs)

The state category resolves through the recorded dictionary using the lexer's case fold. Contested owners compare in stored order. A positive population requires the saved manpower pool and its total. An omitted pool can establish only that the population is nonpositive. Railway fraction compares healthy infrastructure to the base maximum selected by a positive province cap, then a positive state cap, then the signed recorded define. State stockpiles apply native per-row clamps in saved order. [Core comparison regressions](../../crates/recorder-oracle-core/src/core/nonpositive_state_tests.rs)

Boundary counters are witnesses of possible intervening work. Equality does not establish that the frame was synchronized with the save and a counter difference does not excuse a field difference. The command reports the assumed refresh boundary, since the frame does not record it. An increase is consistent with a frame following the save. Reload, counter wrap and a frame preceding the save can cause regression. [Boundary counter check](../../crates/recorder-oracle-core/src/core.rs)

Country roster comparisons retain the serialized order and duplicates. Leader, advisor and operative roles use their applicable raw rosters, with an operative fallback independent of military roles. Runtime limitations are reported even when a positive saved-country join is missing. Portrait scopes must match the independent saved selection as well as each other, so shared omissions cannot certify an absent leader. [Country roster checks](../../crates/recorder-oracle-country-rosters/src/country_rosters.rs) · [Portrait witnesses](../../crates/recorder-oracle-counters/src/counters.rs)
