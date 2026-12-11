# 1418. Recording format 1, raw-facts evolution, and versioned form cache

Rebuilding derived forms across a long campaign (Spain: 65,107 hours across 8 runs, 934 MiB) previously took 61.5–76.6 minutes single-threaded (40–90 ms/hour, climbing over long runs) and rebuilt every form whenever any single form changed. Furthermore, BattlePlan requires full backwards compatibility for recordings from format 1, the first released format, onward: every released recording must open in every later BattlePlan version forever, with raw recorded facts remaining readable and stale derived forms rebuilding automatically on open in seconds.

## Measurements on Spain before changes

Measured on the Spain library recording (8 runs, 65,107 hours; initial copy `ce90bc424996343d6fe7b2394f5a7f1271e4e15ec63a8d17773442f4bd24819e`, 804.85 MiB, and refreshed library copy `b2f2548a03590d1b5fd544c75805063d0c2c7c611eb925b67232273a551eb6f5`, 979,406,431 bytes):

- **Single-threaded full rebuild (`reform.rs`)**: 3,690 s (61.5 min) before `economy.trade-totals` and `economy.licence-totals`, rising to 4,598 s (76.6 min) after they were added (Run 5 alone slowed from 839 s to 1,266 s).
- **Per-hour walk overhead (`Walk::step`)**: Calling `Reader::batch` per hour cost 4.4–5.5 ms/hour, and `has_rows(Read::Log(_))` returned `None`, causing `Followed::analyse` to fail every hour and fall back to scanning all 1.3M–2.46M ordinals across 242 raw tables (~20–40 ms/hour). Direct sequential epoch streaming reduced decoding across all 65,107 hours to ~5.6 s total.
- **Single-threaded folding dominated and climbed within runs** (Run 7: 39.1 ms/hour early to 87.4 ms/hour late, averaging 80.6 ms/hour):
  - `land.equipment-losses-months` (8 instances): 148.0 s across 4,074 hours of Run 7 (45.1% of total), climbing to 11.1 ms/hour on a single instance because `rebuild()` scanned all months in `listed`/`dropped` per month header (`O(M^2)`) on every hour any combat-log table changed.
  - `production.produced-models`: declared `ProductionCountryTotals.units` as a trigger for `rebuild_all`, causing all ~5,000 country/model rows to be rebuilt and re-localized from scratch every single hour (111 s across 8 runs even after parallelizing).
  - `production.produced` (16 instances): ~29 s across 5,000 hours of Run 0 because `held_slots` scanned all `readings` unconditionally, `out.keys()` scanned every key per changed slot, and `prune()` scanned every key every hour.
  - `production.spending-month-totals` (3 instances): 15.9 s in Run 0 / 13.3 s in Run 7 because `publish()` re-emitted unchanged open-month rows every hour.
  - `politics.power-spending` (2 instances): 11.2 s in Run 0 / 8.3 s in Run 7, climbing 2.5× because `sync_slot()` re-emitted every historical item per country and ran an `O(N^2)` linear `Vec::contains` check.
  - `economy.trade-totals` and `economy.licence-totals`: `Totals` dirtied unchanged `Kept` rows via `get_or_insert_with` and cleared `Shown` every hour; `Licences` cleared `Shown` and re-parsed `ProductionModifierTree` for every country whenever any non-licensed production line changed; `Trade` re-parsed `ProductionModifierTree` for every country on any modifier change.
  - `production.lines`: climbed 6× (0.53 to 3.35 ms/hour) because `rebuild()` called `self.shown.clear()` on every change.

## Decision

### 1. Format 1

The first released build writes format 1 (`FORMAT = 1`) under the header magic `BPRECORD`, and the compatibility promise starts there:

- A recording from a development build carries the earlier magic `H4COLUMN` (development formats up to 19) or `H4RP`, and is refused by name with one message (`Refused::DevelopmentBuild`): it was made by a development build of BattlePlan. There is no conversion path. Changing the magic, not only the number, keeps a development file from reading as a newer format, since its numbers run higher than the released ones.
- Every sub-format a recording stores (row format, frame checkpoints, endpoint steps, witnesses, capture identity, coverage policy, recorded executable tables, content and session facts, the resume entry, derived-form state) starts at version 1 with it. A development file never reaches those readers, so each accepts only its current version.
- Any recording with format `1..=FORMAT` opens in every later BattlePlan version. Recordings with format `> FORMAT` are refused by name (`Refused::NewerFormat`).

