# 0807. Weather calendar

How the content decoder and replay compare weather periods, sharing one calendar so they never disagree at month boundaries.

## Compare weather periods in the game's non-leap calendar
Weather periods use the game's non-leap year. Bounds start at the first hour of year one, held as zero-based month and day. Normalise to year one before applying each bound's month and day. A month adjustment keeps the day offset; a day past a month's length rolls over, so February's overflow can land in March. Month reads past the native table are refused; otherwise the sign and wrap of unusual inputs are kept within 32-bit arithmetic.

Lookup compares the observed hour's equivalent day in year one at hour zero. Both bounds are inclusive. Overlapping periods: the first in content order wins. Temperature defaults apply only when that period's content omits a range.

[Weather period arithmetic](../../crates/weather-period/src/lib.rs) · [Boundary tests](../../crates/weather-period/src/tests.rs)
