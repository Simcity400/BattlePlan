# 1432. Weak-hardware playback frame cost

The desktop app (`battleplan.exe`) must stay fluid on weak hardware when a single page holds every widget the catalogue offers (all 188 widgets: 187 analytical views across 110 kinds plus the Campaign Map tile) and plays simultaneously across every speed level (`s3` 24 h/s through `s7` 1440 h/s), at `1920×1080` and `1280×800`, in dark and light themes, without skipping recorded facts, guessing missing data, or weakening Reduced Motion.

Two weak-hardware conditions define the bar:

1. **Integrated GPU:** sustained 60 fps on a low-power integrated GPU (`WGPU_POWER_PREF=low`, `WGPU_BACKEND=vulkan`, verified `deviceType == "IntegratedGpu"`), with no stall over 100 ms.
2. **4× slower CPU (extrapolated):** critical-path frame-thread CPU time multiplied by 4 fits inside 16.67 ms (`p50 ≤ 4.17 ms` on the reference Ryzen 7 9800X3D) with extrapolated `p99 < 25 ms` (`p99 < 6.25 ms` on the reference machine) and no stall over 100 ms, corroborated by a real 1-core, below-normal-priority run.

## Architectural changes

### GPU frame time and embedded-map visual cost

- **GPU timestamp queries:** `viewer-gpu::gpu_frame_time` records GPU pass durations across both the dashboard renderer (`app-base`) and the map viewer (`viewer` / `viewer-world`) when `BATTLEPLAN_GPU_TIMESTAMPS=1` is set, surfacing `gpuMs` in headless `--measure` output without stalling normal interactive frames.
- **Screen-space terrain LOD:** `viewer-terrain` selects terrain grid step counts from the target viewport height (`steps_for_viewport`), coarsening embedded dashboard map viewports (`viewport[1] < 720`) while keeping full-resolution detail at full-screen heights. On the reference 2-CU RDNA 2 integrated GPU, terrain GPU cost drops from 5.8 ms to 2.7 ms with `0.09/255` mean pixel difference inside the embedded tile.
- **Per-region live glass:** `scene-render` blurs only the active glass panels' bounding regions rather than running full-viewport blur passes every frame, preserving visual fidelity within ±1 LSB on integrated GPUs while cutting dashboard GPU time.
- **Political GPU and border buffers:** `viewer-map-modes` grows political GPU buffers in place, deduplicates identical alpha LUT uploads, and bounds ring-outward `nearest()` sweeps; `viewer-borders` warms `ClassPlan` index buffers on background threads (`warm_background` / `warm_plan`) without holding the `PLANNED` mutex across `create_buffer_init`, eliminating 30–40 ms main-thread border installation stalls.
- **Map startup and warm-up:** `viewer`'s early map runs its political stepper on a background thread (`early.rs`), pre-warms pipelines with a `[64, 64]` offscreen pass, releases political staging on full-scene handover, and pre-warms model geometry in `Scene::warm_map_frame_residency` (`viewer-models` / `viewer-world`).

### Map CPU frame cost

- **Persistent map-name buffers and draw caching:** `viewer-map-text` reuses persistent `VERTEX | COPY_DST` buffers via `queue.write_buffer` with a scratch vertex vec and caches `draws_for` between unchanged frames.
- **Picker cache:** `viewer`'s `PickerCache` keys on active hovers and skips redundant work on idle input frames.
- **Province schedule admission:** `viewer-gpu::province_schedule` buckets `non_admitted` provinces by `id % 100`, clears `clean` when empty, and separates `present()` admission state from `advance_frame_boxes()` so the two callers no longer thrash `admitted_for` every frame.
- **Zoomed-out unit-history fast path:** `viewer-unit-history` short-circuits empty combat/index sets and skips per-unit model rebuild work when the camera is zoomed past model visibility while still finishing buildings identically.

### Recording reads, projection scheduling, and incremental updates

