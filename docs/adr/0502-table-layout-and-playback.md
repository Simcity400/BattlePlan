# 0502. Table layout and playback

Table row identity, value contracts and windowed layout, playback measurement, and column widths held during playback.

## Keep table placement stable as rows and values change

The browser scroll range is capped below Chromium's layout limit. The native scrollbar still covers the entire logical data set. Around the viewport, rows retain their layout sizes and keyboard targets stay reachable. An oversized focused row anchors at its start so repeated key presses do not oscillate around a sticky header. Windowed rows retain the keyboard target even outside overscan.

Wrapped-row measurements use a baseline for the current typography and width and retain exceptions above that floor. Treat half-pixel differences as equal and reuse the measurement object when it would place every row the same way. This avoids committing on each mount when every compact row measures a pixel taller than the CSS minimum. Measurements from another scope remain useful until their rows are observed again.

Sort on exact values and break ties by stable row key in either direction. Approximate numeric keys can order distinct integers cheaply because Number conversion is monotone. Values with matching approximate keys compare exactly. Missing values are handled separately and can gate custom content. Dated group keys supply identity, so equal display labels remain distinct. The ordered tree keeps the first place a row key appears and drops later repeats, including cycles.

Live cell text, sort order and bars can share the same head value. Structural bars and bars fed by a second live cell can move independently of a painted label. Content revisions identify geometry changes without requiring different label text. A narrow table may hide columns by priority, with later columns hiding first on ties. It remembers each removed width to decide when a column can return. Hidden values follow the widget's own tooltip rows, with the shared scroll surface keeping expanded tooltips reachable. Widgets that prefer all values can opt into horizontal scrolling.

[Logical scroll geometry](../../ui/src/families/host/scroll.ts) · [Table model](../../ui/src/families/table/model.ts) · [Table layout](../../ui/src/families/table/layout.ts) · [Table options](../../ui/src/charts/table/options.ts)

## Keep table playback, measurement and placement in the frame pipeline

Table row identity follows its stable key through changes in sort order, revealed slots and recorded country tags. Callers can supply a dated tie key separately from that identity. A row revision includes all content and data that its custom cells consume, including failure states. Content-derived column choices can encode a stable persisted sort value. An unsorted table preserves the caller's order, including orders supplied by the recording.

During playback, live cells read one held frame result for text, bars and sort values. A row can draw its tone and bar from a second live value. A missing value leaves no live tone or bar. A changed head value asks React to commit a new row order only when the order changes. Recreating a column without changing its sort accessor retains the current order. A tooltip for a hidden painted column uses the same live value as the cell. The table owns the native, non-passive wheel handler for a scrollable tooltip so the page scroll waits while the tooltip consumes that wheel input.

An unranked table can mount upcoming rows around the viewport. Until their reveal hour they are inert and occupy zero height. Geometry depends on the number of revealed rows, so time advancing within an unchanged reveal cut leaves placement alone. The layout pass marks upcoming rows before entry logic runs. Later frames update their height, placement and reveal state directly. Entry starts once when a row becomes visible, and a departing row can stay mounted long enough to finish a glide even when its destination is outside the viewport. The keyboard skips future rows and can retain a leaving row's focus during its fade. Ranked tables display the complete ranked population and omit this reveal mode.

An order change compares against the last committed ranks. A marker's hold begins at the actual commit even if rendering took longer than expected. Expiry hides the marker in the DOM, avoiding a React commit for each expired marker during playback. Commits update mounted row indices and the rank text directly when rank markers are disabled. The mounted-row callback compares both callback and row identities to avoid a feedback loop when the widget rebuilds its columns in response.

The table reuses text measurements for the same typography, column configuration and sample. During playback a placement can keep wider fitted widths between samples until it refits on pause or another [layout reset](0502-table-layout-and-playback.md#hold-content-fitted-table-widths-during-playback). Rank, identity and sorted columns affect the available tracks, and the identity and sorted columns are protected from hiding. A layout pass hides or restores one priority column at a time against the actual table width. Wrapped heights are observed only for mounted rows. Last measured heights keep positions from collapsing across a width change, with a baseline for new rows. Observations land in the frame's data phase and repeated readings avoid a new commit. Stale measurements are pruned in batches so each departing row does not cause a separate commit.

[Table family chrome](../../ui/src/families/table/TableChrome.tsx) · [Table painter](../../ui/src/families/table/painter.ts) · [Table layout and value contracts](0502-table-layout-and-playback.md#keep-table-placement-stable-as-rows-and-values-change) · [Frame loop](0505-dashboard-frame-loop.md#measure-paint-and-commit-in-one-dashboard-frame-loop)

## Hold content-fitted table widths during playback

Changing rows can move the cells a reader is following. Each table placement keeps its measured column widths while playing. Wider values grow the affected fit through the usual layout, which also assigns any spare space. The header and canvas use that same layout.

Refit to the current sample on pause, seek, resize, or a settings or column change. The rule affects layout only. Recorded values, display formatting and missing-data reasons keep their existing meaning.

[Table lane layout](../../ui/src/families/table/laneView.ts)
