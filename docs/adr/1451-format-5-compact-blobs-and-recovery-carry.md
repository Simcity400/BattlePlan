# 1451. Format 5 compact rows and recovery data

## Context

A live run needs enough state to resume exactly after a crash. A finished run in [format 4](1450-format-4-compact-wire-and-display-precision.md) paid to keep much of it forever. Small integers and sparse rows also paid for every byte of their widest possible value.

## Decision

1. **Drop finished-run carry and dead metadata:**
   - The writer omits `recorder.strings` and `recorder.texts` on run close while keeping them in `Role::Tail` during open runs so `rebuild_store` crash recovery is unchanged and compaction reclaims all earlier extents cleanly.
   - Compaction strips `Field::Slot` and non-truncated `Field::Read` columns (clearing `truncatable`) on finished runs once all their extents lie above `from`, and `splice()` matches tables by `TableId` and columns by `Field`.
   - Remove the write-only `recorder.timings` carry table and the unused `days` array in `RUN_HOUR_MAJOR`.
2. **Canonical lossless compact `Value` and opaque blob codecs:**
   - Compact `Value` primitives (`u16`/`u32` varint, `i16`/`i32`/`i64` zigzag varint, split `(hi32, lo32)` varint `u64` handles, varint `Vec<T>` counts) and presence-bitmask field omission in `value_struct!`, keeping all manual `Value`, `CheckpointValue`, and `replay-frame` validators canonical.
   - Shared row codecs (`handle_list`, `u32_delta_list`, `sparse_i64_vec`, compact byte slices) and custom compact codecs for the largest opaque row families.
3. **Epoch, snapshot, bundle, and settled Zstd compaction:**
   - Add transparent snapshot flags `BYTES_SPLIT_4`, `BYTES_SPLIT_8`, `DELTA_NUMS`, and `BYTES_SNAP_VDICT` (per-chunk sorted front-coded `Bytes` dictionary with shared zero-copy spans decode).
   - Keep zero-change epochs open across `ceiling` in `CloseRule::closes` / `next_close_hour`.
   - Use a monotonic 6-byte hash matcher with a reusable generation-stamped `SparseScratch` and single-pass cache for `BYTES_KM_SPARSE` Tag 2, and select the true minimum cost among `BYTES_KM_*` codecs.
   - Raise `LOG_BLOCK_ROWS` and `KEY_CHUNK_LEN` to `16,384`, group `SectionKind::Bundle` by `(first, last, keys)` up to `4 MiB` raw, and recompress settled `Role::Final` Zstd sections at `ZSTD_FINAL_LEVEL = 16` (`window_log = 22`, LDM `window_log = 24` for `>= 4 MiB`, content-size header disabled) across parallel `pipeline` workers (`WINDOW_A_THREAD = 4`).

[Format admission](1418-recording-cutover-and-form-cache.md) · [Epochs](../../pkg/record/file/epoch.blood) · [Packing](1454-recordings-tightened-after-play.md)
