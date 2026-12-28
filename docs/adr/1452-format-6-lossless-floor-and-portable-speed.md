# 1452. Format 6 lossless packing

## Context

After [format 5](1451-format-5-compact-blobs-and-recovery-carry.md), a group of short columns could take more space in section headers than in values. Weather readings also repeat the same calculation across much of the map.

## Decision

1. **Lossless Format 6 codecs and container packing:**
   - Embed `temperature_content` for playback. Verify each hourly temperature against the preceding state and store the hourly pass and witness. Allow a proven sequence to reuse its anchor for up to `6 * KEYFRAME_INTERVAL` (`4,320 h`). An unproven transition writes a fresh anchor immediately.
   - Gate `BYTES_SNAP_VDICT` on `unique.len() * 4 <= vals.len() * 3`.
   - Add lossless affine `(base, gcd)` scaling (`SCALED_NUMS` on numeric snapshots, `RUN_KEY_MAJOR_D1_SCALED`/`RUN_KEY_MAJOR_D2_SCALED` on key-major numeric runs, `COL_MODE_D1_SCALED`/`COL_MODE_D2_SCALED` in `SectionKind::Bundle`, and `LOG_NUM_SCALED_BIT` on `LogRows`/`Amendments`).
   - Add bit-rotated split-lane composite key encoding (`KEY_ROTS = [0, 1, 8, 16, 24]` stored in the high nibble of the key lane mask), `BYTES_TRANS_LIST` (`TRANS_U32_DELTA` / `TRANS_U64_HANDLE`) snapshot transforms for dense integer/handle list columns, and an O(N) zero-hash shifted-head/tail matcher in `encode_sparse_patch` (raising the hash matcher cap to `64 KiB`). Live writing and recovery charge the same changed middle plus eight bytes per byte edit so resumed epochs close at the same hour.
   - Keep columns with `≤ 2` epochs and no existing `YearPage`s inline in `column.recent`.
   - Relax `SectionKind::Bundle` grouping from `(first, last, keys)` to `(first, keys)` with per-column `col_span`.
   - Add `SectionKind::Pack` (tag `15`) and `slot: Option<u16>` on `KeyBlockEntry` and `LogBlockEntry`, packing same-table `Bytes` epochs (`≤ 512 KiB`), cross-table small `Role::Final` epochs (`≤ 64 KiB` into `≤ 256 KiB` packs sorted by `(kind, keys, table, col)`), `Role::Final` `KeyBlock`s (`≤ 128 KiB` into `≤ 256 KiB` packs sorted by `(count, table)` to deduplicate identical entity key blocks across tables), and small `LogBlock`s (`≤ 64 KiB` into `≤ 256 KiB` packs), all cached via the existing single-flight `BundleCache`.

[Format admission](1418-recording-cutover-and-form-cache.md) · [Epochs](../../pkg/record/file/epoch.blood) · [Packing](1454-recordings-tightened-after-play.md)