### 2. Facts separate from derived form cache

Every section in a recording belongs to one of two classes:

- **Immutable raw facts**: `TableId::Recorded(_)` tables, `Root.facts` packs, `Root.named` records (`recorder.records`, `resume`, `format.settled`), per-run lexicons, and recorder-owned hidden tables (`recorder.reads`, `recorder.timings`, `recorder.strings`, `recorder.texts`), which are stamped `derived: false` in `FormDecl`. Raw facts are never rewritten when derived forms change.
- **Rebuildable derived form cache**: Every dataset form (`DECLS`, `STREAMS`, `CHAIN_SERIES`), `map.engaged`, all companion forms (`#table`, `#series`, `#children`, `#counts`, `#amended`, `#gone`), and `TableId::Carry(_)` tables, stamped `derived: true` with `version: u32` in `FormDecl`.

### 3. Raw facts evolution rule and CI enforcement

From format 1 onward, all changes to raw recorded facts must obey these monotonic rules:

1. **Additive tables only**: New recorded tables receive new `TableId::Recorded(id)` discriminants. Existing discriminants are never removed, reused, or changed between `Shape::State` and `Shape::Log`. Readers ignore unknown `TableId::Recorded(_)` entries and report absent known tables as `NotRecorded`.
2. **Additive trailing columns only**: New columns on a recorded table are appended at the end (`Field::Value(n)` for `n >= previous_len`). Existing column indices, storage `ColumnKind` (`Number` vs `Bytes`), and `Kind` width/signedness never change. Retired columns stay in place as unrecorded tombstones.
3. **Honest absence on older files**: When a recorded table in a file from an earlier released format has fewer value columns than this build's schema and all overlapping columns match `ColumnKind`, the table opens cleanly: columns `0..recorded_len` read normally and trailing columns `recorded_len..schema_len` read as `Cell::Unrecorded` (never zero, blank, or guessed). Extra trailing columns from a compatible writer are ignored. An overlapping column whose `ColumnKind` disagrees is refused by name (`changed table`).
4. **Forward-compatible container metadata**: `Root`, `FormDecl`, `RunDir`, and `TableSpec` end with a length-prefixed tagged extension list (`0` when empty). Readers skip unknown extension tags, and unknown `Root.named` / `Root.facts` entries are ignored.

**CI enforcement**: [schema-v1.json](../../crates/recording-format/schema-v1.json) commits the format 1 baseline for every `TableId::ALL` discriminant, its shape, key bit width, and ordered columns. Two checks enforce monotonicity:

- `tools/check-recording-schema.py` (registered as the `recording-schema` job in [ci.toml](../../tools/ci.toml)) validates the baseline structure and verifies that `FORMAT`, every `TableId` discriminant, and `LOGS` remain monotonic extensions of the baseline.
- `recorded_schema_is_monotonic_extension_of_v1_baseline` in [recorded.rs](../../crates/replay/src/campaign/recorded.rs) compares the compiled `TableId::ALL` schemas (`shape`, `key_bits`, `Kind`, `ColumnKind`) against `schema-v1.json`, failing by table and column name on any breaking removal, rename, reordering, or type change.

### 4. What counts as a format change vs. a cache rebuild

- **Cache rebuild (no format change)**: Bumping a dataset's `Descriptor::version` or `engagement_fold::form::VERSION`, changing a derived form's logic, layout, or companions, or adding/removing a derived form. Stale detection identifies only the affected form groups and rebuilds them from raw facts.
- **Additive raw-facts evolution (no format break)**: Appending trailing columns to a recorded table, adding a new recorded table, adding optional metadata extension tags, or adding a new fact pack or named section. Files from every earlier released format remain readable.
- **Breaking format change (forbidden from format 1)**: Altering container framing, epoch encoding, or violating the monotonic table/column rules.

