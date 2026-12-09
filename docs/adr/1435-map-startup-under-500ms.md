# 1435. Map startup under 500 ms

Opening the Campaign Map on a loaded campaign must reach a fully pictured frame—terrain, borders, counters, flags, country names, minimap, and the game's native interface—in under 500 ms without dropping or simplifying any game art, window, tooltip, or recorded fact, and while keeping mods and DLC first-class and scaling cleanly to 1,500 countries.

Two startup cases define the measurement bar against the Spain recording:

1. **Case (a) — Open Map from loaded campaign (primary target `< 500 ms`):** from switching from settled Analytics to Map until the full map scene is pictured (`until-pictured` gated on `!shell.map.loading()`), measured both **cold** (fresh app process, warm disk cache) and **warm** (reopening Map in the same app process).
2. **Case (b) — Launch straight into Map:** starting `battleplan.exe --recording <path>` directly into the Map view, reduced as low as the same architecture allows.

## Architectural changes

### Single bounded disk cache (`content-reader-layers::disk_cache`)

Every map and shader disk cache shares one small module (`crates/content-reader-layers/src/disk_cache.rs`) with one binary frame format (`BPCACHE\x01` + `u32` version + 32-byte blake3 cache key + 32-byte blake3 payload checksum), one atomic temp-file-rename writer on a lazily spawned background thread (draining and exiting after 200 ms of idle), and one corruption/version/key validation path.

- **Location:** all derived and parsed map caches live under `<cache_dir>/BattlePlan/viewer/map-cache/<namespace>/<name>.bin` (and compiled shaders under `<cache_dir>/BattlePlan/shader-cache/v2/<key>.bin`), never inside the game install, Paradox user folder, or user campaign data.
- **Bounded on disk:** each map cache entry writes to a single fixed slot path (`<namespace>/<name>.bin`) with its full key inside the `BPCACHE\x01` header. Changing mods, DLCs, game version, language, or texture quality atomically overwrites the slot in place so stale cache sets never accumulate. On the Spain recording the total cache footprint is **214.1 MiB** across 68 map-cache files (`derived` 127.2 MiB, `gui` 31.6 MiB, `localisation` 14.9 MiB, `counters` 13.8 MiB, `mesh` 8.7 MiB, `positions` 7.1 MiB, `combat` 2.9 MiB, `folder-inventory` 2.5 MiB, `raids` 1.7 MiB, `shaders/pipeline.bin` 1.5 MiB, `map` 1.3 MiB, `key-names` 0.8 MiB, `states` 0.2 MiB) plus **0.47 MiB** across 49 binary shader-cache files (`shader-cache/v2`).
- **Two-tier map derivation keys (`viewer-playback::derived_cache`):** `recorded_key` hashes `layers.context_digest()` + `game_version` for simulation/map facts (`map_regions`, `geometry`, `movement`, `names`, `asset_bitmaps`, `intel_cells`, `snow_cells`); `full_key` extends it with `art_stack_key()`, `recorded_language`, `texture_quality`, `decode`, and `visual_revision` for art/localisation outputs (`borders`, `loc_assets`, GUI/counter caches).
- **Binary shader & GPU pipeline caches (`shader-pipeline`):** `shader-pipeline::cache` uses `disk_cache::{read_verified_serde, write_verified_serde}` directly, and `shader-pipeline::gpu` persists the Vulkan `wgpu::PipelineCache` in `map-cache/shaders/pipeline.bin` keyed by adapter/driver identity.

### Deferring non-initial 3D and audio assets (`viewer-runtime::deferred`)

`Deferred::lazy` (`OnceLock` + `Mutex<Option<Init>>`) defers ten heavy products that are invisible at the initial full-world camera altitude or not needed for the first pictured frame: `wave1.aircraft`, `wave2.railgeom`, `wave1.mapbuildings`, `wave1.units`, `wave2.trees`, `wave1.trains`, `wave1.bridges`, `wave1.weather`, `wave2.sprawl`, and `content.audio`.

No visual or factual shortcut is taken at the initial altitude: terrain, borders, straits, rivers, counters, flags, country names, minimap, and the full native game GUI render completely on the first pictured frame. Non-minimap combat popup sprites (`combat_tactic:*`, leader portraits, unit mediums) remain lazy through `LazyImages` and `GuiResources::load_lazy_plains_batch` until a popup opens.

### Parallel DAG, channel-driven GPU prebuild overlap, and single-pass hour-0 read

