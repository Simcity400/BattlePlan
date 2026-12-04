# 0307. Division equipment and history

Division equipment shortfalls, division logs, sightings and career reads in the dashboard.

## Compare division equipment at the division level

The overview reads recorder-derived rows for the requested slot and attribution, with each division's holding already capped at its own need before summing. A drill reads divisions, pools and template needs and repeats the recorder's comparison for the selected division or template. Needed and held archetypes match under ASCII folding. A holding does not imply a specific design requirement. Unclassified holdings stay in a separate bucket. Each type reports need, capped filled amount and its own shortfall. A surplus type can be visible with zero need and shortfall. A negative holding fills none and increases the shortfall. National stock is dated context and never reduces a division's shortfall.

Prefer a division's newly minted equipment rows, then its daily rows while they are within a day of their read. A complete newly minted read can prove an empty pool when neither source has the row. An unread pool shows needs with unknown holdings. A comparison is known only when pool, need and every design's classification are known. A missing country row on a complete overview establishes zero divisions for that attribution. No divisions successfully compared means the shortfall count is unknown. Resolve template needs once per content binding and retain archetype order from the template's first occurrences.

For templates, select every roster-owned entry, including unused templates. Raw owner zero is reserved and does not name a tagged country. Keep authored roster order, with templates missing settings ordered afterward by handle. Counts come from the derived slot, side and template ranges. Base combat width is the recorded sum of sub-unit widths before country and commander modifiers. A failed model read supplies empty grids along with its refusal. A priority outside the designer's content-defined range has no proven name and is refused by value.

[Division equipment](../../crates/dashboard-land/src/products/divisions/equipment.rs) · [Division templates](../../crates/dashboard-land/src/products/divisions/templates.rs) · [Comparison tests](../../crates/dashboard-land/src/products/divisions/tests.rs)

## Resolve division history with recorded operands

The division log indexes recorded sightings, losses and transfers from `division-events`. Each template becomes available at its first recorded event. The tail reports census and removal coverage separately. Baseline divisions are not sightings, and vanished divisions can leave no template operand. Decode a refused opaque cell as unrecorded. For a removal prefer the recorded cause over the disposition, while a sighting carries the first-observed code.

Division attribution selects the census owner or the country hosting the roster, resolving raw references to canonical country slots and the tags at the requested hour. Names and icons come from the recording's facts and the admitted content stack. Prefer the division's own name, otherwise read its template group at its recorded order. A division in training uses the same group rule with the stored name taking priority. A template's literal wins over its localization key, which is interpreted for the template's own country. The icon chooses an available custom index before the priority sub-unit. A visual mod that cannot draw its chosen sprite falls back to the recording's own resolution. Reconstruct the equipment design's full handle from its recorded 32-bit reference before naming it at the frame hour.

Cache division name groups by content binding and icons by their recorded operands. Read and draw outside the shared lock so a slow icon does not block other replies. Return the reason for each unavailable name or piece of art and forward the name-group findings once per reply.

Career ranking uses the history summary's native medal total, independently of the individual awards. Keep career entries in their native order, including repeats, with the summary first. Empty retained award slots establish absence. Use the game's kill counter and leave per-division battles won or fought unavailable. Normalize stored experience by current manpower and read its level from recorded definitions. Exclude intelligence copies. Rank the selected countries by their slots at the hour, name each medal once in first-seen order and use a state's name if a career entry's province has no primary display name.

[Division log](../../crates/dashboard-land/src/products/division_log.rs) · [Division content](../../crates/dashboard-land/src/products/divisions.rs) · [Careers](../../crates/dashboard-land/src/products/divisions/careers.rs) · [Template index test](../../crates/dashboard-land/src/products/division_log/tests.rs)
