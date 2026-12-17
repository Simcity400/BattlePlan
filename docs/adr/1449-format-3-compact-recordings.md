# 1449. Format 3 lossless compaction: key-major bytes, table bundles, and multi-year epochs

## Context

Format 2 ([ADR 1448](1448-format-2-compact-recordings-and-local-form-cache.md)) removed embedded derived forms and introduced key-major delta-of-delta numeric change runs. Profiling real multi-year Millennium Dawn (36,589 hours) and Spain multiplayer (65,107 hours) recordings showed four large remaining lossless compression opportunities:

- `ColumnKind::Bytes` columns still used hour-major `front/back/middle` runs (`RUN_HOUR_MAJOR`), re-emitting unchanged interior bytes on fixed-size binary structs (`DivisionStatus.supply`), shifted/appended blobs (`WeatherProvinces.temperature_pass`, `DivisionPanelSources.node`), and high-repetition payloads (`WeatherProvinces.modifiers`, `DivisionPanelSources.node`).
- Co-changing numeric columns within the same table (`LandCombatDivisions`, `LandCombatDetails`, `LandCombatDivisionModifiers`, `DivisionPanelStats`, `DivisionMovement`, `DivisionStatus`, `ProducedValues`, `ProductionTypeTotals`) repeated identical `(key, hour)` coordinate streams and compressed identical column pairs in separate Zstd frames.
- `CloseRule::closes` hard-clamped `ceiling` to `HOURS_A_YEAR`, forcing rare and low-churn columns (`LexicalTokens.literal`, `FuelDemandParts.part`, `WeatherProvinces.temperature.*`) to repeat full snapshots every year.
- 128-bit composite keys (`KeyBlock`, `LogRows`) delta-encoded as a single `u128` rather than four independent 32-bit lanes, log numeric fields still used fixed-width `pack_signed`, single-part epochs stayed at Zstd level 6 on finalization, and `H4FP` session fact packs carried unread game directories (`history/units`, `common/ai_*`, `common/scripted_guis`, etc.) in unsorted layer order.

## Decision

### 1. Format 3 (`FORMAT = 3`)

- Bump `recording_format::FORMAT` from `2` to `3` under `BPRECORD`. Pre-release Format 1 and Format 2 files (`format < FORMAT`) are refused by name as `Refused::DevelopmentBuild`.
- Every recorded fact remains strictly lossless at exact hourly resolution.

### 2. Key-major `Bytes` change runs (`RUN_KEY_MAJOR_BYTES`)

- `ColumnKind::Bytes` change runs with at least 16 changes and at least 2 changes per active key encode in 1,024-key chunked key-major order (`RUN_KEY_MAJOR_BYTES`), enabling narrow `ChunkRange` skipping on point reads and omitting dummy zero numbers for `State::Value` edits.
- Head `SectionKind::Epoch` sections reconstruct per-key `(prior, next)` values once per key and adaptively select the best sub-codec:
  - `BYTES_KM_TXOR`: per-chunk transposed byte-plane XOR for predominantly same-length structs up to 256 bytes, with inline fallback for length changes.
  - `BYTES_KM_VDICT`: epoch-level lexicographically sorted, front-coded full-value dictionary with per-key zigzag-delta value IDs.
  - `BYTES_KM_SPARSE`: per-chunk sparse changed-run patches for same-length blobs and shifted copy/literal patches for variable-length blobs, falling back to `front/back/middle`.
  - `BYTES_KM_FBM`: key-major `front/back/middle` edits (also used for standalone `EpochPart` sections so `stored_run` needs no snapshot).

### 3. Table-epoch shared-coordinate bundles (`SectionKind::Bundle`)

- During compaction (`writer/cycle.rs`), closed `Role::Final` numeric full epochs in the same `Shape::State` table sharing `(first, through, keys)` are packed in batches of up to 64 columns and 2 MiB raw into a single `SectionKind::Bundle` section.
- A bundle stores each column's snapshot, one shared 1,024-key chunked `(key, hour, u64_mask)` coordinate stream, and per-column length-prefixed state and `D1`/`D2` value planes.
- `EpochPart` carries an optional `slot: Option<u16>`. `RecordingFile` caches decompressed bundle sections in an 8-entry / 8 MiB LRU (`BundleCache`) and extracts requested slots on demand into standard `SectionKind::Epoch` buffers by copying snapshot, state, and value slices verbatim.
- Compaction copy (`Laying::work`), `copy_table_dir_buf`, and `write_rebuilt_run` deduplicate shared bundle extents by full `Extent` metadata (`offset`, `stored`, `raw`, `codec`, `check`) so recompaction or copying never duplicates bundled bytes.

### 4. Multi-year epochs, split keys, adaptive logs, settled single-part recompression, and `H4FP` cleanup

- `CloseRule::closes` honors `ceiling` directly without clamping to `HOURS_A_YEAR`; `CloseRules::LIVE` sets `daily` to 4 years (`r: 48, floor: 1440`) and `rare` to 20 years (`r: 64, floor: 2160`). `RecordingFile::epoch_entry` scans backwards across non-empty `YearPage`s down to year 0.
- `KeyBlock` and `LogRows` encode 128-bit keys as a 4-bit active-lane mask plus four independent 32-bit delta zigzag-varint streams (`write_keys_split`).
- `LogRows` and `Amendments` adaptively choose fixed-width `pack_signed`, zigzag-varint, or row-delta zigzag-varint per numeric field.
- `layout_settled` recompresses standalone single-part Zstd `Role::Final` epochs (>= 4 KiB) in parallel at `ZSTD_FINAL_LEVEL`, keeping the smaller of recompressed or original bytes.
- `H4FP` (`content-reader-layers`) omits directories verified unread across playback (`history/units`, `history/general`, `common/ai_*`, `common/scripted_guis`, `common/bookmarks`, `common/units/names`, `interface/**/*.sfx`, non-`.yml` under `localisation/`) and sorts the packed file stream by `(extension, lowercase_path)` within the existing `H4FP` v1 container.

## Links

- [Header version](../../crates/recording-format/src/header.rs)
- [Key-major bytes codecs](../../crates/recording-format/src/epoch.rs)
- [Table-epoch bundles](../../crates/recording-format/src/bundle.rs)
- [Split keys](../../crates/recording-format/src/keys.rs)
- [Compaction bundling and dedup](../../crates/recording-format/src/writer/cycle.rs)
- [Fact pack filtering and ordering](../../crates/content-reader-layers/src/content/facts.rs)
