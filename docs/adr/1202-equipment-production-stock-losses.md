# 1202. Equipment production, stockpile and losses

The equipment production race and lines, the stockpile against need and availability, and loss history coverage, each read against the displayed hour.

## Hold production windows during playback

Equipment production is fetched in hour windows. The race prepares the visible window and the next one during playback. The line view prepares the windows in view. Both read the playhead from prepared data. The race repaints values, order and date while its set of rows is stable. Paused seeks still update the displayed hour when the rows are unchanged. Detail reads follow explicitly hovered or chosen hours, so holding a tooltip never asks per playing hour.

Top-N countries are ranked at the paused or sought hour and held while playing. Ranking at the branch end would select countries by their future output in an earlier race. Unknown values remain gaps and are ineligible for ranking. A continuous equal-value run can join across a window boundary. A new stretch does not join and unknown runs only join when their reasons agree. The displayed start of a cumulative total follows the latest observation that started it.

Units default to the most delivered type and are never summed across types. Industrial capacity is one currency and initially counts all types, so it supports shares and a total. Counts use whole units or fixed-five capacity; a small nonzero capacity is displayed as nonzero. The breakdown stacks either one type's models or all capacity by type, grouping the smaller types. A known total can leave a residual band after the known parts have been summed. A missing total leaves the stack blank. Output with an unrecorded type makes the affected type breakdown unknown even when its known models are complete.

Requests identify the country the drill asked for and names resolve at the selected read. Artwork uses the same dated stockpile artwork lookup as logistics, with a named placeholder for unavailable pictures. The settings escape content keys that cannot be stored verbatim.

[Production lines](../../ui/src/widgets/equipment-produced/equipmentProducedLinesProjection.ts) · [Production race](../../ui/src/widgets/equipment-produced/equipmentProducedRaceProjection.ts) · [Production breakdown](../../ui/src/widgets/equipment-produced/family.tsx)

## Separate stockpile, availability and need

The stockpile and the native logistics write are independent observations. The game computes surplus or shortage for player-controlled countries and a variant never has its own native balance. Read the signed need from the same native available operand and stored balance, preserving signed arithmetic and the native bound. Old ordinary equipment can recover the operand from nonnegative stock. Special availability, including supply vehicles, can differ from stock, so an unobserved operand retains its explicit reason. If it is observed, the table can name both stock and availability.

Observed zeros count toward an existing group. They do not by themselves create rows. A nonzero or unknown variant with unrecorded type could belong to any included type, making type and arm totals unknown. Likewise, a nonzero or unknown unresolved logistics type can belong to any resolved arm. The unresolved arm sums its own members. A listed unresolved type with zero balance and stock may still have unrecorded availability, so its zeros cannot establish zero need. A filter excludes unresolved types by key, but cannot exclude a variant whose type is unknown. A variant's independently read stock remains exact. Production output sums each line's individually truncated daily speed divided by cost. An older bridge with only a weekly value cannot provide that daily figure. Distinguish an unrecorded cost from the absence of a production line where it was read.

The catalogue supplies branch-wide identity, types, groups, and peaks. Its groups can represent a sum wider than a single native integer. The hour's reply supplies the current values and can add records the previous catalogue omitted. Keep the hour a reply actually answers while a later reply loads. The catalogue's read hours still drive stepping. Read the catalogue once for the chosen holders and types, follow the at-hour values as a live panel, and fetch details for explicit hover or pin. Bucket chart requests to cover a power-of-two hour span starting on a quarter boundary. This avoids replacing a request each frame as playback advances. The detail can show the most recently served hour, with warnings alongside the figures. The balance line breaks on a missing value, and drawability is filtered before automatic groups are picked. A line's preferred color comes from the game's order.

Saved group tokens are scoped to their grouping, and settings encode content keys that cannot be stored verbatim. A variant choice is scoped to the campaign and uses a design witness alongside the handle. Another branch may assign that handle to a different design. The recorded history can match a saved fingerprint before or after a rename, while the displayed name is the one recorded at the chosen hour. A design without a recorded witness cannot be chosen as a saved variant. Deselecting the visible group also drops alternate stored choices for it. Previously pinned groupings still open on their saved group. The table also retains `bars` as the saved value of its renamed table option.

In the type breakdown, model stock shares use one unit, so their bars are comparable. Known model rows can still be drawn when a type's total is unknown. An observed shortage can widen the chart's value axis beyond its stock. Auto-fit includes zero and log scale requires positive visible shares. A nonzero percentage is never formatted as zero. Counts precede model names because the names themselves may contain numbers. The visual tooltip fits the window, while its screen-reader description includes every variant.

Stockpile arithmetic and choice keys · At-hour cells · Stockpile catalogue · Stockpile chart reads

## Keep equipment loss coverage independent of measured amounts

The equipment-losses history is loaded per selection, chart view and requested exact hour. A followed view loads the branch once and paints from followed cells. A failed followed cell keeps the leaf's history and identifies the unread cause at the head. Attaching a head value never generates intermediate observations.

Totals start again after a gap. Cumulative views use the retained stretch that contains the selected hour, regardless of the follow frame's trailing window. A dated range subtracts the total immediately before its start so the first retained read is counted. Missing land logging cannot be repaired by rejoining an army later. The destruction legend describes which drain intervals were observed, independently of whether a later cumulative value is incomplete. Coverage counts include both endpoints and treat omitted hours as unknown. Different limitations can overlap.

An independently measured subtotal retains its exact fixed-point digits even when a missing cause prevents a complete total. Plotting and ordering may use approximate numeric values. Amount labels use the exact integer where the reply supplied one, including beyond JavaScript's safe integer range.

Sunk ships are not part of the followed totals series. A repeated listing is counted only up to the maximum occurrence of that signature in one read and is placed at the ship's sinking hour. Keyboard navigation merges these hours with declared-series steps and keeps the first hour in the visible window as a stop.

Loss display and coverage · Loss history requests
