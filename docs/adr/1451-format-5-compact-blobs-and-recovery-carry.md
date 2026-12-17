# ADR 1451: Format 5 compact recordings and collector/spool runtime throughput

## Context

Format 4 live measurements across `early1936`, `late1945`, and `md2000` identified remaining strictly lossless size reductions in `.battleplan` files alongside recording-path slowdown and finalization bottlenecks:

1. **Recovery-only and write-only tables in finished runs:** Recorder-private recovery carry tables (`recorder.strings`, `recorder.texts`) were retained in finished run directories even though `rebuild_store` only resumes open runs (`6–10%` of short captures). `recorder.timings` was written without any reader, and `Field::Slot` plus non-truncated `Field::Read` columns were kept after run close.
2. **Fixed-width `Value` and opaque row blob encodings:** `Value` encoded integers and `Vec<T>` lengths as fixed-width little-endian fields, `value_struct!` wrote zero fields unconditionally across 235 row structs, and large opaque row blobs (`TemperatureFacts`, `FuelDemandPart`/`AirInputs`/`Modifier`, `LandCombatSideDetails`, `AirCombatRecord`, `NavalResultSideDetails`, `CharacterPortrait`, `DivisionAttackInputs`, `DivisionMovementStats`, etc.) stored fixed-width arrays and handles.
3. **Epoch, bundle, and Zstd framing overhead:**
   - `RUN_HOUR_MAJOR` serialized an unused `days` array.
   - `CloseRule::closes` closed idle epochs on `ceiling` even with zero changes.
   - `ColumnKind::Bytes` snapshots lacked a per-chunk front-coded value dictionary (`BYTES_SNAP_VDICT`) and byte-plane lane transposition (`BYTES_SPLIT_4`/`BYTES_SPLIT_8`), while numeric snapshots lacked delta coding (`DELTA_NUMS`).
   - `SectionKind::Bundle` capped raw size at `1 MiB` and split columns on differing trailing quiet hours, leaving many numeric columns as separate Zstd frames.
   - Settled Zstd sections used level 6 with a content-size header, and `Laying::run` copied already-compressed single-part `Role::Final` sections without recompressing them at the settled level.
   - `LOG_BLOCK_ROWS` and `KEY_CHUNK_LEN` were sized at `4,096` rather than `16,384`.
4. **Live recording slowdown and finalization latency:**
   - Frame-pool limits (`MAX_LIVE_BYTES = 260 MiB`, `LARGE_FRAME_PARK_BYTES = 88 MiB`, `LARGE_PARKED_DIRECT_RETIRE_BYTES = 16 MiB`, single-slot `parked_packs`) and `large_frame_pool` pausing background build-ahead caused frame eviction and synchronous rehydration thrashing on large modded campaigns and fast vanilla bursts.
   - Spool conversion helpers were clamped to 1 thread with an 80 ms activation threshold.
   - High-frequency hooks (`combat_log_prune`, `raid_changes`, `event_feed_observer`, `script_event_observer`, `watch_registry`, `naval_management`, `fuel_awards`) and acquisition passes (`air::command_inputs::owners`, `ship_models`, `division_templates`, `naval_counters`, `division_presentation`, `intel`) performed avoidable full walks, lock contention, or unbatched reads.

## Decision

Bump `recording_format::FORMAT` from 4 to 5 and land the strictly lossless format compaction together with the collector/spool runtime optimizations:

1. **Drop finished-run carry and dead metadata:**
   - `FileWriter::finish_run_dropping` omits `recorder.strings` and `recorder.texts` on run close while keeping them in `Role::Tail` during open runs so `rebuild_store` crash recovery is unchanged and compaction reclaims all earlier extents cleanly.
   - Compaction strips `Field::Slot` and non-truncated `Field::Read` columns (clearing `truncatable`) on finished runs once all their extents lie above `from`, and `splice()` matches tables by `TableId` and columns by `Field`.
   - Remove the write-only `recorder.timings` carry table and the unused `days` array in `RUN_HOUR_MAJOR`.
