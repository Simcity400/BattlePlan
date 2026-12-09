# 1436. Map startup

Opening the Campaign Map on a loaded campaign must reach a fully pictured frame—terrain, borders, rivers, straits, counters, flags, country names, minimap, and the game's native interface—rapidly (targeting under 500 ms for a warm reopen on a quiet host) without dropping or simplifying any game art, window, tooltip, or recorded fact, while keeping mods and DLC first-class and scaling cleanly to 1,500 countries.

Two startup cases define the measurement bar against the V1 Spain recording (`Spain-v1.battleplan`):

1. **Case (a) — Open Map from a loaded campaign:** switching from settled Analytics (`economy`) to Map until the full map scene is pictured (`until-pictured` gated on `!shell.map.loading()`), measured **cold** (fresh app process, warm disk cache) and **warm** (reopening Map in the same app process).
2. **Case (b) — Launch straight into Map:** starting `battleplan.exe --recording <path>` directly into the Map view.

## Architectural changes

### Single bounded disk cache (`content-reader-layers::disk_cache`)

Every map and shader disk cache shares one small module (`crates/content-reader-layers/src/disk_cache.rs`) with one binary frame format (`BPCACHE\x01` + `u32` version + 32-byte blake3 cache key + 32-byte blake3 payload checksum), one atomic temp-file-rename writer on a lazily spawned background thread (draining and exiting after 200 ms of idle), and one corruption/version/key validation path that rebuilds transparently on miss, mismatch, or corruption.

- **Location:** all map caches live under `<cache_dir>/BattlePlan/viewer/map-cache/<namespace>/<name>.bin` and compiled shaders live under `<cache_dir>/BattlePlan/shader-cache/v2/<key>.bin`, never in the game install, the Paradox user folder, or user campaign data.
- **Bounded on disk:** every map cache entry writes to a single fixed slot path (`<namespace>/<name>.bin`) with its full blake3 key in the `BPCACHE\x01` header. Changing mods, DLCs, game version, language, or texture quality atomically overwrites the slot in place so stale cache sets never accumulate on disk.
- **Footprint on Spain:** **214.11 MiB** across 69 files in `viewer/map-cache` (`derived` 127.22 MiB / 9 files, `gui` 31.64 MiB / 3 files, `localisation` 14.85 MiB / 1 file, `counters` 13.76 MiB / 4 files, `mesh` 8.67 MiB / 1 file, `positions` 7.09 MiB / 1 file, `combat` 2.87 MiB / 8 files, `folder-inventory` 2.51 MiB / 30 files, `raids` 1.70 MiB / 6 files, `shaders` 1.49 MiB / 2 files — Vulkan `pipeline.bin` and shader source `audit.bin`, `map` 1.34 MiB / 2 files, `key-names` 0.77 MiB / 1 file, `states` 0.18 MiB / 1 file) plus **0.47 MiB** across 49 binary files in `shader-cache/v2`.
- **Two-tier derived map keys (`viewer-playback::derived_cache`):** `recorded_key` hashes `layers.context_digest()` + `game_version` for simulation/map facts (`map_regions`, `geometry`, `movement`, `names`, `asset_bitmaps`, `intel_cells`, `snow_cells`); `full_key` extends it with `art_stack_key()`, `recorded_language`, `texture_quality`, `decode`, and `visual_revision` for art- and localisation-dependent outputs (`borders`, `loc_assets`, GUI/counter caches).
- **Binary shader & GPU pipeline caches (`shader-pipeline`):** `shader-pipeline::cache` reuses `disk_cache::{read_verified_serde, write_verified_serde}` directly (removing bespoke JSON/SHA-256/temp-file logic), and `shader-pipeline::gpu` persists the Vulkan `wgpu::PipelineCache` in `map-cache/shaders/pipeline.bin` keyed by adapter/driver identity and evicted cleanly in `gpu::drop_device`.

### Deferring non-initial 3D and audio assets (`viewer-runtime::deferred`)

`Deferred::lazy` (`OnceLock` + `Mutex<Option<Init>>`) defers ten heavy products that are invisible at the initial world camera altitude or not needed for the first pictured frame: `aircraft`, `railgeom`, `mapbuildings`, `units`, `trees`, `trains`, `bridges`, `weather`, `sprawl`, and `audio`.

