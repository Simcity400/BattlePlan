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

- **Content indexing, shared packs, and warm reopen (`content-reader-layers`, `recording`, `app-base`, `viewer-world::map_assets`):** `FolderInventory` uses a flat binary codec (`FOLDER_INVENTORY_VERSION = 2`) in bounded `folder-inventory/layer-<n>.bin` slots; `ResolvedLayers::finish()` hashes layer digests in parallel and `apply_overlay` uses a `HashMap` sorted once; `Pack::open_shared` shares a single weak-cached `Arc<Pack>` across `app-base`, `recording-facts`, and `viewer-playback`; `art::read_native` arms `ResolvedLayers` change watches and runs the initial pre-watch validation on the background art thread so the first Map open hits `playback_shared` cleanly in ~0.4 ms; `playback_shared` reuses immutable lookup tables across map reopens; compiled map shaders and `PostAssets` are retained via `ResolvedLayers::retained_product` (released on map teardown along with `disk_cache::flush_async()` and `recording::release_scratch()` to stay within ADR 1431 budgets); `shader_sources::check` is disk-cached in `shaders/audit.bin`.
- **Compact binary caches (`map-snow`, `map-products`, `content-reader-gui`, `viewer-playback::derived_cache`):** `SnowComposition` uses a flat binary codec (`v3`) and `PreparedSnowCells` + `OperandHasher` decouple snow preparation from `wave1.assets`; `KeptRegistry` v2 packs per-sprite summary flags (1 byte/sprite + indexed `lazy_effects`) so `for_each_visible_sprite_summary` scans without deserializing unused sprites; GUI window layouts cache per viewport in `gui/windows_{w}x{h}.bin`.
- **Affinity-aware concurrency (`content-reader-layers::parallel`, `viewer-layer-core::playhead_host`):** `dag.rs` schedules independent `wave1`/`wave2` tasks up to `job_priority::usable_processors()` instead of a hardcoded 6-worker cap, `parallel::carried` runs `engine_allocation::collect()` before worker exit, and `at_hour.rs` parallel mirror fills clamp to `job_priority::usable_processors().min(8)`, preserving weak 1–2-core machine headroom.
- **Overlapped `PrebuiltScene` and Frame-0 GPU uploads (`viewer-world::scene`, `viewer-gpu`, `viewer-native-gui`, `viewer-models`, `viewer-terrain`, `viewer-aircraft`, `viewer-playback::document`):** spawned at DAG start (`PrebuildChannels`) so GPU texture upload, warmed terrain (`Terrain::new_warmed`, fast `Coast::new`), borders, rivers, parallel orders/arrows/radars, water, sky, shadow, 3D map frame (`Arena` + `warm_geometry` + parallel `ModelPass::make_all_resident` texture decoding), `SpritePass` + `IconTextures::deferred` (pre-warming only the country-name font pages always drawn on Frame 0), and political passes overlap CPU document loading. `SpritePass::upload_changed` uploads unloaded Frame-0/first-use static GUI groups in parallel via `DeferredGui::warm_pages` with zero extra VRAM.
- **Zero-re-read hour-0 preload (`viewer-layer-core::playhead_host`, `viewer-layers-political`, `viewer-playback::document`):** `HourTables::declare` preserves preloaded tables and skips early `shrink_to` while `keep_preloaded` is active, then `finish_preloaded` drops unused preloaded mirrors and shrinks kept mirrors once right before turn 1 (`side.tables_advance = 0.0 ms`, zero missed tables); `Political::compose` prepares classes and zone plans directly before settle; interactive opens bootstrap initial flags via `read_flag_tables` and start `Bytes::now` before `Reading::now`.
- **Measurement (`app-runtime::measure`):** gates map `until-pictured` on `!shell.map.loading()` and records `loadStages` when `BATTLEPLAN_MAP_LOAD_RECORD` is set.

### Real bug fixes with unit tests

1. **Inverted `!first_picture_shown` pacing (`viewer-playback::side`):** fixed the `!turn.framed` pacing guard so `first_picture_shown()` wakes the paused side thread on frame 0 without disturbing ADR 1432 steady-state pacing (`side::tests::first_picture_shown_wakes_unframed_side_thread`).
2. **`SideThread` `Arc` cycle and `WARM_DEVICE` leak (`viewer-playback::side`, `viewer-borders::border_pass`):** downgraded `views.set_side_wake` to `Weak<Shared>` and cleared `WARM_DEVICE` in `border_pass::drop_device`, eliminating the ~800 MiB PrivWS and 108 MiB VRAM teardown leak (`side::tests::dropping_side_thread_releases_shared_and_entry`, `border_pass::tests::drop_device_releases_warm_device`).
3. **Deferred-buildings vision seed (`viewer-layers-infrastructure::buildings`):** `Buildings::ensure_seeded` runs before sizing the vision buffer on first zoom-in so deferred buildings inherit initial hour-0 fog/vision state (`buildings::fed::tests::deferred_buildings_seeds_vision_buffer_on_zoom_in`).
4. **Zoom-in blank frame (`viewer::app`):** keeps painting `Presented::kept` while deferred 3D assets load on zoom-in (`app::tests::presented_kept_preserves_map_texture_for_zoom_in_load`).
5. **Early `HourTables::declare` shrink on preloaded hour-0 mirrors (`viewer-layer-core::playhead_host::at_hour`):** deferred shrinking while `keep_preloaded` is active until `finish_preloaded` so `on_reader` bootstrap declarations do not strip columns immediately needed after `set_view` (`at_hour::tests::keep_preloaded_defers_shrink_until_finish_preloaded`).

