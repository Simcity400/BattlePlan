# ADR 1452: Format 6 lossless size floor and CPU-portable recording throughput

## Context

Format 5 ([ADR 1451](1451-format-5-compact-blobs-and-recovery-carry.md)) brought `.battleplan` files within `2.2%–3.9%` of a solid Zstd-16 archive of their raw sections and cut recording slowdown across all three benchmark scenarios (`early1936`, `late1945`, `md2000`), leaving two remaining opportunities:

1. **Strictly lossless container and codec floor:**
   - The `temperature_content` derived form (`~202 KB` per recording) duplicated weather definitions that `native-world` already reconstructs from the local game installation on playback.
   - `BYTES_SNAP_VDICT` activated even when nearly all values in a chunk were unique (`LexicalTokens`, `Characters`, names), adding dictionary permutation entropy.
   - 64-bit handles (`(idx << 32) | ref_type`) and fixed5 scalars (`× 1000` / `× 10000`) encoded full 64-bit magnitudes instead of lossless affine `(base, gcd)` quotients.
   - Non-32-bit-aligned composite keys (`97b`, `115b`, `104b`, `72b`, `65b`) split fields across 32-bit lane boundaries, weakening delta coding.
   - Dense `U32List` / `U64List` byte columns (`ProvinceUnitOrder`, `DivisionMovement.path`, `SupplyNodes.path`) lacked native list-delta transforms on snapshots, and `BYTES_KM_SPARSE` fell back to O(N) full-string copies past `16 KiB` on growing append-mostly blobs (`EventFeedHistory`, `SunkShips`).
   - Columns with `≤ 2` epochs still emitted separate `YearPage` sections, numeric `SectionKind::Bundle` required identical `through` hours across columns, small `Bytes` / `KeyBlock` / `LogBlock` / `Role::Final` sections each carried their own Zstd frame (compressing identical division/unit key blocks independently across tables), and `Cycles::end` skipped `self.settled..self.pieces` after live background compaction, leaving unmerged `Change` parts and unstripped tail columns on finished runs.
   - Synchronous finalization at `ZSTD_FINAL_LEVEL = 16` (`ZSTD_btopt`) created tail latency spikes on large wartime captures.
2. **CPU-portable live recording throughput:**
   - High-frequency game-thread hooks (`MarketChanges` sampling at `period_log2 = 0`, unwatched `CEquipmentPool` notifications, `decisions::pass` nested `Flight::enter()`, `fuel_awards` inner recipient taps entering `LOG`, `template_changes` synchronous watch waits, and no-op `politics_changes`, `country_input_changes`, `naval_management`, `delayed` passes) ran unnecessary timing, SEH, or atomic synchronization on the simulation thread.
   - Frame-pool `build_ahead` applied a `16 ms` grace sleep even when `free_unparked() == 0`, forcing synchronous frame allocation on the capture gate during bursts, and `spool`/`LiveWriter` repeated unchanged full-table sweeps in `NoForms` mode and `Transposer::hour_streaming`.

## Decision

Bump `recording_format::FORMAT` from 5 to 6 and land the strictly lossless storage floor together with CPU-portable collector and recorder throughput improvements:

1. **Lossless Format 6 codecs and container packing:**
   - Stop emitting the install-derivable `temperature_content` derived form during recording (weather playback reads directly from the registered local weather definitions) and extend weather `ANCHOR_HOURS` to `6 * KEYFRAME_INTERVAL` (`4,320 h`).
   - Gate `BYTES_SNAP_VDICT` on `unique.len() * 4 <= vals.len() * 3`.
   - Add lossless affine `(base, gcd)` scaling (`SCALED_NUMS` on numeric snapshots, `RUN_KEY_MAJOR_D1_SCALED`/`RUN_KEY_MAJOR_D2_SCALED` on key-major numeric runs, `COL_MODE_D1_SCALED`/`COL_MODE_D2_SCALED` in `SectionKind::Bundle`, and `LOG_NUM_SCALED_BIT` on `LogRows`/`Amendments`).
   - Add bit-rotated split-lane composite key encoding (`KEY_ROTS = [0, 1, 8, 16, 24]` stored in the high nibble of the key lane mask), `BYTES_TRANS_LIST` (`TRANS_U32_DELTA` / `TRANS_U64_HANDLE`) snapshot transforms for dense integer/handle list columns, and an O(N) zero-hash shifted-head/tail matcher in `encode_sparse_patch` (raising the hash matcher cap to `64 KiB` and tracking actual encoded delta cost in `ChangeRun::push`).
   - Keep columns with `≤ 2` epochs and no existing `YearPage`s inline in `column.recent`.
   - Relax `SectionKind::Bundle` grouping from `(first, last, keys)` to `(first, keys)` with per-column `col_span`.
   - Add `SectionKind::Pack` (tag `15`) and `slot: Option<u16>` on `KeyBlockEntry` and `LogBlockEntry`, packing same-table `Bytes` epochs (`≤ 512 KiB`), cross-table small `Role::Final` epochs (`≤ 64 KiB` into `≤ 256 KiB` packs sorted by `(kind, keys, table, col)`), `Role::Final` `KeyBlock`s (`≤ 128 KiB` into `≤ 256 KiB` packs sorted by `(count, table)` to deduplicate identical entity key blocks across tables), and small `LogBlock`s (`≤ 64 KiB` into `≤ 256 KiB` packs), all cached via the existing single-flight `BundleCache`.
   - In `Cycles::end`, compact from `settled.from(false)` when `length - settled_from <= budget` so open tail epochs from prior live background compactions are fully merged, bundled, packed, and stripped on run close.
   - Set synchronous `ZSTD_FINAL_LEVEL = 12` (`ZSTD_btlazy2`) for fast `< 5 s` finalization while upgrading idle spare-core `layout_background` recompression (`≥ 256 B`) to Zstd level 19 (`ZSTD_BACKGROUND_SETTLED_LEVEL = 19`) and compressing finished directories/lists/named sections at the settled level.
2. **CPU-portable collector, spool, and recorder throughput:**
   - Sample `Family::MarketChanges` at `DEFAULT_PERIOD_LOG2`, add `WatchRegistry::try_notify_watched`, fast-exit unwatched or no-op hooks before `hook_timing::enter` when `!capture_gate::is_running()`, skip nested `Flight::enter()` in `decisions::pass` when inside `hourly_update`, move `LOG.enter()` off `fuel_awards` inner recipient taps (`tag 2..=8`), and remove `.with_synchronous()` on `template_changes`.
   - Bypass the `16 ms` builder `grace` when `free_unparked() == 0`, wake the dedicated builder thread off the capture gate (`prepare_next_frame_off_gate`), remove dead `callback_help`, guard `burst_peers` zero stores, and coarsen `orders_parts` (`PART_NANOS = 1 ms`) / `ship_models` (`SHIPS_PER_PART = 512`).
   - Gate `FrameWriter::apply` helper wakeup on `active_work >= 2`, skip `NoForms` double sweeps in `recording-writer`, iterate only dirty `HourLog::present()` tables in `Transposer::hour_streaming`, gate live background compaction on `length - from >= 4 MiB`, gate `!tight` `store.trim_tables()` on `>= 96 MiB`, and gate `recorder-derive-framework` `store.settle()` on actual changes.

## Consequences

- Verified on live 30 s captures across all three scenarios (strictly lossless, zero drops, zero gaps, zero unmerged `Change` tails, zero `YearPage` sections, finalization `< 5 s`):
  - `early1936`: `53.94 h/s`, `4.81 MiB` across `1,868 h` (`2.70 KB/h` total, down from `5.08–5.26 MiB` / `3.0–3.2 KB/h` on Format 5; `4.44 MiB` at `1,729 h` at level 16), recorder CPU `0.41–0.49` cores (down from `0.82` cores on Format 5), finalization `0.81 s` (`0.44 s` internal).
  - `late1945`: `10.57 MiB` at `275 h` (`11.66 MiB` at `416 h` / `29.4 KB/h`, down from `12.34 MiB` at `405 h` / `31.9 KB/h` on Format 5), recorder CPU `0.30–0.50` cores, finalization `4.03 s` (`0.95 s` internal).
  - `md2000`: `16.48 h/s`, `8.68 MiB` across `548 h` (`16.6 KB/h` total, down from `8.84 MiB` at `519 h` / `17.9 KB/h` on Format 5), `writer_wait` `1.18 ms/h` (`2.0%` of wall), finalization `1.41 s` (`0.015 s` internal).
- Pre-Format-6 recordings are refused cleanly under the pre-release format waiver.
