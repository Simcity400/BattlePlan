# 1430. Desktop app cold start under 400 ms

BattlePlan's desktop app (`battleplan.exe`, package `app-shell`) previously took ~1.88–2.01 s from process start to its first interactive frame on a dual-GPU Windows machine. Nearly all of that time was spent before the first frame began: enumerating both DirectX 12 and Vulkan adapters synchronously (only to discard every DX12 adapter in favour of Vulkan), scanning Vulkan implicit layers and secondary GPU ICDs during `vkCreateInstance`, loading and unloading the winning ICD DLL, scanning the OS font directory for bundled theme fonts, eagerly parsing recorded YAML localisation for equipment icons during recording open, and running every CPU startup phase strictly after GPU device creation finished.

This ADR sets the startup architecture and budget that bring normal relaunch to under 400 ms from process start to first interactive frame while keeping every safety, mod, and data-honesty invariant intact.

## Startup architecture

### 1. Vulkan-first GPU selection with automatic DX12 fallback

On Windows, when `WGPU_BACKEND` is unset, `viewer::embed::Gpu::open_with` creates a Vulkan-only `wgpu::Instance` first and enumerates Vulkan adapters. If a hardware Vulkan adapter (`device_type != Cpu`) is chosen, DirectX 12 is never touched—avoiding ~1.4 s of `D3D12CreateDevice` probes across discrete and integrated GPUs—and the Vulkan instance is shared with `shader_pipeline::gpu::share_instance`.

If Vulkan yields no hardware adapter (or fails), `open_with` falls back cleanly to `Backends::DX12`, whose adapters include the WARP software renderer (or keeps a software Vulkan adapter if DX12 also fails). Explicit `WGPU_BACKEND` overrides are honoured verbatim.

The shared instance `shader_pipeline::gpu::instance()` that offscreen, artwork and test devices use before or without a map makes the same choice through the same `shader_pipeline::gpu::vulkan_then_dx12`, judging by the adapters each backend enumerates. A machine with a hardware Vulkan adapter therefore never creates DX12 there either, and a machine without Vulkan (VMs, CI runners, older GPUs) still gets DX12 or WARP.

### 2. Validated Windows Vulkan ICD startup cache

On Windows, `app_runtime::gpu_startup::prepare_single_threaded` runs on the main thread before any worker threads or graphics drivers are started:

- Unless the user configured Vulkan layers (`VK_LOADER_LAYERS_DISABLE`, `VK_INSTANCE_LAYERS`, `ENABLE_VK_LAYER_*`, RenderDoc, or Steam), it sets `VK_LOADER_LAYERS_DISABLE=~implicit~` so third-party implicit layers are not scanned on launch.
- It computes a `display_fingerprint` from the Windows Display Adapter class registry (`DriverDesc`, `MatchingDeviceId`, `VulkanDriverName`) and `HKLM\SOFTWARE\Khronos\Vulkan\Drivers`.
- It validates `<cache>/gpu-startup.json` against `(CACHE_VERSION, WGPU_POWER_PREFERENCE, display_fingerprint)` plus exact `(len, mtime_ns)` stamps on both the ICD JSON manifest and the ICD DLL. On a valid hit, it sets `VK_DRIVER_FILES` to that single manifest so `vulkan-1.dll` skips probing secondary GPUs. (Pre-pinning the ICD DLL via `LoadLibraryW` was tested and rejected: holding the Windows Loader Lock during `LoadLibraryW` stalled concurrent worker thread startup and measured ~3 ms slower overall than letting `vulkan-1.dll` load the single filtered manifest directly.)
- After the device opens, if the run was cold (or if the opened adapter does not match the cached `(backend, vendor, device)`), a background thread records or invalidates `gpu-startup.json`. Any driver update, GPU change, power-preference change, or manifest change invalidates the cache automatically and self-heals on the next launch.

### 3. Persistent `scene-render` pipeline cache

`viewer-gpu` requests `wgpu::Features::PIPELINE_CACHE` whenever the adapter advertises it. `Shell::prepare` reads `<cache>/scene-pipeline-cache.bin` off the GPU thread; `Shell::assemble` validates the binary envelope (`BPPCA001` magic + 32-byte `blake3` key over `(backend, device_type, vendor, device, driver, driver_info, texture_format, shader_digest)` where `shader_digest` hashes `scene_render::SHADER_SOURCES`) and passes the validated `wgpu::PipelineCache` (with `fallback: true`) into `scene_render::Renderer::new_with_cache`. On a cache miss, `get_data()` is written atomically on the background cache-writer thread, which is joined on shutdown.

### 4. Concurrent CPU preparation and background I/O DAG

`Shell::new` is split into `Shell::prepare` (GPU-free) and `Shell::assemble` (GPU-dependent):

