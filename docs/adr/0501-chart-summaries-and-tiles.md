# 0501. Chart summaries, tiles and keyed history

Chart summary geometry, keyed observation history and cached tiles that supply time chart values and queries.

## Use bounded chart summaries for geometry and exact reads for amounts

The wire summary is decoded once per reply identity. Geometry retains the supplied hours and values, including each unbroken line's bounds and step boundaries. A retained reply can draw in a later frame while its requested width and hours remain compatible. A painter places it at the recorded hours and never stretches it or draws past the playhead. Preserve original run boundaries when every bin is one hour. Wider tiles include hours beyond the current head, so draw completed bins and clip the head bin to its own value at the current hour. An approximate extreme is dated to its bin, and dates shown for several bins span their known time bounds. [Summary decoding and fitting](../../ui/src/charts/chartSummary.ts)

Build dense shapes once per summary and step kind. Join only continuous columns, omit redundant vertices on a level run, and keep unknown or unplaceable columns as extrema dots. The shape's extrema are enough to determine placement under a monotonic axis. Locate just the visible or hit-tested vertex window, with boundary vertices to preserve its joins. Clip a small number of passes rather than repainting for every unknown span. Dense band shading uses display envelopes and exact lines use curve fill. A hit can share painted geometry but must obtain its balance from a separately fetched known amount. [Summary geometry](../../ui/src/charts/chartSummary.ts)

Join dated aliases without spanning unknown intervals. Compact stacked summaries share a bounded screen grid sampled from chronological extrema. Produce a signed stack for selected series and Other using only hours covered by all required parts. Precompute each bucket's samples and allocate band edges only for emitted screen points. Exact tooltip values come from hour queries independently of those approximations. [Compact stacks](../../ui/src/charts/chartSummary.ts)

Keep stable ordered event ordinals and exact decimal counts for dense marks. An actor identity is separate from its ordinal. A single event can keep its authored glyph, whereas a group shows its count and date range. Hit testing of a cluster requests its exact members as pages. A tiled cluster contributes only bins whose last hour the head has passed, retaining its drawn identity until that set changes. [Event mark summaries](../../ui/src/charts/markSummary.ts)

Keep display refresh bounds separate from the exact supplying interval, so a date-label refresh cannot change where the amount was read. Map recording-inclusive prepared spans to half-open drawing ranges and clip them after the head's hour. Approximate geometry keeps the same plotted values with a fade and dashed edge. A pending band marks hours that have no prepared geometry yet, with a distinct legend entry from approximate or loading data. [Playback intervals](../../ui/src/charts/playbackIntervals.ts)

## Separate keyed observations, exact samples, and chart summaries

A keyed window records which hours were observed and the read that supplies an observed hour. Its decimal runs preserve exact values and observation breaks. A missing key in a known hour means there was no value for it, while an hour outside known spans was not recorded. A daily display uses the last visible hour of each clipped day. Keyboard and Jump navigation stop at changes in observed presence or value. A composite name follows the service's delimiter contract, including tag and owner slot.

Each chart line carries a country and a part. Tile summaries use one lane per declared series and load only bins the view needs, with every part of a country sharing that country's membership spans. Tile replies validate the requested line order. A landed tile wakes chart drawing through the latest lane without a React render during playback. Read exact state on hover or an explicit reached-hour request, use the followed answer at the live head, and keep the continuously moving edge on tile summaries. Parts are selected using the service's owner tag and low key bits. An absent part at the head stays absent and its missing reason stays associated with its read.

[Series data](../../ui/src/dashboard/keyedSeriesData.ts) · [Stability detail projection](../../ui/src/widgets/stability/stabilityDetailProjection.ts)

## Reuse chart tiles across views and prefetch by their visible bounds

Identify tiles by recording revision, branch, series, bin size, index and line. Views share the same pending requests and decoded arrays. A visible view can promote a tile request already queued by preparation. Pin visible tiles even when they take the cache over its byte bound, since evicting them would immediately start the same requests again. Evict unpinned tiles by recency. When a recording grows, reread incomplete tiles that no longer cover their requested end while continuing to reuse immutable ones.

Choose bins by frame width and history extent independently of the moving head. Start the next tile ahead of the head. A growing view can keep its current resolution up to the pixel density threshold to avoid fetching its whole visible range again. Request bounded groups of tags so one large group does not consume the response budget for a frame. Assemble lines only when the required set changes and has landed. After the first live lines, a new tile wakes chart drawing without a component commit.

Decode the binary sections with aligned typed arrays. A binned tile has presence and break flags, followed by first, last, low and high values and their positions, or a single level value. Its raw integers use the series scale. Hourly tiles carry run starts. Seam flags let a run continue across tiles, and a new holder segment breaks a line. Marks carry their ordinal from previous tiles and use cells anchored to the absolute grid, so scrolling keeps their grouping. Small changes in viewport span keep the current mark cell size and a real zoom can change it.

Register follows by logical line so they survive tile arrivals and assembly changes. At the live head, prefer the followed value and preserve the difference between a pending answer and an explicit missing value. Otherwise the previous known bin can supply the head extension. A gap stops that extension. Choose the dominant unrecorded reason only when all relevant line ranges are covered by missing spans.

[Tile wire reader](../../ui/src/dashboard/tiles/tile.ts) · [Cache](../../ui/src/dashboard/tiles/cache.ts) · [Viewport and assembly](../../ui/src/dashboard/tiles/view.ts) · [Followed head](../../ui/src/dashboard/tiles/head.ts) · [Family plan](../../ui/src/families/host/useFamilyPlan.ts)
