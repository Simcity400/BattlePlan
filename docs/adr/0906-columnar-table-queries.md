# 0906. Columnar table queries

How playback answers requests for selected table columns and keys by game hour, through watches, summaries, lanes and point streams.

## Reuse table readers across hour queries

The recording can read each selected table's lane independently and assemble the result as a frame for the playhead. Requests select table, columns and row keys. A typed partial row keeps defaults in fields the query did not decode. Withheld or damaged tables retain their reasons and original sample hours. A table whose row type cannot represent a missing recorded cell is refused as a table. Other selected tables remain available. Unselected tables retain that status, and the resulting frame names its recording branch.

Successive hour requests reuse the last table state. Read identity includes the run, table and selected columns. Requested row keys filter a view after reading and need no independent reader. `Cursor` serves a fixed set of reads, and `Seeker` retains table readers for an evolving set. The reader advances from its current state if that is cheaper than restoring. Earlier hours or nearer restarts use the recovery state instead. A cursor can hand its readers to a subsequent request, subject to matching tables, columns and an unchanged run extent. A frame failure invalidates the exported set. A damaged table is opened afresh for a later move, and a failed seeker move discards its participating readers because they may be between hours.

Differential tests compare independent seeks to direct frames and reused cursors across run and block boundaries, restoring and reversing the hour order. Partial key and column reads must equal the relevant subset without creating missing keys or decoding a withheld opaque field. Decoder counters check that advancing across hours uses restarts only when needed.

[Hour reads](../../crates/replay-lanes/src/at.rs) · [Reader parity tests](../../crates/replay-lanes/src/at/tests.rs)

## Preserve read evidence in selective block visits

Select watched table fields by their current schema positions, treating a nested value as one field. A key-only watch detects insertion, deletion and availability. Requests can also watch read occurrence, which matters for a staggered table whose newly observed rows equal the preceding rows. Duplicate watches combine their fields. The Campaign table is built and checked each hour for frame identity, even when the query does not watch it.

A block visit reports the first hour and later changes to a watched field, keys, missing count, refusal reason or an observed-read flag. The emitted frame and status have the same meaning as a complete independent block read. Quiet hours retain read metrics, sample hours and evidence of rebuilt versus carried views without reconstructing those rows for the caller. Unwatched fields can change inside a quiet span.

A row delta can also affect a field absent from an older schema. Each reached row carries the appropriate unrecorded field state. Comparing complete view replacements considers both row keys and availability, and conservatively considers a row changed if its fields cannot be compared.

[Selective block reads](../../crates/replay/src/campaign/changes.rs)

## Answer dashboard lanes from summaries and exact tracks

Storage-level requests take a run and game hours. Table snapshots decode complete selected columns from the most useful restore. A key selection reduces returned rows, since the column-major format cannot decode just those rows. Explicit keys and ordered disjoint ranges identify owners without visiting other returned rows. Partial reads show only the rows read in that hour. A batch sorts requests by hour and key and advances one cursor through shared parts, restoring again when a later restore saves work. Missing, unrecorded and unread row states remain distinct from numeric zero.

Runs of equal values and cell histories read tracks instead of visiting every hour. Equal text is compared by content even when its string id changes. A list or opaque write marks a change hour, and callers can batch reading those payloads at their change hours. A row's insertion carries its original cell values and a row that is no longer visible stops contributing. If every selected key is absent from a block, the block's key summary can skip walking it. A facet summary of an event log does not prove that a row key is absent. Logs stored as append/forget streams do not expose state-table histories. Read hours and statuses come from page entries and keep the recorded distinctions across block boundaries.

Charts fold on the absolute hour grid. They use a suitable summary level when it covers enough hours per bucket and walk finer or uncovered ranges. A walk begins with the previous hour's cells when it exists, then uses the same visibility and aggregate rules as the summary builder. Each key can fold into its own output slice independently. Lifetimes combine the highest available pieces with exact uncovered hours. `next` skips buckets whose pieces prove a value held steadily, then examines the first possible change range from the tracks. If the pieces lack the column, it walks that column's tracks directly. Coarser pieces convert first, low and high bucket positions to the first level-zero bucket, and the last value to the last level-zero bucket.

Top-N ranks break ties by key. The last-value ranking uses the last bucket that has a value, so a key whose last observation was in a prior bucket does not qualify. A bucket split across pieces has distinct ordered positions. A recorded summary rank can select keys when the piece has at least the requested capacity. Otherwise each worker folds one key at a time in scratch storage, retains its top candidates per bin, and merges only those candidates. Log counts use an absolute grid of six-hour multiples and decode only the requested facets.

[Lane reads and summaries](../../crates/replay-lanes/src/lanes.rs) · [Parity tests](../../crates/replay-lanes/src/lanes/tests.rs)

## Stream points from row tracks and distinguish missing observations

The recording's table reader restores the requested columns at the first hour and reads the rest of each block as one stretch. The point stream then follows each slot's row membership and the column track events that can change the requested keys. It emits every explicitly requested key at the start, including absent keys, or every live key if the request names none. Later it emits only state changes in hour and key order, and a client can stop accepting events early.

Lifetime and coverage are distinct. A live row can be uncovered when the table is unavailable or the row is unobserved, and a covered optional number can itself have no value. A field not present in the recording's schema is not recorded. The reported selected columns are the supported subset in ascending order. Rows are revisited on table-status changes and partial reads, not by stepping every hour. A read can skip a block wholly inside a summary piece proving none of its requested keys were covered. Log summaries keyed by facets cannot prove that about row keys.

When a slot is freed and reused in the same hour, deletion takes effect before insertion. A row born and gone within a single hour has no visible point. The new row's insert cells are read separately at the insertion hour because their values seed the later track events and are not themselves track changes. Unrequested rows remain in the slot map only as lifetime context. A text can have several dictionary IDs in one run. Points compare by the first ID that supplied those bytes, and cells use the read's deduplicated text index. Opaque and list cells carry the hour of the containing write for a separate row read, using the first shown hour if the write predates the request. Numbers use the signed or unsigned width declared for the cell.

The recorder and dashboard share their summary declarations. They are deliberately outside the schema digest because readers get each piece's shape from the block index. Synthetic journals rank a recorded column for tests, since derivations own writing their own rows.

[Point readers](../../crates/replay-lanes/src/points.rs) · [Summary registry](../../crates/replay-recording/src/summaries.rs)
