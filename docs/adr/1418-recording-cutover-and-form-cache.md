# 1418. Recording format 1, raw-facts evolution, and versioned form cache

> Superseded in part by [ADR 1448](1448-format-2-compact-recordings-and-local-form-cache.md): Format 2 (`FORMAT = 2`) moves derived forms and carry tables out of `.battleplan` files into a persistent, content-addressed local sidecar cache and replaces Format 1's epoch encodings (pre-release Format 1 files are refused as `Refused::OlderFormat`, which names the last nightly that opens them). Raw-facts monotonic schema evolution (`schema-v1.json`) and the queue that derives forms (section 6) remain in effect.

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

- **Immutable raw facts** include `TableId::Recorded(_)` tables, `Root.facts` packs, `recorder.records`, per-run lexicons, and recorder-owned hidden tables (`recorder.reads`, `recorder.timings`, `recorder.strings`, `recorder.texts`), which are stamped `derived: false` in `FormDecl`. Raw facts are never rewritten when derived forms change. A rebuild preserves the caller's continuation state in `recorder.resume` and starts a fresh compaction cycle because `format.settled` and `format.pending` describe offsets in the source file.
- **Rebuildable derived form cache**: Every dataset form (each dataset whose declaration says `stored: Stored::Form(..)`), `map.engaged`, all companion forms (`#table`, `#series`, `#children`, `#counts`, `#amended`, `#gone`), and `TableId::Carry(_)` tables, stamped `derived: true` with `version: u32` in `FormDecl`.

### 3. Raw facts evolution rule and CI enforcement

From format 1 onward, all changes to raw recorded facts must obey these monotonic rules:

1. **Additive tables only**: New recorded tables receive new `TableId::Recorded(id)` discriminants. Existing discriminants are never removed, reused, or changed between `Shape::State` and `Shape::Log`. Readers ignore unknown `TableId::Recorded(_)` entries and report absent known tables as `NotRecorded`.
2. **Additive trailing columns only**: New columns on a recorded table are appended at the end (`Field::Value(n)` for `n >= previous_len`). Existing column indices, storage `ColumnKind` (`Number` vs `Bytes`), and `Kind` width/signedness never change. Retired columns stay in place as unrecorded tombstones.
3. **Honest absence on older files**: When a recorded table in a file from an earlier released format has fewer value columns than this build's schema and all overlapping columns match `ColumnKind`, the table opens cleanly: columns `0..recorded_len` read normally and trailing columns `recorded_len..schema_len` read as `Cell::Unrecorded` (never zero, blank, or guessed). Extra trailing columns from a compatible writer are ignored. An overlapping column whose `ColumnKind` disagrees is refused by name (`changed table`).
4. **Forward-compatible container metadata**: `Root`, `FormDecl`, `RunDir`, and `TableSpec` end with a length-prefixed tagged extension list (`0` when empty). Readers skip unknown extension tags, and unknown `Root.named` / `Root.facts` entries are ignored.

**CI enforcement**: [schema-v1.json](../../crates/recording-format/schema-v1.json) commits the format 1 baseline for every `TableId::ALL` discriminant, its shape, key bit width, and ordered columns, each with its name, kind, storage and the display step its numbers are stored in (`facts` names the column facts the file records). Two checks enforce monotonicity:

- `every_released_recorded_table_and_column_stays_as_it_was` in [schema_tests.rs](../../crates/recording-format/src/schema_tests.rs), run by the `recording-schema-test` job in [ci.toml](../../tools/ci.toml) whenever `recording-format`, `replay-data` or a `replay-rows*` crate changes, builds the schema from the compiled `TableId::ALL` (`shape`, `key_bits`, `Kind`, `ColumnKind`, `display_step`) and compares it with `schema-v1.json`, failing by table and column name on any removal, rename, reordering, type change or step change. A new table, a trailing column, or a column fact the file does not record yet fails until `BATTLEPLAN_BLESS=1` writes it into the file; once recorded, the fact may never change. A missing or unreadable file is restored from git, never written from scratch. The schema does not cover the layouts inside `Opaque` columns (the `value_struct!` records and their steps), so those are not guarded yet.
- `tools/check-recording-schema.py` (registered as the `recording-schema` job in [ci.toml](../../tools/ci.toml)) compares `schema-v1.json` with its copy at the merge base, so a pull request that edits the file and the code together still cannot take anything away.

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

### 6. The queue that derives

The CLI and desktop share one queue (`recorder-forms/src/rebuild/queue.rs`). A task derives one dataset with all its forms, on a thread of its own, as many at once as there are logical processors.

