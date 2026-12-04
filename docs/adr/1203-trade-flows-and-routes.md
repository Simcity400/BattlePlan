# 1203. Trade flows and routes

Trade flow ribbons and their drill-downs in the dashboard, and the trade routes drawn for the viewed country on the map, identified by native holders and recorded coverage.

## Keep trade measures exact and date their holder and coverage evidence

Each ribbon represents one resource between an ordered seller and buyer. Read dated native aliases from the recording's identity census. Preserve native holder keys when a country changes tag or another country reuses one. Reject numeric runs that conflict with the census or cross a missing identity witness. An absent present alias can fall back to its latest supplying census observation. Never borrow a future alias. Scope's end or ever-membership chooses holders before including their histories. Hourly membership clips each side to confirmed membership dates. A Between filter needs both holders in scope. Resource colors use full content order even when the chart is filtered. Native country colors reserve slots for a whole recorded census independent of diagram ranks and request order, and update a shared correction after all chunks answer. An unknown color is drawn neutrally. A pending push can carry a color only within the same recorded holder, alias and stretch.

Use exact fixed-point integers for labels and calculations. Floating geometry does not set displayed amounts. A daily amount held 24 hours delivers that amount once. Divide each flow's integrated amount by its own traded duration for a daily average, then combine the exact fractions before rounding. Read whether any convoy was assigned, required or used, and whether any factories were paid from the exact sums. A recorded zero delivery keeps the deal and its identity. Only positive flows create geometry. Measure current terms at the selected hour and cumulative terms over the shown interval. Unknown hours and unattributed flows are separate from no deals. Cumulative measures keep recorded earlier contributions and report missing coverage. Hourly group membership gaps exclude those hours and report their absence. An empty current roster cannot explain away missing earlier membership.

The diagram keeps one scale for a campaign and scope. Compute the largest simultaneous positive total for current amounts, or a conservative sum of the flows' individual peaks for running totals and averages. Check run boundaries since an average can peak between sampled values. Negative corrections never lower the necessary scale. Hold a prior scale during an extent read only for the same scope. Keep node order tied to full-window holder rank and ribbon order tied to their counterparties. Make room for the sum of edges past the visible node limit. A single extra country remains identifiable. For a country history, stack positive bands by resource and draw imports below zero, exports above it. A full-country drill may need a separate request using the holder's aliases when the diagram reply did not include all its trade.

The React view advances at the look-grid step and paints amounts at the playback head. Request names, flags and colors on the look grid, with partner rows' labels requested only while mounted. A pinned drill uses its own date. A followed trade and market detail paints live values as appropriate without making a request on every clock step. The keyboard and labels open the same drill, and the screen-reader description identifies the largest ribbons. Window replies keep order by resource and dated native holder, join adjacent observations only with identical terms and tags, and reindex the shared aliases consistently.

Trade data · Trade colors · Whole-country trade · Trade widget

## Preserve trade coverage and country identity in drill-downs

Trade history is read in bounded windows and joined after all windows arrive. The read extent belongs to the branch or the saved widget range, so moving the playhead does not request the history again. Narrow country choices request every recorded tag of their native holders. Hourly groups further restrict those flows to the hours with recorded membership. Resource choices use the recorded catalogue, with one entry per token.

A drill holds the native countries selected in the diagram. The Other group includes all holders outside the displayed cohort, including idle holders and signed corrections, while a single-country drill reads that holder's purchases and sales. A pinned drill retains the history and accumulation origin as branch-relative offsets. Opening it starts at the displayed hour. Selecting Follow resumes the dashboard clock. The header resolves the holder from the selection and its recorded identity history, so tag reuse cannot relabel a pinned drill.

Within recorded coverage, a missing deal is a known zero. Missing deal, catalogue or membership coverage breaks the history. Cumulative totals retain earlier recorded trade across the gap. Bar and hover values use the original signed amounts, while filled geometry displays positive values. A zero crossing is a sweep boundary, which lets the display clamp the curve without changing selected values.

