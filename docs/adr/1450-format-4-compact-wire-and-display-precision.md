# 1450. Format 4 compaction: compact row wire codecs, hour-delta runs, and display-precision de-jitter

## Context

Format 3 ([ADR 1449](1449-format-3-compact-recordings.md)) added key-major byte codecs, table-epoch bundles, and multi-year epochs. Profiling multi-year campaigns still showed three large sources of avoidable recording growth:

- Append-only and sparse binary row structs serialized fixed-width little-endian fields with length prefixes at the front. `TemperaturePass` placed `cursor` and `hours.len()` before `hours`, defeating front/back/middle prefix matching (`O(H^2)` across 1,440-hour windows). `DivisionSupplyFooter`, `CombatModifierValue`, `ProvinceWeatherModifiers`, `DivisionPanelSourceNode`, and `ModifierBreakdownNode` wrote mostly-zero 64-bit words and fixed 32-bit counters/keys.
- Monotonic per-hour columns (`SliceReads.sample_hour`, combat durations) still stored a full value-delta plane even when every consecutive `State::Value` change equaled the hour delta `h - prev_h`.
- Several noisy division, weather, and party columns emitted sub-display fixed5 jitter every hour (`DivisionStatus.{supply_ratio_exact, supply_grace_exact, attrition_value, weather_factor}`, `WeatherProvinces.snow`, `PoliticalParties.popularity`) well below any user-visible presentation precision.

## Decision

### 1. Format 4 (`FORMAT = 4`)

- Bump `recording_format::FORMAT` from `3` to `4`. Pre-release Format 1–3 files (`format < FORMAT`) are refused by name as `Refused::DevelopmentBuild`.

### 2. Compact lossless row wire encodings

- `TemperaturePass`: encode `[anchor, anchor_seed, hours..., 2u8, cursor, witness]` with `0u8`/`1u8 + u32` entries and `2u8` sentinel so appending an hour preserves the entire `anchor + anchor_seed + hours[0..N]` prefix byte-for-byte.
- `DivisionSupplyFooter`: replace fixed 81 + 20N-byte layout with a `u16` non-zero bitmask (`0x01ff`) plus zigzag-varint `STEP`-scaled shortfalls, demands, and origins, rejecting unknown flags and non-canonical zeros.
- `CombatModifierValue`: encode a 1-byte header (2 presence bits + 6-bit inline ID with `63` varint overflow) plus optional zigzag `value_a`/`value_b`.
- `ProvinceWeatherModifiers`, `DivisionPanelSourceNode`, and `ModifierBreakdownNode`: encode counts and lengths as canonical varints, modifier values as zigzag varints, and sorted modifier keys as zigzag deltas from the preceding key.

### 3. Hour-delta numeric change runs (`RUN_KEY_MAJOR_HOUR_DELTA`)

- Add `RUN_KEY_MAJOR_HOUR_DELTA` (standalone `Epoch` mode `4`, `Bundle` column mode `2`). For each key, only the first `State::Value` (or first after a non-value state) and `State::Missing` reasons are written to the value plane; every subsequent consecutive `State::Value` whose delta equals `hour - prev_value_hour` writes zero value bytes.

### 4. Display-precision de-jitter (zero user-visible change)

- `DivisionStatus`: when `out_of_supply_days == Some(0)`, record quantized `supply_ratio` (`SUPPLY_RATIO_STEP = 1_000`, 1%) and `supply_grace_remaining` (`SUPPLY_GRACE_STEP = 1_000`, 0.01h, which divides `grace_hours * 1_000` for every integer `grace_hours` so `displayed_supply_grace` stays exact) and omit `supply_ratio_exact` / `supply_grace_exact`; keep exact operands whenever `out_of_supply_days != Some(0)`.
- `DivisionStatus.attrition_value`: snap `value <= threshold` to `0.min(threshold)` and quantize `value > threshold` to `ATTRITION_STEP = 10` (0.01%, bumping by one step if truncation would cross `<= threshold`).
- `DivisionStatus.weather_factor`: quantize stored value to `WEATHER_FACTOR_STEP = 100` (0.1%) while keeping `attack.witness` on the raw value.
- `WeatherProvinces.snow`: quantize to `SNOW_STEP = 1_000` (1%, `TowardZeroNonzero`, preserving `snow > 0`).
- `PoliticalParties.popularity`: quantize to `POPULARITY_STEP = 1_000` (0.01%, `HalfAwayFromZeroNonzero`).

## Links

- [Header version](../../crates/recording-format/src/header.rs)
- [Hour-delta codec](../../crates/recording-format/src/epoch.rs)
- [Bundle column modes](../../crates/recording-format/src/bundle.rs)
- [Varint and zigzag helpers](../../crates/replay-rows/src/codec.rs)
- [Division status projection](../../crates/collector-divisions/src/extended/division_presentation.rs)