No visual or factual shortcut is taken at the initial altitude: terrain, borders, straits, rivers, counters, flags, country names, minimap, and the full native interface render completely on the first pictured frame. Non-minimap combat popup sprites remain lazy via `LazyImages` and `GuiResources::load_lazy_plains_batch` until a popup opens.

### Parallel DAG, overlapped GPU prebuild, and single-pass hour-0 read

- **Content indexing & warm reopen (`content-reader-layers`, `viewer-world::map_assets`):** `FolderInventory` indexes install/mod directories into bounded `folder-inventory/layer-<n>.bin` slots; `playback_shared` reuses immutable lookup tables across map reopens; compiled map shaders and `PostAssets` are retained via `ResolvedLayers::retained_product` (released on map teardown by `release_playback_caches()` to stay within ADR 1431 budgets); `shader_sources::check` is disk-cached in `shaders/audit.bin`.
- **Affinity-aware concurrency (`content-reader-layers::parallel`, `viewer-layer-core::playhead_host`):** `dag.rs` schedules independent `wave1`/`wave2` tasks up to `job_priority::usable_processors()` instead of a hardcoded 6-worker cap, and `at_hour.rs` parallel mirror fills clamp to `job_priority::usable_processors().min(8)`, preserving weak 1–2-core machine headroom.
- **Overlapped `PrebuiltScene` (`viewer-world::scene`, `viewer-playback::document`):** spawned at DAG start (`PrebuildChannels`) so GPU texture upload, terrain mesh/pipelines, borders, rivers, orders, water, sky, shadow, frame, and political passes overlap CPU document loading.
- **Single-pass hour-0 read (`viewer-layer-core::playhead_host`, `viewer-playback::document`):** `covered_fit` / `shrink_to` / `widened` read hour 0 once instead of three times; interactive opens bootstrap initial flags via `read_flag_tables` (5 tables) instead of decoding all 50+ tables before `SideThread` opens; `ensure_playhead_open` opens `SideThread` directly when `Document` finishes, overlapping with `load.scene`.
- **Measurement (`app-runtime::measure`):** gates map `until-pictured` on `!shell.map.loading()` and records `loadStages` when `BATTLEPLAN_MAP_LOAD_RECORD` is set.

### Real bug fixes with unit tests

1. **Inverted `!first_picture_shown` pacing (`viewer-playback::side`):** fixed the `!turn.framed` pacing guard so `first_picture_shown()` wakes the paused side thread on frame 0 without disturbing ADR 1432 steady-state pacing (`side::tests::first_picture_shown_wakes_unframed_side_thread`).
2. **`SideThread` `Arc` cycle and `WARM_DEVICE` leak (`viewer-playback::side`, `viewer-borders::border_pass`):** downgraded `views.set_side_wake` to `Weak<Shared>` and cleared `WARM_DEVICE` in `border_pass::drop_device`, eliminating the ~800 MiB PrivWS and 108 MiB VRAM teardown leak (`side::tests::dropping_side_thread_releases_shared_and_entry`, `border_pass::tests::drop_device_releases_warm_device`).
3. **Deferred-buildings vision seed (`viewer-layers-infrastructure::buildings`):** `Buildings::ensure_seeded` runs before sizing the vision buffer on first zoom-in so deferred buildings inherit initial hour-0 fog/vision state (`buildings::fed::tests::deferred_buildings_seeds_vision_buffer_on_zoom_in`).
4. **Zoom-in blank frame (`viewer::app`):** keeps painting `Presented::kept` while deferred 3D assets load on zoom-in (`app::tests::presented_kept_preserves_map_texture_for_zoom_in_load`).

## Reference measurements

Measured on an 8-core / 16-thread Ryzen 7 9800X3D + `NVIDIA GeForce RTX 5090` (and integrated `AMD Radeon(TM) Graphics` for ADR 1432 iGPU verification) against V1 `Spain-v1.battleplan`. During these measurements `hoi4.exe` was running in the background (`91–99%` total host CPU load, `machineBusyOthers = 0.66–0.78`), stretching wall times by roughly 2.5–3.5× relative to a quiet host while keeping CPU time unaffected.

### End-to-end map startup times (Spain V1, warm disk cache)