### 5. Per-form version stamps and stale detection

`FormDecl` carries `derived: bool` and `version: u32` (taken from `Descriptor::version` for dataset forms and `engagement_fold::form::VERSION` for `map.engaged`; `0` with `derived: false` for recorder fact forms).

On open, stale detection inspects `Root.forms` in `O(#forms)` (< 1 ms) without reading run directories or extents:

- Each expected derived form group in the current build is **fresh** iff its primary form is declared in `Root.forms` with `derived: true` and `version == expected_version` (and every run holds it).
- Otherwise it is **stale**. Removed derived forms no longer in the build are dropped when a rebuild runs.
- A stored form is read only under the version that wrote it. Every read of a derived form names the version it reads (`recording::Reader::form(name, version)`, through `recorder_forms::cache::stored`, which takes the version from the expected groups), so a form declared at another version, or one a mandatory read finds undeclared, is never decoded under this build's layout: the read is refused as `NOT_CURRENT` (analytics not up to date), with the player's reason chosen by whether the file is still open for recording. The same holds when a later session takes up an earlier session's carry (`carry::parent_form`). Recorded facts (`derived: false`) are never stale and are read by name alone.
- A file has one declaration per form name, so a later session of another version that takes a recording up (`FileWriter::resume`) never stamps its own version over bytes an earlier session wrote: the declaration drops to version `0`, which no build expects, and the group reads stale until the file is next opened finished and rebuilt (`FormRegistry::form`).
- Fresh forms and all raw fact tables are copied verbatim as raw compressed extents (zero decompression, zero recompression), with copied year pages compressed in parallel. Extents are read in file order and merged into reads of up to 8 MiB across gaps of up to 128 KiB, so a copy makes a few large reads rather than thousands of small ones.

### 6. Parallel chunked rebuild and shared decoding

Rebuilding a set of stale form groups `S` uses four complementary techniques:

1. **Minimal shared chunked decoding**: Compute the union of raw `(RecordedTable, columns, keyed)` inputs required by `S` only. Partition each run into time chunks (`DEFAULT_CHUNK_HOURS = 4320`, six game months). For each chunk, decode the overlapping raw column epochs once in parallel across cores into compact per-hour deltas shared read-only by every form group in `S`, matching live-recording log retention (`forget_run` per hour on raw `LOGS` tables).
2. **Parallel by form**: Small rebuilds give each stale form group its own `ShardWorker`. Full rebuilds keep only the heaviest individual instances (`map.engaged`, `production.losses`, `land.equipment-losses-months`, `land.losses-month-totals`, military/land `production.spending`, `production.produced-models`, `land.battle-details`, `production.lines`, `production.spending-month-totals`, political `politics.power-spending`, `land.leader-career`, `wars.casualty-breakdown`) on dedicated workers and bundle the remaining ~185 forms into balanced input-affinity buckets sorted by their primary non-holder input table (~56 workers total instead of 102), scheduled heaviest-first so workers share stores over common tables and saturate cores without chunk-tail stragglers. Each worker folds, writes its form and carry tables into an independent `ShardWriter` backed by a shared `LexiconWriter` using `CloseRules::LIVE`, compresses closed epochs lock-free in parallel, and streams compressed extents directly to the output sink in sequential-run rebuilds so peak memory stays bounded.
3. **Parallel across runs**: When rebuilding a small subset of non-carried forms (`<= 8` groups with no cross-run `BranchStart` carry), all runs fold in parallel before merging into the output file in run order.
4. **Exact carry and branches**: Carried `Seed::BranchStart` forms process runs in parent-before-child order, handing off parent carry state (including `Fold::reach` replay against the live in-memory store, `Fold::joined`, `takes_up_load_hour` load-hour take-up, history spans, and open log rows) directly in memory from each parent run to its child runs without re-reading the destination file via `Replayer` or committing intermediate runs. `KEPT_LAW` carry tables, `take_changed`, `settle_day`, `#amended` log rows, and `#gone` series tombstones remain identical to sequential live recording — including mid-run save reloads where a child run joins an earlier hour of its parent.
5. **Hot-fold algorithmic fixes**: The climbing `O(N^2)` / `O(M^2)` / full-clear defects in `land.equipment-losses-months`, `land.losses-month-totals`, `politics.power-spending`, `production.produced-models`, `production.spending-month-totals`, `production.produced`, `production.lines`, `economy.totals`, `economy.licences`, and `economy.trade` are fixed in the shared fold crates so both offline rebuilds and the live recorder benefit.

