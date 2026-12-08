# 0903. Recorded display precision

Values recorded at the precision the game prints them, including stepped columns and the supply footer.

## Record display values at their printed precision

Fixed-width snapshots and zigzag deltas use integer step counts for values whose off-screen digits drift. This retains the existing column layouts and reduces compressed sizes. Playback expands a step count back to native units. Recordings before `DISPLAY_PRECISION_FORMAT` already store native units, so their decoders skip expansion.

Capture rounds before comparing rows, so sub-display changes don't create deltas. Every encoder also rounds before storing step counts, including callers that skip capture. The rounding is idempotent. Fixed5 truncation drops discarded digits of the magnitude. Integer-style rounding chooses the nearest multiple with ties away from zero. The nonzero variants keep one step with the original sign if rounding would produce zero, preserving sign-dependent comparisons and colors. Three extreme signed words are reserved for native and viewer sentinels. Step scaling preserves them verbatim and a malformed product outside the signed range fails the decode.

Only round the elements a consumer shows at the matching precision. Identifiers, counters, dates, seeds, route increments, full-precision values and inputs to exact decisions keep their original digits. The owner accepted that a derived display can differ from the game's last printed digit near a boundary. The encoder finds the magnitude with unsigned arithmetic. Excluding the sentinel values bounds the rounded intermediate within `u64` and keeps wide division out of the common path.

[Display steps](../../crates/replay-rows/src/display.rs) · [Row encoding](../../crates/replay-rows/src/rows.rs)

## Store stepped values at the game's display precision

Stepped columns use the formatter's rounding policy. The table's field declaration owns each top-level step, and a nested value's own declaration owns its steps. Unstepped values, counts, province IDs and sentinel words remain exact. Changes below a step round back to the baseline and write no delta. A legacy format before stepping retains the values and differences in their original units. A stepped field read from a modern column converts back to native units with a checked range.

Ship experience is truncated toward zero to hundredths. This preserves the level and progress the game displays and distinguishes a level threshold from sub-hundredth drift. Supply grace uses the proven share of a positive configured duration for its whole-percent hover. Missing or unusable duration, negative values and values whose share would wrap keep the 0.01-hour representation.

The unit supply footer rounds to hundredths half away from zero. A nonzero amount that would round to zero keeps one smallest printed amount with its sign. It encodes received and origin amounts as shortfalls from their associated requests, which keeps a fully supplied change in demand local to the request words. The origins tag disambiguates the shortfall layout. Older row-format layouts with absolute amounts retain their previous decoding, and older readers reject that tag before reading an incorrect footer.

[Display tests](../../crates/replay-data/src/rows/display_tests.rs) · [Supply footer wire fixtures](../../crates/replay-data/src/rows/supply_footer_tests.rs)

## Keep supply footer precision separate from movement inputs

Supply footers retain exact demand counts and preserve every distributed origin in order, including duplicates and nonpositive amounts. An unreadable origins list leaves the scalar footer usable. An observed empty list supplies zero origins. The disruption operand comes from the last native aggregation member. The game prints amounts at two decimals with half-away rounding. The codec keeps one signed step for a smaller nonzero amount when the original sign decides whether a line is present. The owner accepted differences at display boundaries when aggregating rounded members, including an ordering tie or a cutoff in the printed hub list. Supply ratios and hub tables cannot regenerate this footer. Row format 101 stores unscaled words.

Division footers encode received amounts as wrapping shortfalls in native display steps. Fully supplied amounts then keep zero while demand drifts. The origins option tag distinguishes actual received steps from shortfalls with the same field width. Tags zero and one hold the old received layout, and two and three hold the current shortfall layout. Early spool captures with the same outer row format can still decode. Older readers refuse an unrecognized tag. Row formats before 99 and empty provisional row-format-102 payloads both signify historical absence. Counted scalar and origins failures retain independent availability. The slot-12 sample can carry off-slot, with a fresh read on first occurrence or a full refresh. Ratio and grace remain hourly.

The counter hover prints the effective supply as the larger of the received ratio and the stored-grace share. For a positive whole number of grace hours, capture quantizes the displayed `supply_grace_remaining` to a multiple that preserves its whole-percent share, preserving the native sentinel and using the base wire step for unknown or nonpositive grace, negative remaining time or wrapping cases. Current captures always populate `supply_ratio_exact` and `supply_grace_exact` (leaving rounded `supply_ratio` unset and `supply_grace_remaining` zeroed to avoid duplication, and deduplicating `StatusInputs` on the exact operands), so counter thresholds, derived `SupplyHealth`, attrition, and movement ETA all decide off-grid mod thresholds exactly even at zero out-of-supply days. Exact entrenchment, attrition threshold, minimum grace gate and raw derived-product operands remain separate from presentation steps. A maximum strength or organization shown to one decimal keeps a nonzero minimum step, while movement's low-organization decision keeps both exact operands when reached. Preserve a refusal of that decision independently of a proved unreached branch.

Historical recordings that omitted `supply_ratio_exact` and `supply_grace_exact` at zero out-of-supply days remain playable through exact display-step preimage intervals: decisions proved across the whole interval stand, while intervals straddling an off-grid mod threshold withhold the undecided counter glyph, derived count, or ETA rather than guessing. Published `SupplyHealth` records its derived writer version in the container so version-1 files (computed from rounded display ratios) are identified and withheld on playback rather than reporting rounded counts as definitive. [Issue #111](https://github.com/Simcity400/BattlePlan/issues/111)

[Division and unit supply layouts](../../crates/replay-rows-land/src/movement.rs) · [Display precision](0903-recorded-display-precision.md#record-display-values-at-their-printed-precision)
