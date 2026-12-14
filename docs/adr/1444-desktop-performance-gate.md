# 1444. Desktop performance gate and ratcheting baselines

## Context

Desktop performance regresses quietly when work creeps onto a hot path: an extra table read per playback hour, a rebuild on an unchanged hour, a scene record rebuilt every frame, an extra map layer recomposed during export preview scrubbing, or a stored form reassembled from scratch on a sparse seek. Wall-clock timings alone cannot run on hosted CI runners without a desktop GPU or scratch recording, while unit tests alone cannot catch shader, layout, allocator, or end-to-end latency regressions on a real campaign.

The bar for the desktop app on a release build is explicit:

- **Every user interaction except the map's cold load targets under 50 ms on release.** That covers loading, page switching, seeking, playback start, scrolling, zooming, panning, dragging, hovering, and clicking (expand, drill-down, map selection, export preview scrubbing) on both the dashboard and the map. Steady-state playback frames target a **16.67 ms** 60 Hz frame budget; the map's cold load carries ADR 1436's **500 ms** reference target and is still ratcheted so it cannot regress.
- **Memory never regresses.** Every ADR 1431 scenario and peak Private Working Set (`< 1,000,000,000` B hard ceiling) is ratcheted alongside timing.
- **Caching never hides slow work.** Every timed interaction is measured **cold** (after releasing all in-memory page, prewarm, renderer, window, form, followed, walk, standing, definition, and reader caches via `release-caches` / `Shell::release_all_caches()`) as well as **warm** (cached).

## Decision

Desktop performance is guarded by two complementary layers that run automatically before code can land:

### 1. Deterministic work-count invariants (run on every CI change)

Work-count tests run inside standard Rust test suites on every PR and `main` run, independent of machine speed or GPU availability. Each test counts exact operations and fails immediately on any regression:

1. **Tables read per playback hour and per scrub**
   - Dashboard live reader ([on_reader_tests.rs](../../crates/dashboard-live/src/on_reader_tests.rs)): `FormCache` and `Reader` work counters verify that advancing playback reads only the declared tables touched by the widget's dataset, that quiet hours read zero form tables, and that scrubbing reads only the tables needed for the target hour.
   - Map playhead host ([at_hour/tests.rs](../../crates/viewer-layer-core/src/playhead_host/at_hour/tests.rs)): `HourTables::read_work()` verifies that stepping forward reads only tables that changed at that hour (zero tables on a quiet hour) and that scrubbing reads at most the active layers' declared table set.
2. **Rebuilds on a quiet hour**
   - Dashboard live reader ([on_reader_tests.rs](../../crates/dashboard-live/src/on_reader_tests.rs)) and dashboard host ([tests.rs](../../crates/dashboard-host/src/tests.rs)): stepping through quiet playback hours triggers zero dataset projections, zero widget model rebuilds, and zero serialized patch bytes.
3. **Records rebuilt on an unchanged frame**
   - Scene builder ([tests.rs](../../crates/scene-marks/src/tests.rs)): redrawing an unchanged frame or panning via a riding slot rebuilds zero scene records (`records_built == 0`), reusing every kept group untouched.
4. **Layers recomposed per export-preview scrub**
   - Map composer and feed ([at_hour/tests.rs](../../crates/viewer-layer-core/src/playhead_host/at_hour/tests.rs), [feed/tests.rs](../../crates/viewer-layer-core/src/playhead_host/feed/tests.rs)): `Composer::layers_recomposed()` verifies that forward export-preview steps recompose zero unaffected layers and that jumps recompose only the reset layers and their transitive dependents.
5. **Forms reassembled per seek**
   - Stored form cache ([back.rs](../../crates/recorder-forms/src/back.rs), [on_reader_tests.rs](../../crates/dashboard-live/src/on_reader_tests.rs)): forward quiet seeks and repeat-hour seeks reassemble zero forms from scratch (`forms_full == 0`, `forms_incremental == 0`), and sparse forward seeks resolve only changed rows (`O(changed)`, verified invariant between 32-row and 256-row campaigns).

### 2. Timed release gate with cold/warm ratcheting baselines

[check-desktop-perf.py](../../tools/check-desktop-perf.py) (also invoked via `python tools/dev.py perf-gate`) enforces release timings and memory against [desktop-baseline.toml](../../perf/desktop-baseline.toml), wired into `python tools/ci.py check` ([ci.toml](../../tools/ci.toml)) as the `desktop-perf` job:

- **Operations timed on a release headless run** (seeded with warm GPU/pipeline startup caches, with `release-caches` executed before every cold measurement so caches never mask slow work):
  - **Dashboard (all `< 50 ms` target; playback frame p50 `< 16.67 ms`):**
    - Loading & page switches: cold load (`economy`), cold page switch (`army`, caches released), warm return (`economy`).
    - Seeking: cold p50 (caches released before every seek hour) and warm p50.
    - Playback: cold start (caches released), warm start, playback frame p50 (`16.67 ms` target) and p95 (`50 ms` target).
    - Scrolling: page wheel scroll cold p50 (caches released) and warm p50.
    - Zooming: chart wheel zoom cold p50 (caches released) and warm p50.
    - Panning: zoomed chart drag pan cold p50 (caches released) and warm p50.
    - Dragging: timeline scrub drag cold p50 (caches released) and warm p50.
    - Hovering & clicking: hover tooltip cold/warm p50, click expand cold/warm, click drill-down cold/warm.
  - **Map (all `< 50 ms` target except cold load):**
    - Cold load: `Go: Map` until pictured (**exempt from 50 ms bar**, ADR 1436 `500 ms` reference target, still ratcheted).
    - Seeking: cold p50 (caches released before every seek hour) and warm p50.
    - Zooming: map wheel zoom cold p50 (caches released) and warm p50.
    - Panning: map middle-drag pan cold p50 (caches released) and warm p50.
    - Dragging: timeline scrub drag cold p50 (caches released) and warm p50.
    - Hovering & clicking: map pointer hover cold/warm p50, map click cold/warm.
    - Export preview scrubbing: cold jump p50 (caches released before every jump), warm jump p50, Preview Date drag frame p50, and distinct shown hours during a continuous drag (`distinctShownHoursDuringDrag >= 2` so dragging never starves the preview picture until mouse-up), and a finite `settleAfterUpMs` in every trial, so a preview that moves during the drag but never shows the released hour fails.
  - **Memory (ADR 1431, ratcheted):**
    - Every ADR 1431 scenario (`library`, `analytics_idle`, `analytics_play`, `after_map` Private WS and Commit) plus peak Private WS across both passes (`< 1,000,000,000` B hard ceiling).
- **Target reporting:** every timed run prints the measured figure, committed baseline, allowed ceiling (`baseline + noise`), target (`50 ms`, `16.67 ms`, `500 ms` for map cold load, or ADR 1431 cap), and distance from target.
- **Ratchet-down-only rule:**
  - **Regression fails:** any operation slower than `baseline_ms + max(baseline_ms * noise_pct, noise_ms)` (default `25%` or `8 ms`), any memory metric above `min(adr_ceiling, baseline_mib + max(baseline_mib * mem_noise_pct, mem_noise_mib))` (default `12%` or `20 MiB`; when a baseline starts above the ADR 1431 ceiling, `baseline_mib + noise` holds until ratcheted under the ceiling), any peak Private WS `>= 1,000,000,000` B once under cap, an export-preview drag that shows fewer than 2 distinct hours mid-drag, or any missing/timed-out step fails the gate.
  - **Improvement tightens:** any operation faster than `baseline_ms - max(baseline_ms * tighten_pct, tighten_ms)` (default `20%` or `5 ms`), or any memory metric below `baseline_mib - max(baseline_mib * mem_tighten_pct, mem_tighten_mib)` (default `12%` or `15 MiB`), fails until `python tools/check-desktop-perf.py --tighten` locks the new lower number into [desktop-baseline.toml](../../perf/desktop-baseline.toml). Tightening only ever lowers improved metrics and never raises unchanged ones.
  - **No quiet loosening in git:** `--against REF` compares `perf/desktop-baseline.toml` against `REF` on every CI and local `ci.py check` run and rejects any increased `baseline_ms`, increased `baseline_mib`, widened noise margin, raised cap, or removed metric unless `--allow-increase` is explicitly passed after maintainer sign-off.
- **Clean skip where hardware or recording is absent:** where no desktop GPU, no release `battleplan` binary, or no scratch recording (`--recording` / `BATTLEPLAN_PERF_RECORDING`) is available (including hosted CI runners), `check-desktop-perf.py` still validates the baseline schema and git ratchet, then prints `not run here: timed release gate (<reason>)` and exits 0 so `tools/ci.py` surfaces the skip in its summary without false failures.

## Running locally

```powershell
python tools/cargo.py build --release -p app-shell --bin battleplan
python tools/dev.py perf-gate --recording <scratch-name-or-path> --scratch <scratch-dir>
# Lock in improvements when a faster run triggers a ratchet update:
python tools/dev.py perf-gate --recording <scratch-name-or-path> --scratch <scratch-dir> --tighten
# Include the timed pass automatically inside `python tools/ci.py check`:
$env:BATTLEPLAN_PERF_RECORDING = "<scratch-name-or-path>"
$env:BATTLEPLAN_DEV_SCRATCH = "<scratch-dir>"
python tools/ci.py check
```

[Baseline](../../perf/desktop-baseline.toml) · [Perf gate](../../tools/check-desktop-perf.py) · [CI manifest](../../tools/ci.toml) · [Memory bench](../../tools/local/memory_bench.py) · [Headless measurements](../../crates/app-runtime/src/measure.rs) · [Form cache](../../crates/recorder-forms/src/back.rs) · [Live reader tests](../../crates/dashboard-live/src/on_reader_tests.rs) · [Scene tests](../../crates/scene-marks/src/tests.rs) · [Viewer layer tests](../../crates/viewer-layer-core/src/playhead_host/at_hour/tests.rs)
