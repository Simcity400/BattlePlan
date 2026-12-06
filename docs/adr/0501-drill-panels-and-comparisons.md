# 0501. Drill panels and country comparisons

Drill and detail-window state with date selection, and the followed air and bombing drills and country comparison panels.

## Separate drill state from playback and preserve access to exact parts

Picking a date updates the drill's state while the campaign clock continues independently. A new drill follows playback until it has a date selection. A whole-campaign view with no playhead retains the chosen date. Keep the beside-widget detail window on the same controls and data rules, anchored to its parent widget. Escape closes the surface and restores focus while the drill owns it. [Detail window host](../../ui/src/families/host/DetailWindowHost.tsx) · [Drill state](../../ui/src/charts/drill/drillState.ts)

Keep exact signed part amounts and recorded game or replay labels. Render a separate unexplained row for missing attribution and omit a percentage for an incomplete total. Detail part lists and histories render through the table and time-chart families inside the detail window. [Stability detail](../../ui/src/widgets/stability/stabilityDetailProjection.ts) · [Fuel detail](../../ui/src/widgets/fuel/fuelDetailProjection.ts)

An open follows a known playing head or a date within 45 days of it. Otherwise the chosen date stays pinned. Pinning as a widget copies the campaign, tracks, countries, time, and content scale, selecting the same breakdown through the widget's ordinary Show option. The catalogue and pin action use the same naming rule. Placement considers only the existing layout breakpoints and preserves the intended slot against compaction by moving an adjacent widget out of the way. [Drill state](../../ui/src/charts/drill/drillState.ts)

## Follow the observed hour without rebuilding country panels

Air and bombing drills keep their mounted structure while playback advances. The followed painter reads parts and totals at the clock's current hour, updates the history head, and leaves hours outside the recording empty. A pinned breakdown identifies the country named and flagged by its body at the displayed hour. Other widget headers use the widget's country selection. Headers stop following while their widgets are out of view. Faction headings reread the historical name and render only a change.

Comparison panels keep independent country values and share settings. Group comparisons retain the branch-wide union of members and clip each country's values to its recorded membership. A balance with a country-specific denominator does not offer an aggregate. Diagnostic notes are keyed by slot and named at its displayed hour. An equal note list preserves the previous state, and memoized panel specs keep per-panel dependencies stable across note updates. Selecting a widget campaign uses shared campaign state, which opens each recording once and serves it to every widget and map.

Military air comparisons use the native holder as the series identity. Races and bars can answer from windows carrying earlier totals, while breakdowns, histories and lines read their full span. Followed rows retain a holder that leaves the ranks so it can return without new artwork reads or a render. A top ranking has only nonzero holders. A followed drill changes structure when its holder or ledger completeness changes. Market tables and drills preserve the product's offer, contract and agreement keys and their recorded terms. The occurrence list filters either party, shows newest first and reveals rows at the head as playback reaches them.

Logs and spending panels render a half-open block of hours and reveal rows already mounted ahead. An unrelated render within that block keeps its end. Spending starts a new block before a previously shown row can change, such as on a coverage change or the first day of a month. It preserves unchanged row objects, uses prefix sums for running totals, and requests dates for the mounted and newly drawn rows together so row-measurement reports normally add no request or render. The country column alone depends on arriving names, and each row uses its own recorded date. Held failures remain outside the widget body, so a drill or an early state cannot conceal them.

Air drill · Bombing drill · [Country header](../../ui/src/dashboard/CountryChip.tsx) · Comparisons · [Campaign picker](../../ui/src/dashboard/CampaignPicker.tsx)