- **What is on screen comes first, and at once.** The desktop app gives the queue a `Demand`: the forms the shown page reads, or the map's when the map is in front. It changes the demand as the user moves, and the queue reads it at every choice it makes. A wanted form is derived and published alone, without the others of its dataset. If a task already derives it among others, it is derived a second time beside that task, because one form costs far less than waiting for dozens. Tasks the page does not want run one priority step lower, below the game as well, so the wanted ones start even while every core has a task. A task looks at the demand again every 256 hours of the campaign, and rises or sinks with it. A caller without a page waits for everything, so nothing is lowered for it.
- **Memory is checked before a task starts.** A task is charged 16 MiB, 100 bytes for each value its tables hold at one time and four times its largest log block, all of it known from the run directories. The key lists that tasks share are charged once. On the Spain campaign this gives 2.8 GB for all 76 datasets, which were measured to hold 1.6 GB one by one (118 MB at most), and 0.9 GB for the largest 16 against 0.9 GB measured. The queue is charged the larger of that sum and what the process has grown by, and may use half of the memory that would be free without it. A task checks again between two sessions of the campaign and waits there while the queue is over its half and another task can go on. With nothing else running, a task always starts.
- **Nothing is decoded in order to plan.** The largest charge goes first. On Spain that order ends within 6% of the best possible time on 4, 8 and 16 cores. What a join between two sessions needs, and the shared token texts, are read by the tasks that use them.
- **A failure costs one dataset.** The others are derived and shown, and the recording says that its analytics are not all up to date. A rebuild that writes one file stops at the first failure instead.
- **Publishing does not queue behind other work.** The file is checked, and its rows file written, before the reader is touched. Whoever holds the reader next attaches everything that is ready in one step. The page has the data before the file is flushed to disk, because a flush can wait for seconds on a busy disk. The file is flushed once and gets its name only then, so a file cut off by a crash or a power cut is never read: the next open ignores what has no name and derives it again.

A bucket processes its runs in parent order and streams closed epochs straight to the shared output sink. Flush snapshots at 256 KiB and open epoch parts at 512 KiB of allocated buffer capacity. Each active column can keep a partial buffer, so keeping these small leaves room for more concurrent folds. A streaming shard only publishes a finished directory, so it can skip the intermediate directory deltas used to resume a live file. On finishing the shard, release its table writers and place the year pages directly into the shared sink. The final merge retains only the page extents and table metadata. Each writer shares the run's base lexicon and caches only the new strings it uses.

Open just the tables and columns each instance reads. When folds use lexical tokens, the first of them seeds a single immutable text pool from the first available token snapshot. Replay every row and standing from its own run, reuse a shared ID only for byte-identical text and keep new values local to that store. This also applies to restored join snapshots. Advance a state stream at its next change, epoch boundary or standing change. Release exhausted cursors, completed first-hour streams and initial change buffers as soon as their values are in the store. Logs observe the live recorder's hourly retention rules. The recorder and rebuild share the same carry writer. It packs records into a contiguous byte buffer, marks surviving prior ordinals during a full rewrite and releases that full buffer before the next hour. Packed rows compact in place before merging insertions.

Capture carry at the branch join hour, including interior reloads and folds which take up the load hour. Replay a one-hour fold against the live store for log inputs or an immediate handoff at the parent's end to its sole child. For a deferred state replay, keep compressed records and a compressed store snapshot. Move the writer checkpoint to its last consumer. At run end, release the input and fold state before flushing the shard whenever the final hour needs no checkpoint. The child inherits history spans, series and open log rows through the same join and gap rules as a live recording.

### 7. Immediate open and background analytics refresh

Rebuilding 210 stale forms over 65,107 hours takes several hundred CPU-seconds. Opening the recording must stay independent of that work.

