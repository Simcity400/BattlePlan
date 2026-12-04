# 0501. Live and followed values

Values read at paint time and followed dashboard queries, their shared transport, and the handoffs that paint them without rebuilding structure.

## Paint live values independently from React chart structure

Use React props for row identity and structure, labels and art. Values come from a `Live` source read at paint, with stable snapshots until their inputs change. Retain the identity of equal values and notify from playback frames, seeks, pauses and landed answers. Absent keyed values report their own missing reason. A table combines values by column and row, preserving missing fields for columns without a source. Live text can depend on both an hour and the versions of followed answers, including while paused. Compute the easing rate from the actual playback clock in each frame. [Live values](../../ui/src/charts/live.ts) · [Live motion](../../ui/src/charts/liveMotion.ts)

Use offscreen canvases for chart drawing so font updates do not make the browser recalculate page style. Dashboards glide bars through scale changes in the frame engine rather than modifying width each frame. A paint-cost fixture measures both canvas kinds, actual frame paints, and layout, text and style requests; it starts counting after the first observer-delivered size. Geometry reads occur on resize reports and actual scrolling instead of forcing layout after each commit. The frame engine owns glide timing, so the browser test checks presentation and compares commit counts across structural changes and pure value movement. Inactive widgets stay out of the paint loop. Paint-cost fixture · Paint-cost checks · Live paint checks

Nested controls can take focus before parent layout effects, so focus handling must recognise them during commit. Progress geometry and accessible value use the same clamp. A negative native ratio fills no pixels, while a null remains unknown. Reuse shared locale formatters to avoid repeated setup in paint. Progress meter · [Number formatting](../../ui/src/charts/numberFormat.ts)

## Paint followed values without replacing widget structure

Give each followed query a canonical key and a page-wide ID. Share a store by client, source revision, playback clock and track offset. Pausing can invalidate a prepared step even without a page seek, so discard queued structure at that boundary. A pinned exact seed establishes only its own panel hour. For that hour, use a followed value when its coverage gives the same answer.

The decoder alone owns the mutable body. It can transfer an independent snapshot while applying the next delta. Body kind 1 includes row keys, cell values and states, and the row names and reasons. A delta cannot be applied before a complete body is known. Keep the wire-cell grouping distinct from structure replies with the high bit of the followed ID.

The `live` section places formulas over grouped recorded sources into the rows and columns the structure renders. Formula metadata is flattened by row, kind and source count, followed by each group's source indices. Validate that every source exists, memoize validation per reply object, and let one resolver read either exact row-major values or snapshots pushed under group IDs. A group's acknowledged state tracks the latest message through which its values are current. Missing states retain their reason. Only a missing row of a table whose contract is sparse can establish a zero value; a missing input or zero divisor remains unavailable.

The frame reads and paints live values from the answer's version. A widget renders for status and structural changes. During a change to a set of followed queries, keep the previous fully answered set only while the new set is still waiting and belongs to the same owner and timeline. Switch as a set after all new answers land. Refusal, interruption or another owner releases the previous set. Browser measurements prepare test data outside the paint pass and report the median, reducing the contribution of fixture setup and garbage collection.

[Follow pipeline](../../ui/src/dashboard/follow/pipeline.ts) · [Follow messages](../../ui/src/dashboard/follow/message.ts) · [Live cells](../../ui/src/dashboard/follow/liveCells.ts)

## Share live dashboard queries and paint their moving values by frame

Live widgets share an `at`-shaped query by canonical JSON. A holder acquires a share and the final release tells the service to unfollow. Until the service accepts a follow, the widget can request its value at playback anchors, including paused seeks. Widgets and followed queries share the dashboard's near-screen margin. A target using `display: contents` takes visibility from its current children so exchanging a loading child for a rendered child does not drop the query.

The service sends all answers for a playhead step in one binary message. Its eight-byte section alignment lets independent answers share typed views after a single copy if needed for alignment. Keep the key halves, cell values, insertion hours, cell states, and text references as views in that message, decoding text on demand. A follow can replace its rows, append log rows, or overlay changed rows by key. A seek reset restarts the log. Store the answer's own hour separately from the latest message hour through which it holds. A step can leave an unchanged answer in force without resending its data. A transport failure makes follows unavailable and preserves the request fallback. The cross-language golden fixture comes from the Rust writer.

Each cell distinguishes a recorded value, a missing optional value, an unrecorded value, and an absent row. Only an actual zero is painted as zero. A pending answer differs from an answer with no usable value. Read safe integers directly from the two 32-bit words in hot paths, and keep the exact integer and the normal fixed-point formatter for larger values.

The worker pulls the host stream by session. The first empty response claims the stream before any page request needs it. Each response can carry multiple length-prefixed payloads. A request can wait for host data, and the worker can fetch the next response while delivering the current one in order. Say once when the stream starts failing and delay subsequent retry attempts.

Availability and row structure can trigger React renders. Stable text nodes and bars take their moving values on the engine's paint phase, so values that arrive during a frame can paint in that frame. Use compositor transforms for scaling bars and let the engine drive their glides. Paint a visible target at most once per frame, repaint after a layout commit replaces its rows, and catch a target up as it reappears. A changing group of countries can retain recently seen members and their lookups until the size bound is exceeded. This avoids reissuing follows on each reorder without letting the query grow with hours played.

Queue data updates once for the next engine commit. An on-screen row can use the same queue's urgent priority for an answer such as a name. This avoids a lower-priority transition delaying that answer behind work for later rows.

[Wire reader](../../ui/src/dashboard/follow/message.ts) · [Rust answer writer](../../crates/dashboard-follow/src/answer.rs) · [Follow store](../../ui/src/dashboard/follow/store.ts) · [Visibility and fallback](../../ui/src/dashboard/follow/useFollow.ts) · [Painters](../../ui/src/dashboard/follow/painters.ts) · [Frame updates](../../ui/src/dashboard/frameUpdates.ts)