2. **Canonical lossless compact `Value` and opaque blob codecs:**
   - Compact `Value` primitives in `replay-rows` (`u16`/`u32` varint, `i16`/`i32`/`i64` zigzag varint, split `(hi32, lo32)` varint `u64` handles, varint `Vec<T>` counts) and presence-bitmask field omission in `value_struct!`, keeping all manual `Value`, `CheckpointValue`, and `replay-frame` validators canonical.
   - Shared `replay-rows::codec` helpers (`handle_list`, `u32_delta_list`, `sparse_i64_vec`, compact byte slices) and custom compact codecs for the largest opaque row families.
3. **Epoch, snapshot, bundle, and settled Zstd compaction:**
   - Add transparent snapshot flags `BYTES_SPLIT_4`, `BYTES_SPLIT_8`, `DELTA_NUMS`, and `BYTES_SNAP_VDICT` (per-chunk sorted front-coded `Bytes` dictionary with shared zero-copy spans decode).
   - Keep zero-change epochs open across `ceiling` in `CloseRule::closes` / `next_close_hour`.
   - Use a monotonic 6-byte hash matcher with a reusable generation-stamped `SparseScratch` and single-pass cache for `BYTES_KM_SPARSE` Tag 2, and select the true minimum cost among `BYTES_KM_*` codecs.
   - Raise `LOG_BLOCK_ROWS` and `KEY_CHUNK_LEN` to `16,384`, group `SectionKind::Bundle` by `(first, last, keys)` up to `4 MiB` raw, and recompress settled `Role::Final` Zstd sections at `ZSTD_FINAL_LEVEL = 16` (`window_log = 22`, LDM `window_log = 24` for `>= 4 MiB`, content-size header disabled) across parallel `pipeline` workers (`WINDOW_A_THREAD = 4`).
4. **Collector frame-pool, hook, acquisition, and spool-helper optimizations:**
   - Raise `MAX_LIVE_BYTES` to `768 MiB`, `SURPLUS_CAP` to `STEADY + 5`, `LARGE_FRAME_PARK_BYTES` to `160 MiB`, `LARGE_PARKED_DIRECT_RETIRE_BYTES` to `256 MiB`, and `MAX_PARKED_PACKS` to `4`; track `free_unparked()`, keep background build-ahead running on large frames, and pre-hydrate parked free frames off the game thread.
   - Unlock multi-helper spool parallelism (`(cpus / 4).clamp(1, 3)`) with an 8 ms heavy threshold.
   - Switch `combat_log_prune` to O(1) deleted-group capture, shard hot counters (`raid_changes`, `combat_log_prune`), add lock-free quiet delayed ring and `HourlyUpdate` quiet-pass caching in `collector-observers`, add `notify_watched` / `touch_batch` in `watch_registry`, fix `fuel_awards` root slot distribution, and batch/balance the top acquisition stages.

## Consequences

- Verified on live 30 s paired captures across all three scenarios (strictly lossless, zero drops, zero gaps, finalization `< 5 s`):
  - `early1936`: `52.39 h/s` (`-15.5%` vs baseline, down from `-34.2%` on Format 4), `5.08–5.26 MiB` across `1,680–1,819 h` (`~3.0–3.2 KB/h`, down from `5.97 KB/h`), finalization `1.22 s`.
  - `late1945`: `7.05–11.33 h/s` (`-3.6%` vs paired baseline), `9.85 MiB` at `247 h` / `12.34 MiB` at `405 h` (`31.9 KB/h`, down from `52.6 KB/h`), finalization `4.34 s` (`stop_to_save_ready = 4.22 s` with `237 h` saved at end).
  - `md2000`: `15.54–17.56 h/s` (`-5.3%` vs paired baseline, `0.01%` game CPU delta, down from `-28.3%` on Format 4), `8.84 MiB` at `519 h` / `9.30 MiB` at `601 h` (`~16–18 KB/h`, down from `32.0 KB/h`), finalization `3.14 s`.
- Random-access per-section `.battleplan` files now sit within `2.2%–3.9%` of a solid Zstd-16 archive of all raw sections combined while preserving instant random-access seeking.
- Pre-Format-5 recordings are refused cleanly under the pre-release format waiver.