### 7. Automatic refresh on open

- **Automatic refresh on open**: When opening a finished recording (`open.is_empty()`) with stale forms, `Recorded::open_with` refreshes stale form groups automatically. When the recording path is writable, the refreshed file is written to a sibling temporary file and atomically renamed into place so subsequent opens pay zero rebuild cost; when read-only or locked, the rebuilt temporary file backs the open reader (`TempReadFile`, removed on drop) without mutating the source path.
- **Every ordinary open, and never a failed one**: the library, a path on the command line, a file association or a second instance handing its path on, a dropped file and the file picker all open through the same saved-revision open, so all of them refresh. A file still listed as open for recording is never rewritten on open, since the recorder may take it up again; a rebuild that fails (other than by the user's cancel) leaves the source untouched. Neither stops the recording opening: it opens with the forms it holds, every view that needs a stale one says Analytics Not Up To Date with the reason instead of reading it (§5, ADR 1397), and the open reports how its forms stand (`Recorded::views`: current, updated for this session only, kept because the file is still open for recording, or not updated), which Recording Details names in plain words under Analytics.
- **Every app binary refreshes.** The refresh lives behind `replay`'s `recording` feature, which `app-details` turns on for the open it owns, so `battleplan.exe`, the dev binary `battleplan-dev` (any profile, `dev-app` included) and `battleplan-cli` all bring a stale recording up to date the same way, and a `dev-app` picture shows what a user's app shows. Under `dev-app` the fold crates are built unoptimized, so the first open of a stale copy takes longer than under `--release`; it is still once per file.

## Measured results on Spain after changes

Measured on the refreshed Spain library recording (`b2f2548a03590d1b5fd544c75805063d0c2c7c611eb925b67232273a551eb6f5`, 979,406,431 bytes → 982,636,859 bytes in development format 19, 8 runs, 65,107 hours, 199 form groups):

| Workload | Before | After | Speedup |
| --- | --- | --- | --- |
| Full rebuild (all 199 form groups, development format 18→19) | 4,598 s (76.6 min) | **112.17 s** (1 min 52 s) | **41.0×** |
| Run 5 full rebuild (13,778 hours) | 1,266 s | **28.83 s** | **43.9×** |
| 1-form rebuild (`economy.licence-totals`) | 4,598 s | **13.35 s** | **344×** |
| 1-form rebuild (`land.equipment-losses-months?ledger=combat&stack=type`) | 4,598 s | **17.86 s** | **257×** |
| 1-form rebuild (`map.engaged`) | 4,598 s | **23.19 s** | **198×** |
| 1-form rebuild (`production.lines`) | 4,598 s | **24.44 s** | **188×** |
| 1-form rebuild (`production.produced-models`, heaviest single form) | 4,598 s | **55.03 s** | **83.6×** |
| 3-form rebuild (`equipment-losses-months` + `power-spending` + `licence-totals`) | 4,598 s | **35.89 s** | **128×** |
| Live recorder fold cost, Run 0 (5,000h, 1936) | — | **3.71 ms/h** (flat 2.88→2.84 ms/h) | — |
| Live recorder fold cost, Run 7 (4,074h, 1943) | 80.57 ms/h (39.1→87.4 ms/h) | **19.85 ms/h** (15.13→24.07 ms/h) | **4.1×** |

[Header and format check](../../crates/recording-format/src/header.rs) · [Form declarations](../../crates/recording-format/src/forms.rs) · [Reader compatibility](../../crates/recording/src/file.rs) · [Form cache and rebuild](../../crates/recorder-forms/src/lib.rs) · [Schema baseline](../../crates/recording-format/schema-v1.json)
