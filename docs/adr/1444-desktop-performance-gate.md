# 1444. Desktop performance gate and ratcheting baselines

## Context

Desktop performance regresses quietly when work creeps onto a hot path: an extra table read per playback hour, a rebuild on an unchanged hour, a scene record rebuilt every frame, an extra map layer recomposed during export preview scrubbing, or a stored form reassembled from scratch on a sparse seek. Wall-clock timings alone cannot run on hosted CI runners without a desktop GPU or scratch recording, while unit tests alone cannot catch shader, layout, allocator, or end-to-end latency regressions on a real campaign.

The bar for the desktop app on a release build is explicit:

- **Every user interaction except the map's cold load targets under 50 ms on release.** That covers loading, page switching, seeking, playback start, scrolling, zooming, panning, dragging, hovering, and clicking (expand, drill-down, map selection, export preview scrubbing) on both the dashboard and the map. Steady-state playback frames target a **16.67 ms** 60 Hz frame budget; the map's cold load carries a **500 ms** reference target and is still ratcheted so it cannot regress.
- **Memory never regresses.** Every memory scenario and the peak Private Working Set are ratcheted alongside timing. The gate holds no ceiling: a figure may only stay or fall.
- **A state change is the unit.** The app is judged by how long one change of state takes from its input to its finished picture, and by how many it finishes in a second. The target for a change is **1 ms**.
- **Caching never hides slow work.** Every timed interaction is measured **cold** (after releasing all in-memory page, prewarm, renderer, window, form, followed, walk, standing, definition, and reader caches via `release-caches` / `Shell::release_all_caches()`) as well as **warm** (cached).

## Decision

Desktop performance is guarded by two complementary layers that run automatically before code can land:

### 1. Deterministic work-count invariants (run on every CI change)

Work-count tests run inside standard Rust test suites on every PR and `main` run, independent of machine speed or GPU availability. Each test counts exact operations and fails immediately on any regression:

1. **Tables read per playback hour and per scrub**
   - Dashboard live reader (on_reader_tests.rs): `FormCache` and `Reader` work counters verify that advancing playback reads only the declared tables touched by the widget's dataset, that quiet hours read zero form tables, and that scrubbing reads only the tables needed for the target hour.
   - Map playhead host (at_hour/tests.rs): `HourTables::read_work()` verifies that stepping forward reads only tables that changed at that hour (zero tables on a quiet hour) and that scrubbing reads at most the active layers' declared table set.
2. **Rebuilds on a quiet hour**
   - Dashboard live reader (on_reader_tests.rs) and dashboard host (tests.rs): stepping through quiet playback hours triggers zero dataset projections, zero widget model rebuilds, and zero serialized patch bytes.
3. **Records rebuilt on an unchanged frame**
   - Scene builder (tests.rs): redrawing an unchanged frame or panning via a riding slot rebuilds zero scene records (`records_built == 0`), reusing every kept group untouched.
4. **Layers recomposed per export-preview scrub**
   - Map composer and feed (at_hour/tests.rs, feed/tests.rs): `Composer::layers_recomposed()` verifies that forward export-preview steps recompose zero unaffected layers and that jumps recompose only the reset layers and their transitive dependents.
5. **Forms reassembled per seek**
   - Stored form cache ([back.rs](../../crates/recorder-forms/src/back.rs), on_reader_tests.rs): forward quiet seeks and repeat-hour seeks reassemble zero forms from scratch (`forms_full == 0`, `forms_incremental == 0`), and sparse forward seeks resolve only changed rows (`O(changed)`, verified invariant between 32-row and 256-row campaigns).

### 2. Timed release gate with cold/warm ratcheting baselines

[check-desktop-perf.py](../../tools/check-desktop-perf.py) (also invoked via `python tools/dev.py perf-gate`) enforces release timings and memory against [desktop-baseline.toml](../../perf/desktop-baseline.toml), wired into `python tools/ci.py check` ([ci.toml](../../tools/ci.toml)) as the `desktop-perf` job:

- **Operations timed on release headless runs** (seeded with warm GPU/pipeline startup caches, with `release-caches` executed before every cold measurement so caches never mask slow work). A timed wait takes its next turn as soon as the app is woken or a 60 Hz frame is due, and ends once the GPU has finished the picture, so a reading is the time to the finished picture and never a count of 16.67 ms steps:
  - **Recording (`500 ms` reference target):**
    - First open: from the script's start, in a fresh data folder, until the app has settled with nothing left to derive from the recording. The timed steps after it never race that work. With both game folders set the app starts on the map, and Settings keeps the map behind it, so this process starts with no recording, shows the gate's start page (a dashboard page with no map tile, and neither timed page), and only then loads one: no map and neither timed page is made before its own timer starts. The memory pass loads its recording the same way.
  - **Dashboard (all `< 50 ms` target; playback frame p50 `< 16.67 ms`):**
    - Pages: first visit of page A and of page B (caches released before each), warm return to page A.
    - Seeking: cold p50 (caches released before every seek hour) and warm p50.
    - Playback: cold start (caches released), warm start, playback frame p50 (`16.67 ms` target) and p95 (`50 ms` target).
    - Scrolling: page wheel scroll cold p50 (caches released) and warm p50.
    - Zooming: chart wheel zoom cold p50 (caches released) and warm p50.
    - Panning: zoomed chart drag pan cold p50 (caches released) and warm p50.
    - Dragging: timeline scrub drag cold p50 (caches released) and warm p50.
    - Hovering & clicking: hover tooltip cold/warm p50, click expand cold/warm, click drill-down cold/warm.
    - State storm (`1 ms` target): 300 seeded changes (seeks within a day, seeks anywhere in the campaign, page switches), each timed from its input to its finished picture. The gate holds the wall time of one change (the storm's seconds over its changes) and the p50 and p95 of each kind. A storm in which any change does not finish has no reading and fails.
  - **Map (all `< 50 ms` target except its loads):**
    - First-ever load: `Go: Map` until pictured in a fresh data folder, every derived disk cache empty (**exempt from 50 ms bar**, `500 ms` reference target, still ratcheted).
    - Load in a second process over the same data folder, from that process's script start, with nothing in memory and every disk cache written (`500 ms` reference target).
    - The gate reads how many maps each process made from its end snapshot (two in the first, one in the second) and fails on any other count: a start-up that opens the map by itself would otherwise leave a timer measuring the rest of a load.
    - Leaving the map for the dashboard, and coming back to the map, in the same process.
    - State storm (`1 ms` target): 200 seeded seeks, near and far, as on the dashboard, on the map as it loaded; and 30 more after the zoom, pan, hover, click and drag steps have used it.
    - Dragging: on both surfaces the gate also holds the slowest time a drag's picture took to settle once released.
    - Seeking: cold p50 (caches released before every seek hour) and warm p50.
    - Zooming: map wheel zoom cold p50 (caches released) and warm p50.
    - Panning: map middle-drag pan cold p50 (caches released) and warm p50.
    - Dragging: timeline scrub drag cold p50 (caches released) and warm p50.
    - Hovering & clicking: map pointer hover cold/warm p50, map click cold/warm.
    - Export preview scrubbing: cold jump p50 (caches released before every jump), warm jump p50, Preview Date drag frame p50, and distinct shown hours during a continuous drag (`distinctShownHoursDuringDrag >= 2` so dragging never starves the preview picture until mouse-up), and a finite `settleAfterUpMs` in every trial, so a preview that moves during the drag but never shows the released hour fails.
  - **Memory (ratcheted, no ceiling):**
    - Every scenario (`library`, `analytics_idle`, `analytics_play`, `map_open`, `after_map` Private WS, and Commit where measured) plus peak Private WS across the passes.
- **Trials and spread:** the passes run three times. A reading is the median of its trials, and its spread is half the range between them. A baseline stores both. The hours an export-preview drag shows are the median trial's too; its settle after mouse-up must happen in every trial.
- **Noise is measured, never a fixed size:** a reading may sit `max(baseline * noise_pct, spread * noise_spreads)` from its baseline (`10%` or three spreads; `5%` for memory). No allowance is a number of milliseconds or MiB, so a 1 ms operation is judged as closely as a 100 ms one and can tighten like one.
- **The host is named, and a busier one is not judged:** every run prints the share of the machine other processes used during the timed steps, and a baseline records that share (`host_busy`) from the run that set it. When a later run's host is busier by more than `host_margin`, a timing that reads slower is reported as not judged and does not fail: it is not evidence. A timing that reads faster there still tightens, a missing reading still fails, and memory is judged whatever the host is doing.
- **Target reporting:** every timed run prints the measured figure, committed baseline, allowed figure (`baseline + noise`), target (`1 ms` for a storm change, `16.67 ms` for a playback frame, `500 ms` for a map load, `50 ms` otherwise), and how many times over the target it stands.
- **Ratchet-down-only rule:**
  - **Regression fails:** any operation or memory metric above `baseline + noise`, an export-preview drag that shows fewer than 2 distinct hours mid-drag, or any missing/timed-out step fails the gate.
  - **Improvement tightens:** any operation or memory metric below `baseline - noise` fails until `python tools/check-desktop-perf.py --tighten` locks the new lower number and this run's spread into [desktop-baseline.toml](../../perf/desktop-baseline.toml). Tightening only ever lowers improved metrics and never raises unchanged ones.
  - **No quiet loosening in git:** `--against REF` compares `perf/desktop-baseline.toml` against `REF` on every CI and local `ci.py check` run and rejects any increased baseline, increased spread, widened noise policy, or removed metric unless `--allow-increase` is explicitly passed after maintainer sign-off.
  - **A rise states its reason:** a change that trades one figure for another (memory held so a return costs one frame) raises a baseline with `--tighten --raise NAME=WHY`. The entry then carries `raised = "WHY"`, the check prints the old figure, the new one and the reason, and the ratchet accepts the rise only while that reason is newly stated on that entry. The reason is dropped when the figure next tightens. A baseline measured on another recording, page pair or size than `REF`'s is not comparable: the gate says so and compares nothing.
  - **One recording:** the baseline names the SHA-256 of the recording it was measured on, and the timed pass runs only on that recording.
  - **The gate's own pages:** [desktop-pages.json](../../perf/desktop-pages.json) holds three pages (a start page, page A and page B), and every timed and memory run installs it as the pages the app reads. The product's built-in pages can be rearranged, renamed or removed without moving a reading. The baseline names that file's SHA-256, a changed file needs a new baseline, and a run fails when the app did not picture those pages or when one of their widgets is not built.
- **Clean skip where hardware or recording is absent:** where no desktop GPU, no release `battleplan` binary, or no scratch recording (`--recording` / `BATTLEPLAN_PERF_RECORDING`) is available (including hosted CI runners), `check-desktop-perf.py` still validates the baseline schema and git ratchet, then prints `not run here: timed release gate (<reason>)` and exits 0 so `tools/ci.py` surfaces the skip in its summary without false failures.

## Running locally

```powershell
python tools/cargo.py build --release -p app-shell --bin battleplan
python tools/dev.py perf-gate --recording <scratch-name-or-path> --scratch <scratch-dir>
# Keep every trial's measure.json (per-pass CPU, per-change storm timings, map load stages):
python tools/dev.py perf-gate --recording <scratch-name-or-path> --scratch <scratch-dir> --keep <folder>
# Lock in improvements when a faster run triggers a ratchet update:
python tools/dev.py perf-gate --recording <scratch-name-or-path> --scratch <scratch-dir> --tighten
# Include the timed pass automatically inside `python tools/ci.py check`:
$env:BATTLEPLAN_PERF_RECORDING = "<scratch-name-or-path>"
$env:BATTLEPLAN_DEV_SCRATCH = "<scratch-dir>"
python tools/ci.py check
```

[Baseline](../../perf/desktop-baseline.toml) · [Perf gate](../../tools/check-desktop-perf.py) · [CI manifest](../../tools/ci.toml) · [Memory bench](../../tools/local/memory_bench.py) · [Headless measurements](../../crates/app-runtime/src/measure.rs) · [Form cache](../../crates/recorder-forms/src/back.rs) · Live reader tests · Scene tests · Viewer layer tests
