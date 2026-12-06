# 0708. Weather capture and coverage

Weather read at capture, display of partially observed weather, and the oracle's reconstruction of weather against the save.

## Read committed weather and retain independent stored values

Sample after the weather jobs complete. Province staging finishes before publication, and the display bytes are written serially. Province records are updated in rotating subsets. Each captures its committed state so an unvisited province keeps what the game still stores. Region jobs follow province publication, and the collector reads the completed region flags and custom values used by the map and naval combat window.

Retain signed fixed-point temperature and snow words at full width, including a stored zero. Working drift and staged temperature remain distinct from committed drift and temperature until the record's commit flag is set. The calculation applies the clamped working drift, while the smoothing pass averages the active neighbours' stored drift words. The weather manager's display mud can combine raw and custom mud, so display mud is independent of the province tooltip's raw value. Region flags are independent bytes, and custom sea values follow template entry order. Replacing them with a single weather kind would lose valid combinations.

Read the manager's clock and display arrays in physical province slot order. Join them only when the authenticated arrays agree with the province count. A clock record commits both words only after the whole exact record copies. Province static modifiers retain list order, raw remaining days and authenticated definition names. A nonpositive days value denotes a non-expiring entry. A failed list copy drops the partial list. The typed and owned-copy paths share exact decoding, keeping original field-failure order. Fixed batches avoid allocating on the game thread.

[Province weather](../../crates/engine-native/src/cweather_manager/province_weather.rs) · [Region weather](../../crates/engine-native/src/cweather_manager/region_weather.rs)

## Carry observed weather and mark incomplete grid cells

A complete weather table observes every province, including provinces it omits. A partial table observes only the rows it contains. The renderer keeps one unknown flag per texel for interior cells with any unobserved province contribution. A permanent-snow pixel can still contribute an unobserved mud byte. Changes to table completeness can change the observed status of omitted provinces even when no held row changes. Missing raw province snow and winter representatives stay unknown.

The grid uses complete four-pixel cells and includes provenance from defined provinces outside the raster. Pixels contribute their province's mud and snow to each cell average, with permanent snow filled. Rows start at world `z = 0`, and each texel stores mud, snow, snow, mud so a reader of either pair sees the same current bytes. Available boundary bytes come from the recording in east-column then north-row order. A boundary the recording never observed draws bare without hatching and is counted explicitly in the status. Ordinary viewing marks incomplete interior weather with the hatch instead of an overlay message.

Winter factors retain content volume order and use bitwise identity, including signed zero. Their parser finishes an unclosed block at end of file as the game does. Raster bounds convert to world coordinates before outward rounding to even pixels. The calculation retains epsilon and NaN-to-zero behavior for a degenerate band, and counts each province once per region. Values present with the wrong shape are refused.

[Weather product](../../crates/map-display-data/src/lib.rs) · [Snow rasterizer](../../crates/map-snow/src/lib.rs) · [Incremental fold](../../crates/map-snow/src/fold.rs) · [Winter factors](../../crates/map-snow/src/winter.rs) · [Hatch rendering](0005-viewer-shader-interfaces.md)

## Test weather against the saved writer and recorded weather content

The weather writer preserves fixed-point values and projects flag bytes to truth. Region writers inspect full scalar words before applying zero omission. Temperature is always emitted and absence is incomplete evidence. The manager emits every array slot in native order, so reject gaps and repeated slots without collapsing them. Temperature may be reconstructed from a recorded anchor and pass operands. Refused derivation withholds the temperature comparison. Weather clock words depend on the recorded update and lack an independent save counterpart.

Use the recorded mod stack’s weather and static modifier definitions. Compare saved province lists in exact order with days, and treat a refused or historically absent list as its own state. Rebuild a province accumulator from the weather mud, thermal, static list and ground snow values, adding each defined and categorized key at the game’s multiplier. Child modifier entries are separate, while a surviving zero-value entry still creates a key. A static modifier with only disabled entries and no surviving tooltip or child is empty. Match native scaling using a wrapping multiplication and signed division. A missing content definition or failed acquisition leaves that accumulator comparison incomplete.

The save’s current temperature and snow determine the load rebuild, but a live accumulator may hold its earlier mud, thermal, and snow contributions. Reconstruct candidate states from content intervals. Merge identical contributions and require an identifiable fit before certifying the saved list’s part. An impossible or distinct ambiguous fit remains visible. A stale runtime modifier whose days have ended can still remain in the captured accumulator until a rebuild, while the save no longer names it. Compare missing, additional, and different entries against the relevant rebuild by definition name where known.

[Weather comparison](../../crates/recorder-oracle-weather/src/weather.rs)
