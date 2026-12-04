# 1202. Resource and fuel accounting

Resource pool balances with their supply, demand and game net, and the fuel tank, daily accounting and projected demand views.

## Keep resource pools, counterparties and the game net distinct

Supply consists of domestic output, receipts from subjects and imports. Demand covers special projects, production lines, exports and amounts sent to the overlord. The headline net is the game's own surplus or deficit, which deducts production lines from what remains after special projects. Keep the recorded signed contributions for the balance and display demand as positive needs in its own group. Supply and demand bar length sums absolute widths, so a negative component still draws. In a net breakdown, keep the game rounding remainder as its own contribution. Use recorded fixed-point amounts and name unavailable live cells with their reason.

The bars use the product's ranking order and paint amounts and missing notices from live cells. Time series come from declared tiles, while chip values read head live cells. One resource selection can name several declarations of the same token. Count Automatic as one choice, and check how many declarations actually draw separately. Resolve repeated token names with a numbered suffix. Before a choice has been made, default to the resource with the longest campaign bar. The drill uses its own product and clock or pin, including for deals and displayed pools.

The recorded counterparties remain reachable past a fixed viewport height. Name only mounted deal rows, and calculate totals and scale from all deals. Notice, delivery count and amount may have different recorded coverage. Unknown delivery prevents a confirmed total. Tooltips show the largest deals that fit and group the rest in a remainder. A refusal to read deals means neither named partners nor an inferred remainder. Keep every shown resource's net in the fallback for a cramped tooltip.

Resource data · Balance widget · Deals view

## Separate fuel quantities, daily accounting and projected demand

The tank uses native quantity units, while gain and demand amounts use fixed-five units. Daily accounting retains the product of both scales so it can show every recorded digit. Widget precision changes labels only, never amounts, ordering, chart shares or totals. A receipt or projected rate for one consumer remains exact. The by-branch view distinguishes requested fuel, received fuel and a share of the request. A read with no request leaves a gap in the share series.

The day-accounting detail shows the recorded sources of gains and consumers of burn. Incoming lend-lease has its own chart. A selected recipient uses a bounded detail window and stays attached to the country instance and branch it was picked in. Current projected demand comes from the demand packs, which describe divisions, task forces and air wings and the army, fleet or air-base links selecting them. A group's aggregate establishes a total only when the readings cover every consumer in it. The demand history splits where a consumer cannot be read. While following a playing clock, the overview uses the pushed family totals and prepares the individual list for the reached read when playback stops. This avoids issuing a destructive refresh of the list on each playing hour.

The playback charts draw details from held day series and read detailed hover values at explicit days. A detail range only changes its reading windows when it reaches another window. Draw binned daily bars over their bucket width rather than placing a falsely exact maximum dot at the bucket's first hour. Where the day's strip is unavailable, use its reason without a drawn baseline crossing the text.

[Fuel widget](../../ui/src/widgets/fuel/FuelWidget.tsx) · [Fuel scales and accounting](../../ui/src/widgets/fuel/fuelData.ts) · [Demand hierarchy](../../ui/src/widgets/fuel/fuelConsumption.ts) · [Consumption detail](../../ui/src/widgets/fuel/FuelConsumptionBreakdown.tsx)
