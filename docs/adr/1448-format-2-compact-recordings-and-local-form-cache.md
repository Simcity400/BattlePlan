# 1448. Format 2 compact recordings and persistent local form cache

## Context

Format 1 embedded every derived analytics form (~200 form groups), its companion tables, its `Carry` tables, and its derived BLAKE3 key blocks inside every `.battleplan` file. Measurements on long campaigns showed that:

- Derived forms, `Carry` tables, and derived key blocks accounted for **45% of file size** (273 MB of 608 MB on a 4.2-year Millennium Dawn campaign; ~470 MB of 1,044 MB on a 7.4-year Spain campaign) and forced long finalization stalls while rebuilding and compacting derived sections.
- In-place refresh rewrote the entire `.battleplan` file on disk whenever any form changed, broke persistence for read-only/shared `.battleplan` files, and blocked single-dataset CLI queries behind a full 200-group rebuild.
- On the remaining raw tables, Format 1's fixed-width bitpacking (`pack_signed`) was poisoned by `OPTIONAL_NONE = i64::MIN` and single outliers, hour-major change runs broke temporal locality for high-churn hourly numeric columns, byte-edit payloads repeated identical values verbatim, `CloseRules::LIVE` split columns into tiny epochs (e.g. 24-hour epochs on busy tables), and `layout_background`'s 256 KiB Zstd window skipped compressing large raw epochs.

## Decision

### 1. Format 2 (`FORMAT = 2`, superseded by [Format 3](1449-format-3-compact-recordings.md))

- Bump `recording_format::FORMAT` from `1` to `2` under `BPRECORD`. Pre-release Format 1 files (`format < FORMAT`) are refused by name as `Refused::OlderFormat`.
- Raw recorded table schemas remain monotonic extensions of `schema-v1.json` (`recording-schema` CI check).
- Every recorded fact remains strictly lossless at exact hourly resolution.

### 2. Compact lossless Format 2 codecs and epoch cadence

- **Key-major numeric change runs (`RUN_KEY_MAJOR_D1` / `RUN_KEY_MAJOR_D2`)**: When a numeric change run has at least 64 changes and at least 3 changes per active ordinal, group changes by 1,024-key chunk and key ordinal, storing per-key hour delta-of-deltas (`hd - prev_hd`) and adaptive first-order (`d1`) or second-order (`d2`) zigzag-varint value deltas. Narrow `ChunkRange` reads skip untouched chunks entirely during both snapshot and change-run decode; point-in-time `cells()` reads stop at the requested hour (`epoch_into_chunks_upto`).
- **Hour-major improvements (`RUN_HOUR_MAJOR`)**: Key deltas use varint streams instead of fixed-width bitpacking; numeric streams adaptively pick the smallest of fixed-width `NUM_PACKED`, `NUM_VARINT_D1`, and per-key `NUM_VARINT_D2`; byte-edit streams adaptively pick `EDITS_INLINE` or a per-epoch deduplicated middle-slice dictionary (`EDITS_DICT`).
- **Adaptive snapshot numbers (`VARINT_NUMS`)**: Snapshot chunks adaptively choose zigzag-varint over fixed-width `pack_signed` whenever outliers make bitpacking larger.
- **No `i64::MIN` sentinel poisoning**: `OptionalI32`, `OptionalU32`, `OptionalI64`, and `OptionalU64` `None` cells are written as `Cell::Missing(NONE)` instead of `OPTIONAL_NONE = i64::MIN`.
- **Longer epochs and settled compression**: `CloseRules::LIVE` uses `(r: 32, floor: 720h, ceiling: HOURS_A_YEAR)`. `SETTLED_WINDOW_LOG` is raised to `22` (4 MiB), and finalization (`Cycles::end`) uses parallel Zstd level 12 (`layout_settled`).

### 3. Raw-only `.battleplan` files + persistent, lazy local sidecar cache

- **Raw-only recording**: `LiveWriter` uses `NoForms`, writing only raw `TableId::Recorded(_)` tables, `Root.facts`, `recorder.records`, lexicons, and `derived: false` recorder marks (`recorder.reads`, `recorder.timings`). Derived forms and `Carry` tables are never embedded in `.battleplan` files, eliminating derived-form overhead during live recording and keeping finalization fast.
- **Content-addressed local cache (`LocalFormCache`)**: Derived forms live in per-recording directories under `%LOCALAPPDATA%\BattlePlan\viewer\form-cache\<fingerprint>\` on Windows (`$XDG_CACHE_HOME/battleplan/viewer/form-cache/<fingerprint>/` on Unix, overridable via `BATTLEPLAN_FORM_CACHE`), where the fingerprint hashes the cache version and the recording's identity (`RecordingFile::identity().root`), and LRU-evicted at a 2 GiB cap (`BATTLEPLAN_FORM_CACHE_MAX_BYTES`). The cache version (`CACHE_VERSION` in `local_cache.rs`) goes up when what every derivation shares changes its answers; a dataset's own change bumps only that dataset, and a change to how game content is read raises `CONTENT_STEP` (in `recorder-forms`), which outdates the header and only the datasets that say they read content. A dataset that says it does not is not handed the game's definitions, which a test checks for every one of them. Folders of an earlier version are never read again and leave with the LRU.
- **What the content lacked names the folder too**: Most derivations read definitions, and a recording that relies on the installed game takes them from there. Results made with the recorded content are the recording's own, whether the game is there today or not: their folder is named by the recording alone, and opening takes them without looking at the game. When a layer was missing, changed or not compared, a key of exactly that (`Definitions::lacking`) joins the fingerprint, so those results are found again only while the same is lacking. What was made after a file of the content could not be read, or was met changed, goes to a folder of that one build and is worked out again at the next open. The small files beside them (rows, months, windows, event lists, what a join carries) follow the same rule: a reader that shows anything from another folder than the complete one saves there, until the recording is opened again, and a rows file is named by the very form file it was made from. A command server never uses a reader again that lacked something. The header is saved only when nothing was lacking, beside the complete results and filed under the game's folders, and choosing another game folder works out the analytics of the open recordings again. Until they are ready an open recording keeps the content it had, so old totals never stand beside new names; then its reader is replaced once, and each widget keeps its picture until everything it reads is new. Map playback or an export only delays it. Before this, a recording opened once without the game kept its tags, map speeds and twelve datasets "not recorded" for good.
- **Overlay reading (`OverlaySource`)**: `recording::OverlaySource` merges the primary `.battleplan` file with any number of cached `.form` shard files in memory, remapping overlay `FormId`s cleanly and shifting overlay lexicon `StringId`s at decode time so overlays are independently buildable and collision-free. `.battleplan` files are never mutated on open—read-only and shared files receive identical persistent caching.
- **Priority-scheduled, incremental streaming build**:
  - Desktop (`Shell`) opens recordings immediately, loads any already-cached `.form` overlays, derives the forms on screen first (the shown page's, or the map's when the map is in front; [ADR 1418](1418-recording-cutover-and-form-cache.md), section 6), and attaches each `.form` shard live as it is ready so widgets pop in progressively.
  - CLI `data read` / `data export` build only the 1–2 form groups needed by the requested dataset instead of rebuilding all ~200 groups.

## Links

- [Header version](../../crates/recording-format/src/header.rs)
- [Format 2 epoch codecs](../../crates/recording-format/src/epoch.rs)
- [OverlaySource](../../crates/recording/src/overlay.rs)
- [LocalFormCache](../../crates/recorder-forms/src/local_cache.rs)
- [Per-group cache builder](../../crates/recorder-forms/src/rebuild.rs)
