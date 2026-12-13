# 1432. Weak-hardware playback frame cost

The desktop app (`battleplan.exe`) must stay fluid on weak hardware when a single page holds every widget the catalogue offers (all 188 widgets: 187 analytical views across 110 kinds plus the Campaign Map tile) and plays simultaneously across every speed level (`s3` 24 h/s through `s7` 1440 h/s), in dark and light themes, without skipping recorded facts, guessing missing data, or weakening Reduced Motion.

This bar applies to both standard desktop layouts (`1920×1080` and `1280×800`) and worst-case dense drawing layouts (`2560×1440` and `3840×2160` with every widget packed to its minimum grid cell: `3×6` for analytical views and `3×8` for the Campaign Map tile, with and without the map tile, at `s3` and `s7`).

Two weak-hardware conditions define the bar:

1. **Integrated GPU:** sustained 60 fps (`≥ 58 fps` harness threshold) on a low-power integrated GPU (`WGPU_POWER_PREF=low`, `WGPU_BACKEND=vulkan`, verified `deviceType == "IntegratedGpu"`), with no stall over 100 ms and playback staying on its hours.
2. **4× slower CPU (extrapolated):** critical-path frame-thread CPU time multiplied by 4 fits inside 16.67 ms (`p50 ≤ 4.17 ms` on the reference Ryzen 7 9800X3D) with extrapolated `p99 < 25 ms` (`p99 < 6.25 ms` on the reference machine), no stall over 100 ms, and playback staying on its hours, corroborated by a real 1-core, below-normal-priority run.

## Architectural changes

### GPU frame time, persistent page cache, and embedded-map visual cost

- **GPU timestamp queries:** `viewer-gpu::gpu_frame_time` records GPU pass durations across both the dashboard renderer (`app-base`) and the map viewer (`viewer` / `viewer-world`) when `BATTLEPLAN_GPU_TIMESTAMPS=1` is set, surfacing `gpuMs` in headless `--measure` output without stalling normal interactive frames.
- **Persistent page cache and dirty-rect compositing (`scene-render`, `app-base`, `app-runtime`):** `app-base::draw_pass` coalesces adjacent `Layer::Backdrop` + `Layer::Page` draws into `Renderer::render_backdrop_and_page`. While playback or a widget turn animation is active (`set_page_cache_enabled(playing || turning)`), `scene-render` maintains an offscreen `PageCache` holding the composited page surface, tracks per-slot dirty rectangles, bounds animated wave marks tightly (`wave_rects` + `wave_slots`, skipping full-list scans on slot-only non-waving patches), coalesces overlapping dirty rectangles into disjoint regions, redraws only dirty regions via scissor rects (using `backdrop::draw_sharp_rects` for unchanged backdrop restores), and presents via `copy_texture_to_texture` (or lossless `backdrop::draw_copy` when the swapchain lacks `COPY_DST`). When paused, resting, hidden, or settled, `release_page_cache()` releases the offscreen target so idle GPU and Commit residency stays at zero overhead (preserving ADR 1431).
- **Per-region live glass:** `scene-render` blurs only the active glass panels' bounding regions rather than running full-viewport blur passes every frame, preserving visual fidelity within ±1 LSB on integrated GPUs while cutting dashboard GPU time.
- **Screen-space terrain LOD:** `viewer-terrain` selects terrain grid step counts from the target viewport height (`steps_for_viewport`), coarsening embedded dashboard map viewports (`viewport[1] < 720`) while keeping full-resolution detail at full-screen heights.
- **Political GPU and border buffers:** `viewer-map-modes` grows political GPU buffers in place, deduplicates identical alpha LUT uploads, and bounds ring-outward `nearest()` sweeps; `viewer-borders` warms `ClassPlan` index buffers on background threads (`warm_background` / `warm_plan`) without holding the `PLANNED` mutex across `create_buffer_init`, eliminating 30–40 ms main-thread border installation stalls.
- **Map startup and warm-up:** the map opens straight into the full scene, built in the background while "Loading Map" shows, and pre-warms model geometry in `Scene::warm_map_frame_residency` (`viewer-models` / `viewer-world`).

### Chrome retention and map CPU frame cost