- **Immediate open with background single-file refresh**: The desktop app (`Shell`) opens every recording immediately via `Recorded::open_path_immediate`, without rebuilding derived forms on the open path. The map and every widget whose datasets require no stale form render immediately. A widget waits for every dataset it reads, not only its first: one whose side table (a table of names beside its rows, such as Research History's `research.technologies` or a timeline's idea names) is still being brought up to date shows `Body::UpdatingAnalytics` too, rather than drawing its rows with every name missing or every slot read as empty, which a stale copy of the Spain test campaign did (the owner's report, December 2026). If `Recorded.views` is `Views::Stale { .. }` or `Views::Updating`, `Shell` starts a dedicated background refresh thread (outside `Shell.pool` so UI reads and headless `settle` are never starved) calling `io::refresh_analytics`.
- **Single-file rule and live in-place swap**: `Recorded` opens recording files with shared delete access (`file::reading`, setting `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE` on Windows) so a writable recording's sibling temporary file (`.refresh.tmp`) atomically renames over the recording while the initial open handle stays valid on the old inode. No cache file or lock file ever outlives the update beside the recording. When the background refresh finishes, `Shell` swaps the open `Reader` in place, emits `CampaignEvent::AnalyticsUpdated` (updating `recording.revision` and notices while preserving branch, playhead, playback state, detail windows, and camera, and clearing any transient library-watcher move check), clears the updating state, and calls `Dashboard::refresh_not_up_to_date` so previously waiting widgets re-read and draw themselves automatically with no reopen.
- **Upgrade progress** runs along the bottom edge of the recording’s own Archive row. The bar uses the same space as the row so the list stays in place. It switches from a moving indicator to measured progress when the worker reports a total. Hovering the save shows “Upgrading save format” and the percentage when available. It follows the recording through campaign switches and disappears when the job ends. Widgets waiting for the upgrade (`Found::NotUpToDate`) keep their resting time chip and show `Waiting For Save Upgrade` (with the upgrade percentage when available) below the busy dots (`Body::UpdatingAnalytics` with `quiet: false`). The top bar stays available for shared page reads.
- **Cross-process per-file refresh lock**: Concurrent refreshes of the same canonical path serialize through an OS-level lock that writes nothing beside the recording: a Windows named kernel mutex (`Local\BattlePlan.Refresh.<fnv1a_128>`) paired with a process-local active set, or a lock file in `std::env::temp_dir()` on Unix. Both OS primitives release automatically if a process crashes.
- **Defined outcomes**:
  - **Read-only recording**: Opens immediately; when the recording is read-only (`permissions().readonly()`), the background refresh writes directly into `std::env::temp_dir()` (`TempReadFile`, deleted on drop) so nothing is created beside the recording, swaps to `Views::ThisSession`, and leaves the source untouched.
  - **Still being recorded.** With an open run or unsaved changes after the saved revision, playback opens the saved revision. Stale views report `Views::StillRecording` and show `Analytics Not Up To Date`. Only the recorder can publish or discard the pending changes.
  - **A writer resumes or the file changes during a refresh.** Before replacing the file, the refresh takes the recorder's writer lock and checks that the path still names the original file at the original revision. It holds that lock through the rename. A busy writer or a changed file causes the refresh to discard its temporary output.
  - **Cancelled open or closed recording mid-update**: Closing or switching away sets the refresh's atomic cancel flag; the refresh aborts at the next chunk/hour check, removes `.refresh.tmp`, releases the lock, and leaves the original file untouched.
  - **Two windows on one recording**: The second window opens immediately, sees `Views::Updating`, and waits on the per-file refresh lock without duplicating the fold. When the first window finishes and renames the updated file into place, the second re-checks the file, sees all forms current, and swaps directly to the refreshed reader. If the first window cancels, the second acquires the lock and completes the refresh.
  - **App closed mid-update**: `Shell::finish()` and `Drop for Shell` cancel and join all background refresh threads before process exit, ensuring `.refresh.tmp` is removed and the original file remains intact.
  - **Failed update**: The recording stays open on its original untouched file, `.refresh.tmp` is deleted, `Views::NotUpdated` raises `Notice::Analytics` (`ANALYTICS_NOT_UPDATED`), and stale widgets transition from `Body::UpdatingAnalytics` to `Body::NotUpToDate`.
- **Command-line and tray-app reads**:
  - `recording info`, `recording branches`, and the tray app's library listing open immediately without rewriting the file; `recording info` reports `analytics.state` honestly as `"current"`, `"updating"`, `"stale"` (with `staleGroups` / `totalGroups`), `"thisSessionOnly"`, `"stillRecording"`, or `"notUpdated"`.
  - `data read` and `data export` open immediately; if the requested dataset (and `world.holders` when needed) requires no stale form, they read immediately without rewriting. If it requires a stale form on a finished recording, they coordinate on the per-file refresh lock (waiting for an in-flight desktop refresh or running the refresh synchronously) so they never print a stale reading as current; on a recording still being recorded they refuse by name (`data.notUpToDate`).
  - `render`, `export`, and any command needing full derived views refresh through the same serialized forms-aware open (`recorder_forms::recorded::open`).
- **Every app binary refreshes**: The refresh lives in `recorder-forms` (`recorder_forms::recorded`), which every app binary links, so `battleplan.exe`, `battleplan-dev` (including `dev-app`, which inherits `release` optimization for all fold crates), and `battleplan-cli` share the exact same rebuild and locking engine. The plain reader in `replay` never refreshes or loads the form cache, so the collector, the recorder and the map's own reader open recordings the same way whatever else is built alongside them.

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