The geometry uses native run prefixes and a scalar stack guide. Totals are linear between run boundaries and zero crossings. For averages, grouping denominators lets the sweep combine changing terms and carry constant terms without evaluating each ratio at each boundary. An envelope of per-flow peaks bounds interior rises, including the first positive interval before the origin hour. The chart uses interval bounds to choose visible segments and expands all edges only at the endpoints emitted by pixel thinning. Exact values at a selected hour come from the original prefixes.

Trade queries · Drill data

## Draw trade routes from recorded clients and content geometry

The viewer draws the viewed country's routes using the same mode gates as the game. Resolve references to a canonical country slot before testing equality. A zero reference has no country. Keep native list order for the routes and native exchange ordinals for displacement, even when recording rows were sorted by a different key.

| Layer | Recorded client | Route kinds | Convoys |
| --- | --- | --- | --- |
| Production | The country's own resource origins | Naval | Yes |
| Supply transfers | The country's supply transfer clients | Land and naval | Yes |
| Exports and imports | The country as exporter or importer | Land and naval | Yes |
| Lend-lease given and received | The country as giver or receiver | Naval | Yes |
| Market bought and sold | The country as buyer or seller | Land and naval | No |

Select the first native market contract with the same route kind and ordered endpoint states. Ignore country identity, port provinces and caches for grouping. A bad result on any grouped contract marks the line bad. Imports and exports use the importer for direction. Lend-lease uses the receiver for direction and the giver for membership. A matching canonical slot for the direction country and route country reverses those lines. The other layers use source-to-destination order.

Use the recorded route's bad flag and the content's colours. On a bad naval route, a sea region below the recorded delivery-efficiency threshold uses the hotspot variant and secondary colour. A region with no entry in the available efficiency table has full delivery efficiency. Each port, crossing and destination keeps its own place in the control sequence. A crossing takes the lesser of its neighboring province variants, so an isolated hotspot does not colour both boundary crossings. Subdivision propagates the greater adjacent variant. Defines supply either HSV or RGBA, and shader conversion preserves alpha.

Route search follows the recorded endpoints and the content's ordered province graph. Naval routes admit the recorded regions and the endpoint regions, while land routes use the recorded states. Restrict neighbors using their recorded permissions and refuse a crossing whose permission cannot be established. Keep frontier tie order and replace a predecessor only on a strictly lower cost. Use port positions for port land provinces, ordinary positions elsewhere, and insert the raw crossing controls before smoothing. A wrapping province-use counter is shared across all layers. Displace repeated controls according to that counter while preserving the initial anchor and all port anchors. The ribbon's scale, texture loop and perpendicular texture coordinates follow the content's arrow style. Empty or refused routes yield a named diagnosis rather than guessed geometry.

Cache route stops only while their inputs agree and drop unused entries after the next build. Repeat a refused search so its reason remains visible. Keep displaced controls for every convoy-carrying line that drew, even when its assigned count is zero. A count-only change can then rebuild the convoys from the recorded origin or client columns without searching or drawing the lines again. The full build resolves the convoy entity on first demand, so a later count-only change must rebuild the lines if it needs a model that was never resolved.

Convoys show only when the mode permits routes, units are shown and the camera is below the unit cutoff. Round the scaled assignment and clamp positive assignments to the authored count range. Resolve the viewed culture's entity before the content's default entity. The recording lacks the native convoy seed and history, so presentation begins from a fresh seed and follows the known motion law. It offsets interior controls by the outgoing segment delta without normalization and keeps the endpoints fixed. Five initial launch attempts check raw three-dimensional sphere overlaps across all active lines. Exact contact does not overlap, and the test uses the stored positions, including across the map wrap. An ended or blocked convoy sleeps for a random fraction of the authored time. A timer at exactly zero stays asleep and a convoy at exactly a segment end advances on the next update.

The Windows presentation counter passes two distinct writable `i64` locals to the synchronous performance-counter calls. Each call writes its scalar output before returning and does not retain the pointer.

[Route layers and retention](../../crates/viewer-unit-models/src/trade_routes.rs) · [Path search and ribbons](../../crates/viewer-unit-models/src/trade_routes/geometry.rs) · [Convoy presentation](../../crates/viewer-unit-models/src/trade_routes/convoys.rs)
