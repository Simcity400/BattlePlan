# 1435. Map startup under 500 ms

Opening the Campaign Map on a loaded campaign must reach a fully pictured frame—terrain, borders, counters, flags, country names, minimap, and the game's native interface—in under 500 ms without dropping or simplifying any game art, window, tooltip, or recorded fact, and while keeping mods and DLC first-class and scaling cleanly to 1,500 countries.

Two startup cases define the measurement bar against the Spain recording:

1. **Case (a) — Open Map from loaded campaign (primary target `< 500 ms`):** from the user switching from settled Analytics to Map until the full map scene is pictured (`until-pictured` gated on `!shell.map.loading()`), measured both **cold** (fresh app process, warm disk cache) and **warm** (reopening Map in the same app process).
2. **Case (b) — Launch straight into Map:** starting `battleplan.exe --recording <path>` directly into the Map view, reduced as low as the same architecture allows.

## Architectural changes

### Content-addressed disk caches (`content-reader-layers`, `viewer-runtime`, `viewer-playback`, `shader-pipeline`)

All caches live strictly under the app's own cache directory (never in the game install, the Paradox user folder, or user campaign data), write atomically via temp-file rename on a lazily spawned background writer that drains and exits after 200 ms of idle (`disk_cache::write_async` / `flush_async`, returning its thread heap on exit), validate every read with a magic header, format version, and blake3 payload digest, and transparently rebuild on miss, version mismatch, or corruption:

- **Parsed content cache (`BPCR\x00\x02\x00\x00`, `content-reader-layers::disk_cache`):** caches parsed game/mod content definitions (scripted triggers/effects, characters, equipment, buildings, terrain, division names, localisation, states, leader traits, combat tactics, occupation laws, raids, mesh descriptors, and native GUI scripts/sprites/resources) keyed by the blake3 digest of the resolved content stack (game install, build, DLC set, and mod files).
- **Derived map-product cache (`BPMAP\x00\x01\x00`, `viewer-runtime::disk_cache`, `viewer-playback::derived_cache`):** splits derived map outputs across two blake3 keys:
  - `recorded_key` (`map-derived/recorded/v1` + `layers.context_digest()` + `game_version`): map and strategic regions (v2), border meshes and straits (v1), province geometry (v1), movement graph (v1), province bounds and names (v1), asset bitmaps (v5, storing raw `terrain_ids` and RLE-compressed `rivers`/`trees`), snow cells (v1), intel cells (v1), and river meshes (v1).
  - `full_key` (`map-derived/full/v1` + `recorded_key` + `layers.presentation().art_stack_key()` + `recorded_language` + `texture_quality` + `decode` + `visual_revision`): art- and localisation-dependent derived assets, sprites, font atlases, counter portraits, and map icons.
- **Binary shader & GPU pipeline caches (`BPSHD\x00\x03\x00`, `shader-pipeline::cache`, `shader-pipeline::gpu`):** replaces JSON shader-cache serialization with compact binary entries (releasing its in-memory `SHARED_MEMORY` table via `artwork::release_caches()` on map close) and persists per-device Vulkan `wgpu::PipelineCache` blobs (`HeldPipelineCache`) keyed by adapter/driver identity. `gpu::drop_device` and `viewer-borders::border_pass::drop_device` evict per-device `HeldPipelineCache` and `WARM_DEVICE` handles cleanly when ADR 1431's background GPU recycle replaces the device.

### Deferring non-initial 3D and audio assets (`viewer-runtime::deferred`, `viewer-playback`, `viewer`, `viewer-layers-infrastructure`)

`Deferred::lazy` (`OnceLock` + `Mutex<Option<Init>>`) defers ten heavy products that are invisible at the initial full-world camera altitude or not needed for the first pictured frame: `wave1.aircraft` (1,358 ms baseline), `wave2.railgeom` (1,076 ms), `wave1.mapbuildings` (1,030 ms), `wave1.units` (804 ms), `wave2.trees` (720 ms), `wave1.trains` (677 ms), `wave1.bridges` (572 ms), `wave1.weather` (551 ms), `wave2.sprawl` (507 ms), and `content.audio` (113 ms).

No visual or factual shortcut is taken at the initial altitude: terrain, borders, straits, rivers, counters, flags, country names, minimap, and the full native game GUI render completely on the first pictured frame. When the camera zooms into 3D detail altitude, deferred layers initialize on demand:

- `viewer-layers-infrastructure::buildings::fed::Work::take` calls `Buildings::ensure_seeded` before sizing its vision buffer so deferred buildings retain all initial hour-0 fog/vision state on first zoom-in.
- `viewer::app` continues painting the existing `scene_target.texture` while deferred buildings initialize on zoom-in, preventing blank frames during transition.

### Parallel DAG, shared directory indexing, and GPU prebuild overlap