- As soon as folders and `gpu_startup::prepare_single_threaded` finish, a `"battleplan prep"` thread runs `Shell::prepare` concurrently with GPU/surface creation (`Gpu::open_headless` or `Gpu::open_for_window`) and window creation:
  - Names the shared Rayon pool.
  - Reads shared folders, `settings.json`, `pages.json`, `campaign-notes.json`, and builds the widget catalogue and `App`. The empty window places the archive at the top of the sidebar. Opening a campaign brings in its map and dashboard navigation, playback controls and timeline. The first interactive launch shows **Set up folders** over the workspace with detected locations and the recordings destination. Dismissing it saves the current choices, including when all defaults were accepted. Later changes live in **Settings → Folders**. A requested recording takes precedence over the one-shot **Update and reopen** request and automatic resume. The update request applies only to the requested version. If either game folder is missing, playback opens in Analytics and map setup is available on demand.
  - Resolves theme styles, builds `TextSystem`, warms the cached tabular primary font (`OnceLock`), and starts the projection pool and background I/O pool.
  - Immediately dispatches startup I/O effects (`LibraryEffect::List`, `CampaignEffect::Open`, and recorder flags) onto the background pool.
  - Pre-reads raw `scene-pipeline-cache.bin` bytes.
- In windowed mode, `window::run` no longer creates the `wgpu::Instance` or `wgpu::Surface` on the UI thread inside `resumed`, keeps the window hidden until Frame 1 presents (`Back::Show`) so windowed cold starts never flash a blank window, and launches `start_recorder` on a background thread so the window and frame thread start immediately.
- Once `CampaignEffect::Open` opens a recording during GPU init, `prewarm_analytics` generically arranges the active Analytics page (built-in, custom, or all-widgets) for every role referenced by the page via `dashboard_engine::Page::new`, honours saved `campaign-notes.json` branch/hour/header resume state (falling back to launch overrides then default branch), resolves `player_tag` and active tag presence directly from `Countries` (`holders`, <0.1 ms, without waiting on localisation/identities), and runs `countries.at(hour)` (identities), `groups`, `art::read_native` (when game folders are configured), `live.deliver(tables)`, and `live.deliver(windows)` concurrently while GPU init completes.
- Once both GPU init and `Shell::prepare` finish, `Shell::assemble` builds `Chrome` and `scene_render::Renderer` (with the pipeline cache). On Frame 1, `shell::frame::draw` waits for the startup open/library/countries/groups work, consumes matching `prewarmed` deliveries across primary and comparison roles immediately, resolves any remaining urgent asks, projects every visible widget synchronously in parallel (`room = u64::MAX`), resolves configured game art in parallel (or missing-folder art placeholders synchronously) and refreshes affected widget scenes before `paint_frame` so Frame 1 draws with **every visible widget already at the hour** (`frames = 1`, `pending = 0`), no loading dots, no `"The player"` placeholder, and no pop-in. Once Frame 1 settles, `release_content_caches()` runs for every opened reader (primary and comparison).

### 5. Stat-validated library index cache

`app_details::io::list_cached` stores `<cache>/library-index.json`, keyed by `(version, folder)` and per-file `(len, mtime_ns)`. Unchanged `.battleplan` files reuse their recorded `RecordingId` without reopening and parsing every archive on launch; modified, added, removed, or unreadable files are rescanned, and corrupt cache files are discarded cleanly.

### 6. Fast cold content reading, on-demand metadata, and zero cache crutches