| Case | Baseline (pre-work) | Simplified merged (`hoi4.exe` running, `busyOthers = 0.66–0.78`) |
| --- | ---: | ---: |
| Case (a) Warm — reopen Map | `5,301.0 ms` | `1,075.0–1,137.4 ms` (`load` CPU `103 ms`, `load.scene` CPU `27 ms`, `side.first_turn` CPU `37 ms`) |
| Case (a) Cold — first Map open in fresh app | `5,806.5 ms` | `1,185.3–1,470.0 ms` (`load` CPU `151 ms`, `load.scene` CPU `31 ms`) |
| Case (b) Launch straight into Map | `6,615.6 ms` | `1,298.9–1,439.0 ms` (`load` CPU `223 ms`, `load.scene` CPU `28 ms`) |
| Case (a) Cold — fresh empty disk cache | `6,896.2 ms` | `4,195.1 ms` (`busyOthers = 0.742`) |

### Cross-lane verification

- **Frame cost (`dev.py frame-cost`, ADR 1432, standard 1080p Dark WithMap `s3/s7`):** 4/4 PASS — `iGPU s3` `59.9 fps`, `4× CPU = 12.8/16.0 ms`, `gpu = 1.55/3.73 ms`; `iGPU s7` `59.7 fps`, `4× CPU = 13.2/17.0 ms`, `gpu = 1.15/3.35 ms`; `CPU s3` `60.1 fps`, `4× CPU = 12.4/14.3 ms`; `CPU s7` `59.9 fps`, `4× CPU = 12.7/14.8 ms`.
- **Weak-hardware 2-core affinity (`dev.py frame-cost`, affinity `0x5`, 1080p Dark WithMap `s3..s7`):** 5/5 PASS — `59.6–59.9 fps`, frame CPU `1.51–1.65 ms` p50 (`4× CPU = 6.0–6.6 ms <= 16.67 ms`), wall max `20.2–34.3 ms <= 100 ms`.
- **Memory (`dev.py memory-bench`, ADR 1431, warm cache / fresh cache):** `library` `53.0 / 122.3 MiB` (`PASS`), `analytics_idle` `208.2 MiB` PrivWS (`<= 220`) / `338.2 MiB` Commit (peak from default `overview` map tile before switching to `economy`), `analytics_play` `268.4 MiB` PrivWS (`<= 300`) / `358.1 MiB` Commit, `map_open` `954.1 MiB` PrivWS / `622.0 MiB` GPU_Ded, `after_map` `368.3 MiB` PrivWS / **`59.9 MiB` GPU_Ded** (`423.6 MiB` PrivWS transiently on a fresh empty cache while the initial 214 MiB async disk writes drain; VRAM returns completely to the pre-map `59.8 MiB` floor).
- **Cold start (`dev.py startup-bench`, ADR 1430):** `device ready` to `first frame drawn` `29.3 ms` (`empty_library`, `shaders: scene renderer = 10.66 ms`) and `41.9 ms` (`relaunch_analytics`, `shaders: scene renderer = 10.89 ms`); total `541.0 ms` / `652.5 ms` dominated solely by untouched Vulkan driver `gpu: instance` (`425–456 ms`) under `hoi4.exe` load.

[Shared disk cache](../../crates/content-reader-layers/src/disk_cache.rs) · [Content layers](../../crates/content-reader-layers/src/content.rs) · [DAG concurrency](../../crates/content-reader-layers/src/parallel/dag.rs) · [Deferred loader](../../crates/viewer-runtime/src/deferred.rs) · [Derived map cache](../../crates/viewer-playback/src/derived_cache.rs) · [Document loader](../../crates/viewer-playback/src/document.rs) · [Side playback](../../crates/viewer-playback/src/side.rs) · [Shader cache](../../crates/shader-pipeline/src/cache.rs) · [Pipeline cache](../../crates/shader-pipeline/src/gpu.rs) · [Map assets](../../crates/viewer-world/src/map_assets.rs) · [Scene prebuilds](../../crates/viewer-world/src/scene.rs) · [Map viewer](../../crates/viewer/src/app.rs) · [Deferred buildings](../../crates/viewer-layers-infrastructure/src/buildings/fed.rs) · [Map measurement](../../crates/app-runtime/src/measure.rs)