- **Bounded carry cache and table change masks:** `recording` bounds `carry_priors` with a 32 MB LRU, adds `CarriedViewBody::Merged`, `Batch::rows_since`, and `Batch::table_changes` (`TableMaskChanges`), and replaces unbounded global Rayon fan-out during playback with `Threads::bounded()` (`Inline` on 1-core hosts, `(cores / 2).clamp(2, 4)` named `recording-0..3` threads on multi-core hosts).
- **Scripted identity and form caching:** `recording-identities` caches unchanged fields per held frame; `recorder-forms` caches formed tables (`FormCache`, `assemble_incremental`) and skips identity re-scans when `countries_same_identities` holds; `dashboard-text` evaluates `RecordedScopes` lazily and shares `ScriptedText::world`.
- **Incremental timeline stepping:** `views::history::step` inserts newly entering nested and held lanes incrementally instead of rebuilding the full lane list; `native-air::superiority_timeline` inserts newly entering strategic-region lanes incrementally.
- **Main-thread update budgeting and window offloading:** `dashboard-host` offloads full `Content::Window` projections to background workers whenever frame budgeting is active, and `Logs::step` falls back to detached background projection when a log window's backing `Arc` is replaced rather than scanning the full log synchronously on the frame thread. `app-runtime` raises `AFTER_UPDATE_NS` to `2_100_000` so frame updates leave headroom for draw and renderer submission on the 4× CPU critical path.

## Frame-cost benchmark

Run the repeatable headless check against a pre-built release `battleplan` binary (built on Boat or locally; the command itself never invokes Cargo):

```
python tools/dev.py frame-cost --exe <path-to-battleplan.exe> --recording <name-or-file> [--data <all-widgets-template>] [--size 1920x1080] [--scheme dark|light|both] [--igpu] [--cpu] [--hover] [--one-core]
```

The command reads its pass/fail budgets from the TOML block below, copies the data template into scratch for each run without touching user data or the game install, selects the integrated GPU via `WGPU_POWER_PREF=low` + `WGPU_BACKEND=vulkan` (asserting `deviceType == "IntegratedGpu"`), and records `measure.json`, `threads.json`, and `frame.png` per case.

```toml
[frame-cost-benchmark]
min_fps = 58.0
cpu_extrapolation_factor = 4.0
max_extrapolated_cpu_p50_ms = 16.67
max_extrapolated_cpu_p99_ms = 25.0
max_stall_ms = 100.0
```

## Reference measurements

Measured on an 8-core / 16-thread Ryzen 7 9800X3D with its integrated 2-CU RDNA 2 `AMD Radeon(TM) Graphics` (`IntegratedGpu`, Vulkan) for the iGPU condition and `NVIDIA GeForce RTX 5090` (`DiscreteGpu`, Vulkan) for CPU-isolated and 1-core constrained runs, against the Spain recording on the 188-widget page (19–20 visible at `1920×1080`, 16 at `1280×800`). Baseline `gpuMs` predated map GPU timestamps and measured only the dashboard pass; post-change `gpuMs` measures dashboard and map passes combined.