- **Content indexing & warm reopen (`content-reader-layers`):** `FolderInventory` indexes install and mod directories into bounded `folder-inventory/layer-<n>.bin` slots and retains immutable lookup tables across map reopens (`playback_shared`), released on map teardown via `release_playback_caches` to stay within ADR 1431 memory budgets.
- **Affinity-aware DAG concurrency (`content-reader-layers::parallel`):** `dag.rs` schedules independent `wave1`/`wave2` tasks up to `job_priority::usable_processors()`, eliminating the 6-worker cap on 8+-core machines while respecting Windows process affinity masks on 1–2-core weak hardware.
- **Single `PrebuiltScene` overlapped GPU builder (`viewer-world::scene`, `viewer-playback::document`):** spawned at DAG start (`PrebuildChannels`), building `political`, `borders`, `rivers`, `orders`, `frame`, `textures`, `terrain`, `post`, `water`, `sky`, and `shadow` as each upstream channel delivers its input without blocking behind `h_assets` or `h_rivers`. `GuiResources::load` keeps decoded startup UI textures in `GuiSource::held` so `IconTextures` avoids decoding them twice.
- **Single-pass hour-0 read (`viewer-layer-core::playhead_host`):** `covered_fit` / `shrink_to` / `widened` read hour 0 once instead of three times.
- **Measurement (`app-runtime::measure`):** gates `until-pictured` for the map on `!shell.map.loading()` so timings measure the complete full scene rather than an intermediate early scene, while keeping `viewer-playback::perf_log` disabled unless `BATTLEPLAN_PERF_MAP_LOG` is explicitly set.

### Real bug fixes retained with unit tests

1. **Inverted `!first_picture_shown` pacing (`viewer-playback::side`):** fixed the `!turn.framed` pacing guard so `first_picture_shown()` wakes the paused side thread on frame 0 without breaking ADR 1432 steady-state pacing (`side::tests::first_picture_shown_wakes_unframed_side_thread`).
2. **`SideThread` `Arc` cycle and `WARM_DEVICE` leak (`viewer-playback::side`, `viewer-borders::border_pass`):** downgraded `views.set_side_wake` to `Weak<Shared>` and cleared `WARM_DEVICE` in `border_pass::drop_device` so closing the map frees all ~800 MiB PrivWS and 108 MiB VRAM (`side::tests::dropping_side_thread_releases_shared_and_entry`, `border_pass::tests::drop_device_releases_warm_device`).
3. **Deferred-buildings vision seed (`viewer-layers-infrastructure::buildings`):** `Buildings::ensure_seeded` runs before sizing the vision buffer on first zoom-in so deferred buildings inherit initial hour-0 fog/vision state (`buildings::fed::tests::deferred_buildings_seeds_vision_buffer_on_zoom_in`).
4. **Zoom-in blank frame (`viewer::app`):** keeps painting `Presented::kept` while deferred 3D assets load on zoom-in (`app::tests::presented_kept_preserves_map_texture_for_zoom_in_load`).

## Reference measurements

Measured on an 8-core / 16-thread Ryzen 7 9800X3D + `NVIDIA GeForce RTX 5090` (and integrated `AMD Radeon(TM) Graphics` for ADR 1432 iGPU verification) against `Spain.battleplan`.

### End-to-end startup times (Spain, warm disk cache)

| Case | Baseline (full map) | Full pre-simplification (`10da572a75`, `busy=0.24–0.31`) | Simplified final (`busy=0.71–0.74`, heavy host load) |
| --- | ---: | ---: | ---: |
| Case (a) Warm — reopen Map | `5,301.0 ms` | `473.1–495.0 ms` (`613 ms` at `busy=0.50`) | `899–1,060 ms` (`1,029 ms` profiled at `busy=0.71`) |
| Case (a) Cold — first Map open in fresh app | `5,806.5 ms` | `633.5–652.6 ms` (`525.4 ms` quiet; `906 ms` at `busy=0.52`) | `1,083–1,203 ms` (`1,328 ms` profiled at `busy=0.74`) |
| Case (b) Launch straight into Map | `6,615.6 ms` | `689.7 ms` | `1,380.3 ms` (warm disk; `3,651 ms` fresh empty cache) |
| Case (a) Cold — fresh empty disk cache | `6,896.2 ms` | `2,428.0 ms` | `4,427.5 ms` (at `busy=0.74+`) |

### Phase breakdown (profiled runs, warm disk cache)