- **Event Feed kind counts on demand**: `native_politics::feed_view` no longer attaches a whole-campaign `Param::Campaign` side read to `READS` (which previously scanned every recorded event across the entire campaign on startup). Instead, `recorder_forms::windows::scan_index_filtered` scans only `form.index` (skipping `children` and non-shown kinds) on demand when the Event Feed Settings popover is opened, feeding `feed_view::count_occurrences` for exact moment counts.
- **Deferred idea category presets**: `Reader::countries` no longer eagerly reads `common/idea_tags/` (`idea_category_presets`); presets load lazily in the background after Frame 1 settles or when entering Edit mode.
- **Fast localisation & parallel zstd packing**: `content_reader_localisation` scans YAML directly on UTF-8 bytes without `Vec<char>` or skipped-language allocations, merges into a single pre-sized `HashMap` sorted once (`Entries::Sorted`), skips redundant `blake3` hashing when `packed_key` is present, and packs `CompressedTable` blocks in parallel at zstd level 1.
- **Fact-pack chunk cache & parallel content readers**: `content_reader_layers::content::facts::Pack` keeps up to `KEPT_CHUNKS = 16` decompressed 2 MB chunks during load bursts (freed by `release_caches()`) with per-chunk deduplication locks so parallel readers never thrash or redundantly decompress the same chunk. Recorded `Content` holds a `Loading` scope guard on `ResolvedContent.layers` during startup (deduplicating `key_name_products`, `DynamicTokens`, `interface` files, and `equipment::Database` across parallel readers) and releases startup caches via `release_content_caches()` once Frame 1 settles. Directory parsers across `content-reader-key-names` (`equipment` batch-decided slot retries + parallel initial parse, `scripted_triggers` names & bodies, `scripted_effects`, `characters`, `country_tags`, `unit_leader::needs`), `content-reader-politics` (`ideas`, parallel `ideas` + `characters`, `power_balance`, `faction_goals`), `content-reader-military` (`industrial_organisations`, `mio_traits`, `special_projects`, `technology`), `content-reader-equipment-graphics`, `content-reader-gui` (hoisted `DynamicTokens::read`), `content-reader-scripted-localisation` (`LazyNames` + `Shape::DiscardBody` validating all trigger blocks without building unused `Item` trees or `Bodies` bytecodes, parsing only requested entries on demand), and `content_art::equipment_icon` (`ScriptedContent::read_triggers_only` + `equipment_graphics::Content::load_shared` + concurrent `std::thread::scope`) run in parallel across cores without relying on disk caches.
- **Fast script parsing, zero-clone initial tables, O(N) visibility updates, and overlapped row/form assembly**: `content_reader_script` caches O(1) trigger/effect/count-trigger lookup tables keyed by static slice identity, eliminates per-token/per-field clones and lowercase heap allocations in `native::read`, `key_names`, `scope`, and `trigger_grammar` (caching `KeyReader` in `Node::Class`), and uses a fast hasher in `Bodies::new`. `ScriptedContent::names` loads lazily on first scripted localisation lookup (`LazyNames`). `Designs::design_name` resolves design names without loading unused icon stacks for `production.design-stats`. `dataset::state::Shown` holds `Arc<State>` directly (zero-clone `state()` on Hour 1), supports `set_sorted` with single-pass key deduplication, and `Table::apply_sorted` fast-paths empty tables. `dashboard_engine::Page` stores hidden widget keys in a `HashSet`, quiets sources in O(N) via a single `heard` set, and exposes `show_batch` so large pages (such as a 193-widget All-Widgets page) do not re-scan every source per hidden widget. `dashboard_live::on_reader` overlaps country-independent forms (`indep_forms`), `world.countries` → country-dependent forms, and all other `Rows` concurrently.
- **Lazy bundled theme fonts and lazy recorded equipment pictures**: `scene_text::Catalogue::bundled_shared()` caches bundled theme faces in a `OnceLock`; `content_art::equipment_icon::recorded_pictures` defers `RecordedStack::of` until the first `variant_icon` query; `recording::run_inline` suppresses Rayon fan-out while `Identities::later` initialises its `OnceLock`.

## Budget and benchmark

Run `python tools/dev.py startup-bench --bin <path-to-release-battleplan.exe> --recording Spain --scratch <scratch>` to measure and gate both truly cold runs (startup caches cleared before each run) and normal relaunches against this budget. Both truly-cold and normal-relaunch summaries must pass `firstFrameMedianMs <= relaunch_ms`, and Analytics scenarios additionally gate on `widgetsReadyMedianMs <= relaunch_ms` and strict Frame 1 completeness (`pictured.frames == 1`, `startup.frames == 1`, `pending == 0`, and expected page identity):

```toml
[cold-start-benchmark]
relaunch_ms = 400
```

Measured on the quiet Windows reference machine (RTX 5090 + Radeon iGPU, default environment without `WGPU_BACKEND`, release build, 5 normal-relaunch runs and 3 truly-cold runs per scenario):

| Scenario | Before (med / worst) | After truly cold (med / worst) | After normal relaunch (med / worst) |
| --- | ---: | ---: | ---: |
| Empty library (first frame) | 2,008.1 / 2,338.8 ms | 381.9 / 425.0 ms | 344.7 / 353.8 ms |
| Library with Spain (first frame) | 1,964.6 / 2,095.5 ms | 374.8 / 383.1 ms | 346.3 / 351.8 ms |
| Relaunch to Spain Analytics (first frame) | 1,884.4 / 2,171.8 ms | 398.5 / 404.6 ms | 365.0 / 374.6 ms |

The benchmark gates on median `<= 400 ms` across both truly-cold and normal-relaunch runs (worst individual cold runs can vary with OS/driver jitter). With full Frame 1 widget readiness (Spain Analytics across all 10 built-in pages plus the synthetic 193-widget `relaunch_all_widgets` page, verified at `frames = 1`, `pending = 0`), the entire CPU data pipeline (`open` → `countries` → `prewarm: tables` + `prewarm: windows` + `art`) finishes overlapped behind GPU initialisation on standard desktop viewports (`1280×720`), leaving `open: ready` within `< 1 ms` of `library: ready` and painting every visible widget on Frame 1 with zero pop-in.

[GPU startup cache](../../crates/app-runtime/src/gpu_startup.rs) · [Vulkan-first open](../../crates/viewer/src/embed.rs) · [Shell startup](../../crates/app-runtime/src/shell/startup.rs) · [Library cache](../../crates/app-details/src/io.rs) · [Scene pipeline cache](../../crates/scene-render/src/lib.rs) · [Bundled fonts](../../crates/scene-text/src/fonts.rs) · [Lazy equipment pictures](../../crates/content-art/src/equipment_icon.rs) · [Inline batch guard](../../crates/recording-query/src/threads.rs) · [Fact pack chunk cache](../../crates/content-reader-layers/src/content/facts.rs) · [On-demand feed counts](../../crates/native-politics/src/feed_view.rs) · [Startup bench](../../tools/local/startup_bench.py)