- **Content indexing & warm reopen (`content-reader-layers`):** `FolderMap` / `PathList` and `physfs_zip` index install and mod archives once and retain reusable immutable lookup tables across map reopens (`playback_shared`), released via `release_playback_caches` on map teardown so post-map idle memory stays within ADR 1431 budgets.
- **Unthrottled DAG concurrency (`content-reader-layers::parallel::dag`, `viewer-playback::document`):** removes artificial concurrency throttling in `map_with_limit` and runs all required `wave1` products (`geometry`, `counters`, `icons`, `names`, `assets`, `initial`) and `wave2` (`initial_flags`, `movement`) in parallel.
- **CPU/GPU prebuild overlap (`viewer-world::scene`, `viewer-borders`, `viewer-terrain`, `viewer-scene-base`, `viewer-native-gui`):** starts GPU uploads and pipeline builds (`scene.prebuilt_base`, `scene.pre_terrain`, `scene.pre_borders`, `scene.pre_static_textures`, `scene.pre_frame`, `shaders.post`, `window_art.warm`) as soon as each upstream product completes instead of blocking behind a single serial `load.scene` barrier, cutting `load.scene` from `451–489 ms` to `110–119 ms`.
- **Single-pass hour-0 read, clean teardown, and playback pacing (`viewer-playback::side`, `viewer-layer-core`):** reads hour 0 once (`side.first_read` ~70–81 ms, `side.compose_away` ~37–40 ms), uses a `Weak<Shared>` callback in `views.set_side_wake` so `SideThread` drops without an `Arc` reference cycle on map close, and gates the `!turn.framed` pacing bypass on `first_picture_shown` being `true` (one-shot on frame 0 only), preserving ADR 1432's 60 fps weak-hardware playback budget.
- **Measurement (`app-runtime::measure`):** gates `until-pictured` for the map on `!shell.map.loading()` so timings measure the complete full scene rather than an intermediate early scene, while keeping `viewer-playback::perf_log` disabled unless `BATTLEPLAN_PERF_MAP_LOG` is explicitly set.

## Reference measurements

Measured on an 8-core / 16-thread Ryzen 7 9800X3D + `NVIDIA GeForce RTX 5090` (and integrated `AMD Radeon(TM) Graphics` for ADR 1432 iGPU verification) against the Spain recording (`Spain.battleplan`). Final measurements ran while an unrelated foreground game process kept host background load at `machineBusyOthers = 0.24–0.44` (pre-merge quiet-host Case (a) Cold measured `525.4 ms`).

### End-to-end startup times (warm disk cache, clean unprofiled runs vs baseline)

| Case | Baseline | After (final clean, `busy=0.24–0.31`) | Speedup |
| --- | --- | --- | --- |
| Case (a) Warm — reopen Map | `5,301.0 ms` | **`473.1 / 476.0 / 495.0 ms`** (3 runs, all `< 500 ms`) | **11.1×** |
| Case (a) Cold — first Map open in fresh app | `5,806.5 ms` | **`633.5 / 645.0 / 652.6 ms`** (quiet host pre-merge: `525.4 ms`) | **9.1×** |
| Case (b) Launch straight into Map | `6,615.6 ms` | **`689.7 ms`** | **9.6×** |
| Case (a) Cold — fresh empty disk cache (profiled) | `6,896.2 ms` | **`2,428.0 ms`** (reopen warm: `539.3 ms`) | **2.8×** |
| Case (b) Launch — fresh empty disk cache (profiled) | `6,270.2 ms` | **`2,218.5 ms`** | **2.8×** |

### Phase breakdown (warm disk cache, profiled runs)

| Stage | Base Cold | Base Warm | After Cold | After Warm |
| --- | --- | --- | --- | --- |
| Total `until-pictured` (profiled) | `5,806.5 ms` | `5,301.0 ms` | `741.1 ms` | `535.2 ms` |
| `load` | `3,865.2 ms` | `3,318.4 ms` | `432.5 ms` | `259.2 ms` |
| `document` | `3,250.7 ms` | `3,000.2 ms` | `266.4 ms` | `245.4 ms` |
| `document.admission` | n/a | n/a | `55.5 ms` | `4.4 ms` |
| `content.serial` | `186.2 ms` | `108.5 ms` | `32.9 ms` | `27.5 ms` |
| `content.map` | `140.9 ms` | `63.1 ms` | `17.2 ms` | `12.1 ms` |
| `content.rest` | `313.0 ms` | `337.6 ms` | `25.6 ms` | `25.9 ms` |
| `content.scripted` | `1,138.3 ms` | `970.4 ms` | cached | cached |
| `content.audio` | `113.4 ms` | `170.8 ms` | deferred | deferred |
| `products` (parallel DAG) | `2,639.1 ms` | `2,432.7 ms` | `181.6 ms` | `171.5 ms` |
| `wave1.geometry` | `1,661.1 ms` | `1,452.3 ms` | `75.2 ms` | `128.1 ms` |
| `wave1.counters` | `1,274.4 ms` | `948.2 ms` | `143.2 ms` | `165.1 ms` |
| `wave1.icons` | `1,234.3 ms` | `1,058.0 ms` | `177.7 ms` | `165.9 ms` |
| `wave1.names` | `361.1 ms` | `403.6 ms` | `92.7 ms` | `125.2 ms` |
| `wave1.assets` | `229.0 ms` | `280.5 ms` | `3.7 ms` | `0.1 ms` |
| `wave1.initial` | `155.6 ms` | `150.6 ms` | `46.1 ms` | `31.5 ms` |
| `wave2.initial_flags` | `336.5 ms` | `326.7 ms` | `1.1 ms` | `1.0 ms` |
| `wave2.movement` | `595.3 ms` | `580.9 ms` | `0.5 ms` | `0.6 ms` |
| Deferred 3D waves (`aircraft`, `railgeom`, `mapbuildings`, `units`, `trees`, `trains`, `bridges`, `weather`, `sprawl`) | `507–1,358 ms` each | `12–891 ms` each | deferred | deferred |
| `load.scene` (tail after overlapped prebuilds) | `451.2 ms` | `489.2 ms` | `110.5 ms` | `119.5 ms` |
| Overlapped GPU prebuilds (`prebuilt_base`, `pre_terrain`, `pre_borders`, `pre_static_textures`, `pre_frame`, `shaders.post`, `window_art.warm`) | n/a | n/a | `60–255 ms` (overlapped) | `64–255 ms` (overlapped) |
| `playhead.open` | `126.4 ms` | `135.8 ms` | `9.0 ms` | `8.9 ms` |
| `side.first_read` / `side.compose_away` | n/a | n/a | `69.7 / 39.5 ms` | `81.0 / 37.3 ms` |

