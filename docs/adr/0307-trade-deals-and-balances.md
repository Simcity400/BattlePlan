# 0307. Trade deals and balances

Market agreements, lend-lease accounts, convoy efficiency and resource balance, from the recorded deal rows.

## Keep market progress and lend-lease coverage separate

An hour's market reply uses recorded offers, requests, contracts and agreements for the chosen parties. A missing section carries a named refusal. Keep the listing and agreement structure in the reply and move purchase progress and fuel movement through live cells. Equipment and civilian industry amounts use fixed5, fuel quantities use a denominator of 32768, and shares use thousandths of a percent. Resolve parties by the raw references, canonical slots and tags at the relevant hours. Preserve unattributed rows instead of treating an unresolved party as a different country. Read the naming tables and requested sections first, then the referenced variants, purchase contracts, tokens and states.

The ledger pages the declared `market-events` log. The kind facet selects the relevant request, contract, payment, purchase, delivery or other recorded occurrence. Match a country's seller and receiver facets so buying and selling both count. Preserve a delivery whose amount is unavailable as a refusal. Use the run's newest event on the page to name designs, falling back to the oldest event when necessary. Both parties' names come from the event's own hour.

Lend-lease balance aggregates cumulative equipment and fuel history across raw ids by canonical country or partner slot. A country on the war rosters with no history row has recorded zero amounts. A country absent from the rosters has no proved history. Ranking by a measure's sent plus received, the top cut and the choice of countries are made in the product.

For ended-agreement details, read the agreement's terms and fuel totals at its last held read. Cache the ended rows once per run. A temporary unread interval followed by the same row does not terminate the agreement. Report incomplete schedule or delivery pools by name.

[Market](../../crates/native-economy/src/market.rs) · [Trade](../../crates/native-economy/src/trade.rs)

## Measure trade flows in units delivered or IC paid

A resource deal is struck in civilian factories. The game turns the deal's required factory count into an agreed amount: each factory buys one over the resource's `cic` cost, divided by the relation's trade cost factor and, for a subject trading with its overlord, the overlord's trade cost factor, plus the importer's per-factory trade bonus. Vanilla's `cic` of 0.125 makes this 8 units. Each day it delivers that amount scaled by convoy efficiency. Trade flows show either the daily amount actually delivered, in units, or what the importer gives up for it, in IC. Units are the default. They are the game's own trade quantity, the amount that reaches the importer's stockpile, and they need no input beyond the deal.

IC uses the factories assigned to the deal, because the importer pays with these and loses their output, rather than those it requires. A civilian factory's daily output is `NProduction.BASE_FACTORY_SPEED`, raised toward `POWERED_FACTORY_SPEED` by the importer's power share times one plus its out-of-power impact modifier, clamped at zero. This uses the same blend as military factories. Both defines come from the recording's content, so a mod's speeds apply. The power share and modifier come from the importer's `CountryProductionModifiers` row at the hour. Factory output modifiers act only on military and naval lines. Construction speed modifiers scale progress on a particular building in a particular state, which a trade deal never names. Neither prices trade. Consumer goods reduce the number of free factories but leave each factory's output unchanged. A missing define, an importer without a modifier row, or unrecorded factories leaves the IC figure not recorded and names why. A deal with no assigned factories costs nothing.

## Convoy health reports only recorded evidence

Regional efficiency uses a country prefix in its row key. Resource deals and convoy clients carry the country in a column instead. Index each run once by the row handle and the hours it names an importer, exporter or receiving country. Cut the history reads to those spans so a reused handle, changed importer, or branch gap does not contribute the prior owner's data. Resolve raw country reference and tag changes at the hours they apply. The history helpers use sorted, disjoint spans when clipping runs or finding the uncovered intervals.

The game multiplies the two fixed5 trade efficiency factors at a denominator of 100,000 with truncation toward zero. Compute the product in a widened type and leave it unavailable when a needed factor is unrecorded or the row is absent. Lend-lease convoy clients use category 4 and offer only the bad-route flag and assigned and required convoys. The dashboard has no numeric efficiency for those clients. The availability in the reply distinguishes a complete read with no matching row from an incomplete or missing read. Neither case invents an efficiency value.

Resolve strategic-region labels from recorded content, reporting an unnamed region by its reason. Resource tokens are keyed by native index and come from the timeline's last hour. An unspecified filter requests all recorded resources.

## Align resource bars with the recorded pools

The balance reply supplies resource identities and presentation order. Fixed5 pool values and the delivered amount of each deal arrive in live cells keyed by native resource index or deal handle. Supply adds domestic production, receipts from subjects and imports. Demand takes project and line needs, transfers to the overlord and the export reserve. Net is what remains after projects less line need. Sort displayed pools by the requested balance key and use authored resource order to break ties and place resources without a row. A hide-empty request omits both unlisted resources and those with two empty bars.

Read the country's pools and the definitions and token spellings. Deals carry importer and exporter in columns, so use the run's owner index to read the relevant deal keys. Read every deal to select the country's when the index is unavailable. Resolve deal partners at the requested hour. The comparison scale asks for every recorded resource by its own index and uses the longest bar across the requested span. No country-wide key-lifetime scan is needed. Return unheld tag spans at reply level and model each resource's missing hours in that resource's result.

The request-versus-panel fixture compares the same structural result and its live cells at each hour. Market purchase progress, resource values and fuel branch amounts can change while the structural panel reply stays the same.