| Condition | Speeds `s3..s7` Before FPS | After FPS | Before Wall max | After Wall max | Before 4× CPU p50 | After 4× CPU p50 | After GPU p50 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| iGPU 1080p Dark Analytics | 39.4 / 31.4 / 31.4 / 29.9 / 29.1 | 59.9 / 59.9 / 60.1 / 59.9 / 59.7 | 604.1 ms | 20.6 ms | 17.6–24.3 ms | 9.9–12.4 ms | 3.74–3.78 ms |
| iGPU 1080p Light Analytics | 37.6 / 31.5 / 31.0 / 29.7 / 29.3 | 59.9 / 59.9 / 60.1 / 59.7 / 59.9 | 121.6 ms | 23.2 ms | 18.1–26.4 ms | 10.5–12.6 ms | 4.11–4.18 ms |
| iGPU 800p Dark Analytics | 45.4 / 40.8 / 40.0 / 37.8 / 38.4 | 59.9 / 59.9 / 59.9 / 59.7 / 59.7 | 606.0 ms | 21.4 ms | 16.0–23.5 ms | 11.0–12.9 ms | 2.25–2.31 ms |
| iGPU 800p Light Analytics | 45.0 / 40.3 / 39.3 / 37.5 / 37.8 | 59.9 / 59.9 / 59.9 / 59.7 / 59.7 | 616.1 ms | 18.1 ms | 17.1–23.3 ms | 11.1–12.8 ms | 2.43–2.48 ms |
| iGPU 1080p Dark WithMap | 46.7 / 39.6 / 39.5 / 39.1 / 37.2 | 59.7 / 59.7 / 59.7 / 59.5 / 57.8 | 60.7 ms | 86.3 ms | 18.6–22.2 ms | 13.9–15.5 (`s7` 21.6) ms | 8.31–9.56 ms |
| iGPU 1080p Light WithMap | 44.7 / 38.7 / 39.1 / 39.1 / 35.9 | 59.7 / 59.7 / 59.7 / 59.5 / 58.1 | 56.4 ms | 83.1 ms | 18.1–24.0 ms | 14.2–15.2 (`s7` 20.6) ms | 8.59–9.70 ms |
| iGPU 800p Dark WithMap | 45.5 / 43.6 / 47.9 / 45.4 / 44.9 | 59.9 / 59.9 / 59.9 / 59.7 / 59.7 | 605.5 ms | 17.6 ms | 16.5–22.6 ms | 10.5–12.7 ms | 2.23–2.31 ms |
| iGPU 800p Light WithMap | 45.4 / 44.9 / 47.5 / 44.4 / 44.4 | 59.9 / 59.9 / 59.9 / 59.7 / 59.7 | 611.6 ms | 17.2 ms | 15.3–22.3 ms | 10.7–13.1 ms | 2.43–2.55 ms |
| CPU 1080p Dark WithMap | 58.3 / 50.3 / 59.7 / 58.3 / 57.6 | 59.9 / 59.9 / 60.1 / 59.7 / 59.9 | 94.6 ms | 31.4 ms | 15.4–20.6 ms | 13.2–15.7 (`s7` 22.7) ms | n/a |
| CPU 1-Core Low WithMap | 10.0 / 8.7 / 11.0 / 17.3 / 17.0 | 19.1 / 26.4 / 23.0 / 15.0 / 31.6 | 205.1 ms | 293.6 ms | 20.3–22.6 ms | 9.6–10.7 ms | n/a |

Known residuals on the 188-widget stress page: once the full 3D map `Scene` hands over from the early political view during `s7` (`1440 h/s`), full-scene per-frame CPU work (`hour_misc` + `overlay_draw` + 30+ render passes) brings 4× extrapolated `s7` p50 to ~21 ms and one-time first-frame overlay icon instantiation creates a short `p99` spike during handover; and on a strict single-core affinity clamp (`CPU 1-Core Low`), background `recording-0..3` worker threads preempt the frame thread even though frame-thread CPU itself drops by half (`2.39–2.67 ms`, 4× `9.6–10.7 ms`).

[Frame-cost runner](../../tools/local/frame_cost.py) · [Dev CLI](../../tools/dev.py) · [GPU frame timing](../../crates/viewer-gpu/src/gpu_frame_time.rs) · [Terrain LOD](../../crates/viewer-terrain/src/terrain.rs) · [Border warming](../../crates/viewer-borders/src/border_pass.rs) · [Province schedule](../../crates/viewer-gpu/src/province_schedule.rs) · [Hosted projections](../../crates/dashboard-host/src/hosted.rs) · [Log projection](../../crates/dashboard-host/src/widgets.rs) · [Recording threads](../../crates/recording/src/threads.rs)