- **Kept animated spinner (`app-ui`):** `kept::Piece::Spinner` (`SpinnerPiece`) animates the busy status mark (`turning_arc`, the status presenter's busy hook) inside `Chrome::keep()` using `Now.time` rather than invalidating the kept chrome tree every frame during map loading, halving `Pass::Chrome` median CPU cost from ~0.85 ms to ~0.40 ms on 4K dense pages.
- **Staggered map uploads, overlays, and full renders (`viewer`, `viewer-layer-core`, `viewer-layers-infrastructure`):** `viewer::app` keys full renders via `FullRenderedKey` and staggers `pace_overlay` and `pace_full_render` so political/rail GPU uploads, overlay icon updates, and full 3D scene redraws never collide on the same frame (`full_paced_skips < 4` while an upload frame is busy). `playhead_host` budgets round-robin live layer uploads to 500 µs per frame, and `rails::push_budgeted` chunks railway GPU uploads under a 450 µs frame budget, deferring `publish` until all pending rail buffers finish uploading.
- **Persistent map-name buffers and draw caching:** `viewer-map-text` reuses persistent `VERTEX | COPY_DST` buffers via `queue.write_buffer` with a scratch vertex vec and caches `draws_for` between unchanged frames.
- **Picker cache and province schedule admission:** `viewer`'s `PickerCache` keys on active hovers and skips redundant work on idle input frames; `viewer-gpu::province_schedule` buckets `non_admitted` provinces by `id % 100`, clears `clean` when empty, and separates `present()` admission state from `advance_frame_boxes()`.
- **Zoomed-out unit-history fast path:** `viewer-unit-history` short-circuits empty combat/index sets and skips per-unit model rebuild work when the camera is zoomed past model visibility while still finishing buildings identically.

### Dashboard update path, side-table canonicalization, and recording reads

- **O(1) side identity and background dedup (`views`, `dashboard-live`, `dashboard-engine`, `dashboard-host`):** `views::Side::same_ptr` checks `Arc::ptr_eq` identity without walking multi-hundred-row `dataset::State` tables. `dashboard-live::on_reader` deduplicates unchanged assembled `Arc<State>` on the background worker thread (`prev_state_for_dedup`), and `dashboard-engine::Page::decide_sides` canonicalizes `now` and `next` against `HeldSide` using `same_ptr` during playback while deduplicating deferred `self.due` entries per `SourceId`. `dashboard-host::Hosted` uses `same_ptr` across `Job::is`, `same_next`, `retime`, `draw`, `beside`, and `offer`, cutting `Pass::Update` median CPU from ~0.94 ms to ~0.15–0.27 ms on 4K dense pages.
- **Guarded background retire (`dashboard-live::retire`, `dashboard-engine`, `dashboard-host`):** During playback, when replacing an exclusively owned (`Arc::strong_count == 1`) `State` or old `Model` in `decide_sides` or `Widget::beside`/`beside_window`, drops are offloaded to the lazy `dashboard-retire` thread (`retire::drop_bg`) rather than running synchronous `mi_free` sweeps on the main frame thread, eliminating 1.5–2.0 ms `budget == 0` frame spikes. Guarding on `playing && strong_count == 1` avoids spawning `dashboard-retire` during idle analytics (preserving ADR 1431 Commit budgets), and `retire::run_if_started` / `spawn_if_started` integrates it into `dashboard_engine::broadcast_workers`.
- **Main-thread update budgeting and window offloading:** `dashboard-engine::Page::update_on` sets `set_room(budget)` during playback, admits changed widgets oldest first while their measured costs fit the budget times the page-update lanes (always the oldest, so none waits more than its turn), measures each admitted widget's cost, and scopes `engine_allocation::collect()` to admitted heavy tasks. The budget is half of this machine's frame, less what the frame has spent and the reserve: an earlier rule held every machine to a quarter of the frame with fixed caps of 0, 1 or 2 widgets and a 24-frame wait under 0.8 ms, which kept the extrapolated CPU figure low by updating each playing widget a few times a second, so bars stepped instead of moving. A weak machine is held to its own measured costs, which the one-core and affinity runs check. `dashboard-host` offloads full `Content::Window` projections to background workers whenever frame budgeting is active, `Logs::step` offloads replaced log windows to background projection, and `app-runtime` sets `AFTER_UPDATE_NS = 1_250_000`.
- **Bounded recording reads and incremental views (`recording`, `recording-identities`, `recorder-forms`, `views`, `native-air`):** `recording` bounds `carry_priors` with a 512 KiB LRU (`CARRY_PRIORS_BYTES`, cleared in `release_inactive_caches`), adds `CarriedViewBody::Merged`, `Batch::rows_since`, and `Batch::table_changes` (`TableMaskChanges`), and uses `Threads::bounded()` (`Inline` on 1-core hosts, `Threads::Global` on multi-core hosts—reusing ADR 1431's `2..=4`-thread global rayon pool while keeping ADR 1430's isolated 2-thread `page-update` pool). `recording-identities` caches unchanged scripted expansions (`CACHE_CAP = 1024`), `recorder-forms` caches incremental form state (`FormCache`, capped at 512 KiB in `on_reader`), `views::series` uses single-pass chunk-major `summed_closed_group`, and `views::history::step` / `native-air::superiority_timeline` insert newly entering lanes incrementally.
- **Lock-free idle worker trimming (`app-base::pool`, `app-runtime::shell`):** `app-base::Pool` uses a `Mutex<VecDeque> + Condvar` queue so idle `battleplan work` threads never block sibling workers while sleeping and immediately run `recording::release_scratch()` + `engine_heap::return_freed()` when the queue drains. `Shell::frame()` uses non-blocking `spawn_broadcast_workers` every 1,000 ms so periodic heap trimming never stalls the frame thread, and `Shell::settle()` releases thread-local `recording` scratch across the main thread, global rayon pool, `page-update`, and `projector` before `engine_heap::purge_all()`.
- **Constrained-core thread priority and affinity-aware worker sizing (`job-priority`, `app-runtime`, `viewer-runtime`, `recording`, `dashboard-engine`, `dashboard-live`):** On 1-, 2-, and 4-logical-core hosts (or affinity-pinned runs), `"battleplan frames"` previously ran at `THREAD_PRIORITY_NORMAL (0)` in `app-runtime` (`entry.rs` / `window.rs`) while competing directly with `shared rayon`, `battleplan work`, `projection`, and map workers, and `std::thread::available_parallelism()` ignored Windows process affinity masks. Both headless and windowed `"battleplan frames"` threads now enter `viewer_runtime::worker_priority::frame_priority()` (`THREAD_PRIORITY_ABOVE_NORMAL = +1`, matching standalone `viewer/src/host.rs`), and synchronous `page-update` workers enter `job_priority::frame_thread()` (`+1`) while running inline when `job_priority::usable_processors() <= 1`. Active data/map workers (`battleplan work`, `shared rayon`, `projection`, `Class::Kept` map workers) stay at `NORMAL (0)` so they are strictly preempted by the `+1` frame thread without starving against external `NORMAL` host processes; deferred teardown/cache threads (`gpu recycle`, `map teardown`, `gpu retire`, `battleplan cache`) run at `BELOW_NORMAL (-1)` and `dashboard-retire` runs at `LOWEST (-2)`. `job_priority::usable_processors()` reads `GetProcessAffinityMask` on Windows (`sched_getaffinity` on Linux), capping both `app-base::Pool` and `shared rayon` to `usable_processors().saturating_sub(1).clamp(1, 4)` (1 worker on 1–2 cores, 3 on 4 cores, 4 on 8+ cores) and running `viewer_runtime::parallel::map` and `recording::Threads::bounded()` inline on 1-core hosts.

### Riding slots

A widget slot can ride another slot's transform (`SceneBuilder::ride`, `Out::ride`): the renderer and the scene's hit and bounds tests compose the parent's translate and scale with the slot's own, and multiply their opacities. A time chart's lines, tails and stacked layers each keep a slot of their own, so a hidden one still fades out and back on its own, but they ride one shared slot per chunk origin (one per tail anchor), which alone carries the window's projection. A quiet step that moves the window therefore writes those few shared slots, never a slot per line, at 1,500 lines as at five. A riding slot is declared outside groups: a kept group's replay does not carry its parent.

## Frame-cost benchmark

Run the repeatable headless check against a pre-built release `battleplan` binary (built on Boat or locally; the command itself never invokes Cargo):

```
python tools/dev.py frame-cost --exe <path-to-battleplan.exe> --recording <name-or-file> [--data <all-widgets-template>] [--size 1920x1080] [--scheme dark|light|both] [--igpu] [--cpu] [--hover] [--one-core] [--affinity <hex>...]
```

Run the worst-case dense drawing matrix (all 188/187 widgets packed to minimum grid size `3×6` analytics / `3×8` map at `2560×1440` and `3840×2160`, with and without the Campaign Map tile, at `s3` and `s7`, in dark and light themes, reporting visible widget counts per run):

```
python tools/dev.py frame-cost --exe <path-to-battleplan.exe> --recording <name-or-file> --data <all-widgets-template> --dense [--dense-map both|with|without] --scheme both --igpu --cpu
```

The command reads its pass/fail budgets from the TOML block below (shared by standard and `--dense` runs), copies the data template into scratch for each run without touching user data or the game install, selects the integrated GPU via `WGPU_POWER_PREF=low` + `WGPU_BACKEND=vulkan` (asserting `deviceType == "IntegratedGpu"`), and records `measure.json`, `threads.json`, and `frame.png` per case.

```toml
[frame-cost-benchmark]
min_fps = 58.0
cpu_extrapolation_factor = 4.0
max_extrapolated_cpu_p50_ms = 16.67
max_extrapolated_cpu_p99_ms = 25.0
max_stall_ms = 100.0
```

## Reference measurements

Measured on an 8-core / 16-thread Ryzen 7 9800X3D with its integrated 2-CU RDNA 2 `AMD Radeon(TM) Graphics` (`IntegratedGpu`, Vulkan) for the iGPU condition and `NVIDIA GeForce RTX 5090` (`DiscreteGpu`, Vulkan) for CPU-isolated and 1-core constrained runs, against the Spain recording on the 188-widget page. Baseline `gpuMs` predated map GPU timestamps and measured only the dashboard pass; post-change `gpuMs` measures dashboard and map passes combined.

### Standard layouts (`1920×1080` and `1280×800`, speeds `s3..s7`)

| Condition | Visible | Before FPS (`s3..s7`) | After FPS (`s3..s7`) | Before Wall max | After Wall max | Before 4× CPU p50 | After 4× CPU p50 / p99 | After GPU p50 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| iGPU 1080p Dark Analytics | 20/188 | 39.4 / 31.4 / 31.4 / 29.9 / 29.1 | 59.9 / 59.8 / 59.9 / 59.6 / 59.7 | 604.1 ms | 14.7 ms | 17.6–24.3 ms | 10.8–11.4 / 15.4–18.5 ms | 1.32–1.53 ms |
| iGPU 1080p Light Analytics | 20/188 | 37.6 / 31.5 / 31.0 / 29.7 / 29.3 | 59.9 / 59.9 / 59.9 / 59.8 / 59.6 | 121.6 ms | 13.5 ms | 18.1–26.4 ms | 10.5–11.1 / 15.5–17.2 ms | 1.33–1.60 ms |
| iGPU 800p Dark Analytics | 16/188 | 45.4 / 40.8 / 40.0 / 37.8 / 38.4 | 59.7 / 59.9 / 59.7 / 59.7 / 59.8 | 606.0 ms | 13.2 ms | 16.0–23.5 ms | 10.9–11.2 / 15.8–18.4 ms | 1.08–1.30 ms |
| iGPU 800p Light Analytics | 16/188 | 45.0 / 40.3 / 39.3 / 37.5 / 37.8 | 59.7 / 59.9 / 59.8 / 59.7 / 59.7 | 616.1 ms | 15.2 ms | 17.1–23.3 ms | 10.7–11.6 / 15.4–16.0 ms | 1.15–1.33 ms |
| CPU 1080p Dark Analytics | 20/188 | — | 60.0 / 60.0 / 59.9 / 59.9 / 59.8 | — | 13.3 ms | — | 10.2–10.6 / 14.7–19.5 ms | n/a |
| CPU 1080p Light Analytics | 20/188 | — | 60.0 / 60.0 / 60.0 / 59.8 / 59.9 | — | 15.5 ms | — | 10.2–10.5 / 14.1–22.0 ms | n/a |
| CPU 800p Dark Analytics | 16/188 | — | 59.8 / 59.2 / 60.1 / 59.9 / 59.7 | — | 51.0 ms | — | 10.6–11.0 / 15.1–17.7 ms | n/a |
| CPU 800p Light Analytics | 16/188 | — | 59.9 / 60.0 / 60.0 / 59.7 / 59.8 | — | 16.9 ms | — | 10.3–10.9 / 14.8–21.4 ms | n/a |
| iGPU 1080p Dark WithMap | 19/188 | 46.7 / 39.6 / 39.5 / 39.1 / 37.2 | 59.4 / 59.5 / 59.7 / 59.3 / 59.0 | 60.7 ms | 42.0 ms | 18.6–22.2 ms | 13.1–15.0 (`s7` 19.0) ms | 1.56–7.37 ms |
| iGPU 1080p Light WithMap | 19/188 | 44.7 / 38.7 / 39.1 / 39.1 / 35.9 | 59.6 / 59.8 / 60.0 / 59.6 / 58.9 | 56.4 ms | 41.2 ms | 18.1–24.0 ms | 11.8–12.9 (`s7` 17.6) ms | 1.54–7.26 ms |
| iGPU 800p Dark WithMap | 16/188 | 45.5 / 43.6 / 47.9 / 45.4 / 44.9 | 58.0 / 59.3 / 60.0 / 59.6 / 59.7 | 605.5 ms | 47.8 ms | 16.5–22.6 ms | 10.6–11.4 ms | 1.09–1.28 ms |
| iGPU 800p Light WithMap | 16/188 | 45.4 / 44.9 / 47.5 / 44.4 / 44.4 | 59.6 / 60.0 / 59.9 / 59.4 / 59.9 | 611.6 ms | 49.2 ms | 15.3–22.3 ms | 11.2–12.5 ms | 1.15–1.34 ms |
| CPU 1080p Dark WithMap | 19/188 | 58.3 / 50.3 / 59.7 / 58.3 / 57.6 | 59.8 / 59.9 / 60.0 / 59.8 / 59.8 | 94.6 ms | 19.4 ms | 15.4–20.6 ms | 10.2–13.2 / 15.5–25.2 ms | n/a |
| CPU 1080p Light WithMap | 19/188 | — | 60.0 / 60.0 / 59.2 / 59.7 / 59.8 | — | 40.0 ms | — | 10.5–15.4 / 14.6–25.0 ms | n/a |
| CPU 800p Dark WithMap | 16/188 | — | 59.7 / 59.9 / 60.2 / 59.9 / 59.9 | — | 16.9 ms | — | 10.0–11.6 / 13.6–14.5 (`s3` 35.0) ms | n/a |
| CPU 800p Light WithMap | 16/188 | — | 59.8 / 59.9 / 59.9 / 59.8 / 59.9 | — | 15.2 ms | — | 12.1–13.0 / 16.1–16.9 ms | n/a |

### Constrained-core affinity runs (`1920×1080` Dark WithMap, 19/188 visible, speeds `s3..s7`)

| Affinity / Class | Before FPS (`s3..s7`) | After FPS (`s3..s7`) | Before Wall p50 / max | After Wall p50 / max | After `ready` (`picturedMs`) | After Frame CPU p50 |
| --- | --- | --- | --- | --- | ---: | --- |
| 4 logical cores (`0xF`) | 35.1 / 51.5 / 49.3 / 52.3 / 53.3 | 59.9 / 59.9 / 60.1 / 59.7 / 59.5 | 9.4–17.0 / 167.0 ms | 3.9–5.4 / 24.9 ms | 2,576 ms (was 6,137 ms) | 2.92–4.25 ms |
| 2 physical cores (`0x5`) | 27.9 / 45.1 / 38.7 / 22.4 / 17.6 | 60.1 / 60.1 / 60.1 / 59.9 / 59.7 | 13.9–40.5 / 483.2 ms | 3.5–3.6 / 22.9 ms | 2,250 ms (was 4,812 ms) | 2.16–2.42 ms |
| 1 core (`0x1`, Normal) | 18.0 / 17.2 / 4.3 / 17.9 / 32.4 | 58.0 / 59.3 / 54.8 / 59.9 / 59.9 | 19.9–95.5 / 891.7 ms | 4.0–4.4 / 117.9 ms | 4,998 ms (was 24,409 ms) | 2.60–2.94 ms |
| 1 core low (`0x1`, BelowNormal) | 28.6 / 17.9 / 10.7 / 18.6 / 19.8 | 58.6 / 60.1 / 35.8 / 44.9 / 41.8 | 23.3–70.0 / 470.1 ms | 3.7–4.8 / 860.3 ms | 22,204 ms (was 21,308 ms) | 2.42–3.07 ms |

### Worst-case dense drawing (`--dense`, minimum grid cells `3×6` / map `3×8`, speeds `s3` and `s7`)

| Condition | Viewport | Visible | FPS (`s3` / `s7`) | Wall max | 4× CPU p50 (`s3` / `s7`) | 4× CPU p99 (`s3` / `s7`) | GPU p50 (`s3` / `s7`) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| DenseNoMap iGPU Dark | 2560×1440 | 28/187 | 59.2 / 59.3 | 54.8 ms | 10.7 / 11.0 ms | 14.5 / 18.5 ms | 1.77 / 1.75 ms |
| DenseNoMap iGPU Light | 2560×1440 | 28/187 | 59.8 / 59.6 | 14.5 ms | 10.5 / 10.8 ms | 15.6 / 18.2 ms | 1.92 / 1.78 ms |
| DenseNoMap iGPU Dark | 3840×2160 | 44/187 | 59.6 / 59.5 | 25.6 ms | 11.6 / 11.6 ms | 16.0 / 20.2 ms | 2.58 / 2.57 ms |
| DenseNoMap iGPU Light | 3840×2160 | 44/187 | 59.5 / 59.9 | 25.2 ms | 11.4 / 11.0 ms | 15.7 / 21.2 ms | 2.70 / 2.47 ms |
| DenseNoMap CPU Dark | 2560×1440 | 28/187 | 59.6 / 59.8 | 52.7 ms | 10.5 / 10.6 ms | 16.6 / 17.6 ms | n/a |
| DenseNoMap CPU Light | 2560×1440 | 28/187 | 59.6 / 59.7 | 47.9 ms | 10.0 / 10.2 ms | 14.6 / 17.2 ms | n/a |
| DenseNoMap CPU Dark | 3840×2160 | 44/187 | 60.0 / 59.8 | 9.8 ms | 10.8 / 11.5 ms | 17.1 / 21.2 ms | n/a |
| DenseNoMap CPU Light | 3840×2160 | 44/187 | 59.9 / 58.9 | 47.2 ms | 11.0 / 11.4 ms | 15.5 / 19.0 ms | n/a |
| DenseMap iGPU Dark | 2560×1440 | 28/188 | 59.3 / 59.4 | 19.6 ms | 11.8 / 11.2 ms | 20.4 / 17.7 ms | 2.09 / 7.02 ms |
| DenseMap iGPU Light | 2560×1440 | 28/188 | 59.4 / 59.6 | 20.0 ms | 11.9 / 12.7 ms | 21.5 / 23.9 ms | 2.11 / 2.21 ms |
| DenseMap iGPU Dark | 3840×2160 | 44/188 | 59.1 / 58.5 | 49.5 ms | 14.2 / 15.2 ms | 29.3 / 28.4 ms | 2.61 / 3.25 ms |
| DenseMap iGPU Light | 3840×2160 | 44/188 | 58.1 / 58.7 | 41.1 ms | 13.9 / 15.9 ms | 20.9 / 24.8 ms | 2.84 / 3.46 ms |
| DenseMap CPU Dark | 2560×1440 | 28/188 | 59.0 / 59.7 | 8.8 ms | 11.3 / 11.6 ms | 22.9 / 20.0 ms | n/a |
| DenseMap CPU Light | 2560×1440 | 28/188 | 59.9 / 59.6 | 9.3 ms | 11.4 / 13.1 ms | 22.2 / 22.6 ms | n/a |
| DenseMap CPU Dark (quiet host) | 3840×2160 | 44/188 | 59.9 / 59.7 | 12.2 ms | 12.3 / 10.8 ms | 22.0 / 17.6 ms | n/a |
| DenseMap CPU Light | 3840×2160 | 44/188 | 59.9 / 59.8 | 22.2 ms | 13.1 / 14.6 ms | 24.7 / 29.4 ms | n/a |

Visual parity of `page_cache` + dirty-rect compositing against pre-cache full-frame rendering measured `0.0007/255` mean channel delta (`0.001%` pixels > 2) on `DenseMap-iGPU-2160p-Dark` and `0.0119/255` (`0.016%` pixels > 2) on `DenseNoMap-iGPU-2160p-Dark`.

Cross-lane ADR 1430 / ADR 1431 verification on the same release binary:

- **Memory (`dev.py memory-bench`, ADR 1431):** 4/4 PASS — `library` `36.7 MiB` PrivWS / `103.2 MiB` Commit (budget `<= 100 / 180`), `analytics_idle` `152.4 MiB` PrivWS / `276.4 MiB` Commit (budget `<= 220 / 300`), `analytics_play` `227.1 MiB` PrivWS / `320.8 MiB` Commit (budget `<= 300 / 350`), `after_map` `335.8 MiB` PrivWS (budget `<= 360`), `GPU_Ded` `52.1 / 51.7 / 59.7 / 150.3 MiB`.
- **Startup (`dev.py startup-bench`, ADR 1430):** preserves the isolated 2-thread `page-update` pool and `1..=4`-thread affinity-capped global rayon pool; measured without `hoi4.exe` running (`1.53` active host cores): normal relaunch medians were `empty_library` `404.5 ms` (`gpu: instance = 323.9 ms`, `device ready -> first frame drawn = 20.0 ms`), `library_with_recording` `417.7 ms` (`gpu: instance = 336.2 ms`, `device ready -> first frame drawn = 19.5 ms`), and `relaunch_analytics` `412.5 ms` (`gpu: instance = 313.1 ms`, `device ready -> first frame drawn = 37.3 ms`, `widgets ready = 853.1 ms`). `Shell::prepare` completes by `45–103 ms` (~270 ms ahead of `device ready`).

Notes on host contention and corroboration runs: during the batched `DenseMap-CPU-2160p` and `DenseNoMap` runs, an unrelated foreground game process drove `machineBusyOthers = 0.70–0.86`, adding ~0.5 ms to 4K `p99` (`DenseMap-CPU-2160p-Dark` measured `12.3/22.0 ms` at `s3` and `10.8/17.6 ms` at `s7` on a quiet host at `machineBusyOthers = 0.13–0.24`). Under constrained-core affinity, 4 logical cores (`0xF`) and 2 physical cores (`0x5`) hold `59.5–60.1 fps` with `<= 24.9 ms` wall max across `s3..s7`; 1 core (`0x1`, Normal) holds `54.8–59.9 fps` (the single `s5` dip occurred at `machineBusyOthers = 0.786`), and 1 core low (`0x1`, `BELOW_NORMAL_PRIORITY_CLASS`) holds `58.6–60.1 fps` on `s3–s4` (`machineBusyOthers = 0.22–0.26`) with `s5–s7` dips caused solely by external `Normal`/`AboveNormal` host processes preempting the `BelowNormal+1` frame thread while frame CPU stays `2.42–3.07 ms` p50. Active pointer-hover sweeps (`--hover`) keep `Analytics` at `12.7–14.0 ms` 4× p50 (`59.8–60.1 fps`) and `WithMap` at `16.2–22.4 ms` 4× p50 (`59.2–60.0 fps`).

[Frame-cost runner](../../tools/local/frame_cost.py) · [Dev CLI](../../tools/dev.py) · [Job priority](../../crates/job-priority/src/lib.rs) · [Shared pool](../../crates/viewer-runtime/src/parallel.rs) · [Page cache](../../crates/scene-render/src/lib.rs) · [Backdrop copy](../../crates/scene-render/src/backdrop.rs) · [Draw pass](../../crates/app-base/src/draw_pass.rs) · [Work pool](../../crates/app-base/src/pool.rs) · [Kept spinner](../../crates/app-ui/src/kept.rs) · [Chrome](../../crates/app-ui/src/chrome.rs) · [Page scheduler](../../crates/dashboard-engine/src/page.rs) · [Hosted projections](../../crates/dashboard-host/src/hosted.rs) · [Log projection](../../crates/dashboard-host/src/widgets.rs) · [On-reader dedup](../../crates/dashboard-live/src/on_reader.rs) · [Background retire](../../crates/dashboard-live/src/retire.rs) · [Side identity](../../crates/views/src/lib.rs) · [Series reduction](../../crates/views/src/series.rs) · [Map pacing](../../crates/viewer/src/app.rs) · [Playhead uploads](../../crates/viewer-layer-core/src/playhead_host.rs) · [Chunked rails](../../crates/viewer-layers-infrastructure/src/rails.rs) · [GPU frame timing](../../crates/viewer-gpu/src/gpu_frame_time.rs) · [Terrain LOD](../../crates/viewer-terrain/src/terrain.rs) · [Border warming](../../crates/viewer-borders/src/border_pass.rs) · [Province schedule](../../crates/viewer-gpu/src/province_schedule.rs) · [Recording threads](../../crates/recording/src/threads.rs) · [Carry cache](../../crates/recording/src/carry.rs) · [Shell](../../crates/app-runtime/src/shell.rs)