| Stage | Baseline Cold | Baseline Warm | Simplified Cold (`busy=0.74`) | Simplified Warm (`busy=0.71`) |
| --- | ---: | ---: | ---: | ---: |
| Total `until-pictured` (profiled) | `5,806.5 ms` | `5,301.0 ms` | `1,327.8 ms` | `1,029.3 ms` |
| `load` | `3,865.2 ms` | `3,318.4 ms` | `789.3 ms` | `518.5 ms` |
| `document` | `3,250.7 ms` | `3,000.2 ms` | `557.8 ms` | `496.9 ms` |
| `products` (parallel DAG) | `2,639.1 ms` | `2,432.7 ms` | `440.7 ms` | `350.2 ms` |
| `wave1.icons` | `1,234.3 ms` | `1,058.0 ms` | `435.0 ms` | `344.4 ms` |
| `icons.raids` | (in icons/rest) | (in icons/rest) | `204.2 ms` | `167.3 ms` |
| `wave1.counters` | `1,274.4 ms` | `948.2 ms` | `100.0 ms` | `168.8 ms` |
| `wave1.geometry` | `1,661.1 ms` | `1,452.3 ms` | `215.3 ms` | `121.8 ms` |
| `wave1.names` | `361.1 ms` | `403.6 ms` | `159.6 ms` | `140.2 ms` |
| `wave1.assets` | `229.0 ms` | `280.5 ms` | `260.9 ms` | `259.0 ms` |
| `wave2.borders` | `828.4 ms` | `828.4 ms` | cached | `113.5 ms` |
| Deferred 3D waves + audio | `507–1,358 ms` each | `12–891 ms` each | deferred | deferred |
| `load.scene` (tail after `PrebuiltScene`) | `451.2 ms` | `489.2 ms` | `345.0 ms` | `351.8 ms` |
| `side.first_turn` | `> 280 ms` | `> 280 ms` | `127.7 ms` | `112.8 ms` |

### Visual parity and cross-lane verification

- **Pixel parity (1920×1080, 90 frames after settled):** map canvas vs `10da572a75` measures `0.0012/255` mean channel delta (`77 / 1,609,175` pixels > 5 = `0.0048%`, animated water shimmer only). Zoomed-in 3D verification confirms non-blank zoom transition and full 3D detail on zoom-in.
- **2-core weak-hardware `frame-cost` (`affinity 0x5`, 1080p Dark WithMap, `s3..s7`):** even under `machineBusyOthers = 0.949–0.963`, frame thread CPU held `2.46–3.27 ms` p50 (`mapCpuMs = 0.52–1.59 ms`, `4× CPU = 9.8–13.1 ms <= 16.67 ms`), wall max `36.5–78.5 ms <= 100 ms`, `55.7–59.6 fps`.
- **Memory (`dev.py memory-bench`, ADR 1431):** `library` `36.6 / 103.4 MiB` (`PASS`), `analytics_play` `245.0 / 334.8 MiB` (`PASS`), `after_map` **`335.8 MiB` PrivWS / `59.7 MiB` GPU_Ded** (`PASS <= 360 MiB`, matching ADR 1432's exact `335.8 MiB` and returning VRAM to the pre-map floor); `analytics_idle` `186.9 MiB` PrivWS (`<= 220`) / `316.2 MiB` Commit (transient peak from the default `overview` map tile before switching to `economy`).
- **Cold start (`dev.py startup-bench`, ADR 1430):** `device ready` to `first frame drawn` `27.2–41.6 ms` (`shaders: scene renderer = 10.96 ms`, `open: recording` done by `166 ms`); total `547–565 ms` due solely to untouched `gpu: instance` (`427–470 ms`) under heavy background host load.

[Shared disk cache](../../crates/content-reader-layers/src/disk_cache.rs) · [Content layers](../../crates/content-reader-layers/src/content.rs) · [DAG concurrency](../../crates/content-reader-layers/src/parallel/dag.rs) · [Deferred loader](../../crates/viewer-runtime/src/deferred.rs) · [Derived map cache](../../crates/viewer-playback/src/derived_cache.rs) · [Document loader](../../crates/viewer-playback/src/document.rs) · [Side playback](../../crates/viewer-playback/src/side.rs) · [Shader cache](../../crates/shader-pipeline/src/cache.rs) · [Pipeline cache](../../crates/shader-pipeline/src/gpu.rs) · [Scene prebuilds](../../crates/viewer-world/src/scene.rs) · [Map viewer](../../crates/viewer/src/app.rs) · [Deferred buildings](../../crates/viewer-layers-infrastructure/src/buildings/fed.rs) · [Map measurement](../../crates/app-runtime/src/measure.rs)