### Visual parity and cross-lane verification

- **Pixel parity (baseline vs after, 1920×1080):** `case_a_warm_disk` settled Cold `0.0518/255` mean channel delta (`0.0656%` pixels > 5), settled Warm `0.0033/255` (`0.0200%` > 5), `case_b_warm_disk` `0.0516/255` (`0.0641%` > 5). Zoomed-in 3D verification at `height = 50` confirmed 3D railways, truss bridges, naval bases, city sprawl, winter snow/clouds, and zero blank frames on zoom transition (`4.45 ms/frame` steady-state).
- **Frame cost (`dev.py frame-cost`, ADR 1432, `WithMap` 1080p Dark):** 4/4 PASS — `iGPU s3` `59.9 fps`, `4× CPU = 7.4/15.0 ms`, `gpu = 1.74/3.44 ms`; `iGPU s7` `59.7 fps`, `4× CPU = 11.6/28.0 ms`, `gpu = 1.20/2.71 ms`; `CPU s3` `60.1 fps`, `4× CPU = 11.6/15.6 ms`; `CPU s7` `59.9 fps`, `4× CPU = 11.6/24.7 ms`.
- **Memory (`dev.py memory-bench`, ADR 1431):** `library` `37.9 MiB` PrivWS / `106.3 MiB` Commit / `52.1 MiB` GPU_Ded (`PASS <= 100 / 180`), `analytics_idle` `144.0 MiB` PrivWS / `268.8 MiB` Commit (`PASS <= 220 / 300`; `178.5 / 310.4 MiB` when the default `overview` map tile briefly opens before switching to `economy`), `analytics_play` `240.2 MiB` PrivWS / `332.7 MiB` Commit / `59.7 MiB` GPU_Ded (`PASS <= 300 / 350`), `map_open` `1,013.6 MiB` PrivWS / `623.7 MiB` GPU_Ded, `after_map` **`297.8 MiB` PrivWS / `59.7 MiB` GPU_Ded** (`PASS <= 360 MiB`, returning `GPU_Ded` completely to the pre-map `59.7 MiB` floor; `379.5 MiB` transiently on a fresh empty disk cache while initial 255 MiB background cache writes drain).
- **Cold start (`dev.py startup-bench`, ADR 1430):** `empty_library` normal relaunch `368.5 ms` first frame (`PASS <= 400 ms`; `device ready` to `first frame drawn` `18.9 ms`, `shaders: scene renderer` `7.69 ms`); `relaunch_analytics` normal relaunch `device ready` to `first frame drawn` `59.5 ms` (`502.5 ms` total while foreground game load extended untouched `gpu: instance` to `348.5–466.8 ms`, matching ADR 1432's `573.6 ms` note).

[Content disk cache](../../crates/content-reader-layers/src/disk_cache.rs) · [Content layers](../../crates/content-reader-layers/src/content.rs) · [DAG concurrency](../../crates/content-reader-layers/src/parallel/dag.rs) · [Deferred loader](../../crates/viewer-runtime/src/deferred.rs) · [Map disk cache](../../crates/viewer-runtime/src/disk_cache.rs) · [Derived map cache](../../crates/viewer-playback/src/derived_cache.rs) · [Document loader](../../crates/viewer-playback/src/document.rs) · [Side playback](../../crates/viewer-playback/src/side.rs) · [Shader cache](../../crates/shader-pipeline/src/cache.rs) · [Pipeline cache](../../crates/shader-pipeline/src/gpu.rs) · [Scene prebuilds](../../crates/viewer-world/src/scene.rs) · [Map viewer](../../crates/viewer/src/app.rs) · [Deferred buildings](../../crates/viewer-layers-infrastructure/src/buildings/fed.rs) · [Map measurement](../../crates/app-runtime/src/measure.rs)