## Reference measurements

Measured on a quiet 8-core / 16-thread Ryzen 7 9800X3D + `NVIDIA GeForce RTX 5090` (and integrated `AMD Radeon(TM) Graphics` for ADR 1432 iGPU verification) against V1 `Spain-v1.battleplan` (`~4%` idle host CPU, release build).

### End-to-end map startup times (Spain V1, warm disk cache)

| Case | Pre-ADR-1436 baseline | Quiet-host final (5 trials Case a / 3 trials Case b) |
| --- | ---: | ---: |
| Case (a) Cold — first Map open in fresh app | `5,806.5 ms` | **473.1 ms med** (`445.0–480.4 ms`, all `< 500 ms`; `document.admission = 0.4 ms`) |
| Case (a) Warm — reopen Map | `5,301.0 ms` | **465.3 ms med** (`445.7–469.5 ms`, 2nd reopen `462.7 ms med`) |
| Case (b) Launch straight into Map | `6,615.6 ms` | **635.4 ms med** (`606.7–642.6 ms`, down from `883.0 ms` quiet-host baseline) |
| Case (a) Cold — fresh empty disk cache | `6,896.2 ms` | `2,167.8 ms` (first-time cache build) |

### Cross-lane verification

- **Frame cost (`dev.py frame-cost`, ADR 1432, 1080p Dark overview `s3..s7`):** 25/25 PASS — `iGPU` `59.7–59.9 fps`, wall max `7.1–8.0 ms`, `4× CPU = 6.3–7.2 / 9.6–11.6 ms`, `gpu = 1.15–1.77 / 3.20–3.75 ms`; `CPU` `59.9–60.1 fps`, wall max `3.5–5.4 ms`; `4-core (0xF)` `59.9–60.1 fps`, wall max `3.3–4.9 ms`; `2-core (0x5)` `59.7–60.1 fps`, wall max `5.3–19.6 ms`; `1-core (0x1)` `59.7–60.1 fps`, wall max `5.6–24.9 ms`. Full-screen Map playback (`s3..s7`): 15/15 PASS — `4-core (0xF)` `60.1 fps` (wall max `8.6–17.2 ms`), `2-core (0x5)` `60.1 fps` (wall max `11.8–17.8 ms`), `1-core (0x1)` `58.6–59.8 fps` (wall max `28.7–58.4 ms`).
- **Memory (`dev.py memory-bench`, ADR 1431):** `library` `36.6 / 102.9 MiB` (`PASS`), `analytics_idle` `173.5 / 230.3 MiB` (`PASS`), `analytics_play` `253.0 / 339.6 MiB` (`PASS`), `map_open` `1,030.9 MiB` PrivWS / `627.5 MiB` GPU_Ded, `after_map` `278.9–290.4 MiB` PrivWS on warm cache (`<= 360 MiB`) / `59.6 MiB` GPU_Ded (`393.2 MiB` PrivWS transiently on a fresh empty cache after compiling 49 shaders from scratch, improved from `423.6 MiB` previously; VRAM returns completely to the pre-map `59.6 MiB` floor).
- **Cold start (`dev.py startup-bench`, ADR 1430):** 3/3 PASS (`<= 400 ms` normal relaunch) — `empty_library` **344.7 ms** med (`353.8 ms` worst; cold `381.9 ms`), `library_with_recording` **346.3 ms** med (`351.8 ms` worst; cold `374.8 ms`), `relaunch_analytics` **365.0 ms** med (`374.6 ms` worst; cold `398.5 ms`).

[Shared disk cache](../../crates/content-reader-layers/src/disk_cache.rs) · [Content layers](../../crates/content-reader-layers/src/content.rs) · [DAG concurrency](../../crates/content-reader-layers/src/parallel/dag.rs) · [Deferred loader](../../crates/viewer-runtime/src/deferred.rs) · [Derived map cache](../../crates/viewer-playback-support/src/derived_cache.rs) · [Document loader](../../crates/viewer-playback/src/document.rs) · [Side playback](../../crates/viewer-playback/src/side.rs) · [Shader cache](../../crates/shader-pipeline/src/cache.rs) · [Pipeline cache](../../crates/shader-pipeline/src/gpu.rs) · [Map assets](../../crates/viewer-world/src/map_assets.rs) · [Scene prebuilds](../../crates/viewer-world/src/scene.rs) · [Map viewer](../../crates/viewer/src/app.rs) · [Deferred buildings](../../crates/viewer-layers-infrastructure/src/buildings/fed.rs) · [Map measurement](../../crates/app-runtime/src/measure.rs)
