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
  - Reads shared folders, `settings.json`, `pages.json`, `campaign-notes.json`, and builds the widget catalogue and `App`.
  - Resolves theme styles, builds `TextSystem`, warms the cached tabular primary font (`OnceLock`), and starts the projection pool and background I/O pool.
  - Immediately dispatches startup I/O effects (`LibraryEffect::List`, `CampaignEffect::Open`, and recorder flags) onto the background pool.
  - Pre-reads raw `scene-pipeline-cache.bin` bytes.
- In windowed mode, `window::run` no longer creates the `wgpu::Instance` or `wgpu::Surface` on the UI thread inside `resumed`, and `start_recorder` launches on a background thread so the window and frame thread start immediately.
- Once both GPU init and `Shell::prepare` finish, `Shell::assemble` builds `Chrome` and `scene_render::Renderer` (with the pipeline cache). On Frame 1, `Shell::frame` drains already-completed pool replies before painting—so library listings and reopened campaigns that finished during GPU init are already present on Frame 1 with real data or honest loading state.

### 5. Stat-validated library index cache

`app_details::io::list_cached` stores `<cache>/library-index.json`, keyed by `(version, folder)` and per-file `(len, mtime_ns)`. Unchanged `.battleplan` files reuse their recorded `RecordingId` without reopening and parsing every archive on launch; modified, added, removed, or unreadable files are rescanned, and corrupt cache files are discarded cleanly.

### 6. Lazy bundled theme fonts and lazy recorded equipment pictures

- `scene_text::Catalogue::bundled_shared()` caches the bundled theme faces in a `OnceLock`. Both `scene_text::Fonts::pick` (with separate `(bundled, fontdb::ID)` keys so IDs never collide with system fonts) and `app_ui::chrome::Chrome::refont` resolve bundled theme faces directly without scanning OS font directories.
- `dashboard_base::products::equipment_icon::recorded_pictures` defers `recording_facts::RecordedStack::of` (and its YAML localisation parse) until the first `variant_icon` query instead of parsing every localisation file synchronously during `open: recorded facts`.
- `recording::run_inline` suppresses Rayon pool fan-out while `recording_identities::looks::on_reader` initialises `Identities::later`'s `OnceLock`, eliminating a work-stealing deadlock when Analytics dataset queries and header country identity lookups race on the first frame after a fast campaign open.

## Budget and benchmark

Run `python tools/dev.py startup-bench --bin <path-to-release-battleplan.exe> --recording Spain --scratch <scratch>` to measure both truly cold runs (startup caches cleared before each run) and normal relaunches against this budget:

```toml
[cold-start-benchmark]
relaunch_ms = 400
```

Measured on the Windows reference machine (RTX 5090 + Radeon iGPU, default environment without `WGPU_BACKEND`, release build, 5 normal-relaunch runs and 3 truly-cold runs per scenario):

| Scenario | Before (med / worst) | After truly cold (med / worst) | After normal relaunch (med / worst) | Peak private RAM (before -> after) |
| --- | ---: | ---: | ---: | ---: |
| Empty library (first frame) | 2,008.1 / 2,338.8 ms | 372.4 / 379.6 ms | 342.1 / 347.3 ms | 316.8 -> 139.4 MB |
| Library with Spain (first frame) | 1,964.6 / 2,095.5 ms | 374.7 / 378.2 ms | 334.9 / 345.1 ms | 312.0 -> 139.3 MB |
| Relaunch to Spain Analytics (first frame) | 1,884.4 / 2,171.8 ms | 399.7 / 406.4 ms | 390.9 / 399.9 ms | 506.8 -> 351.7 MB |
| Relaunch to Spain Analytics (widgets ready) | 2,196.0 / 2,539.3 ms | 517.4 / 523.7 ms | 508.5 / 513.4 ms | — |

[GPU startup cache](../../crates/app-runtime/src/gpu_startup.rs) · [Vulkan-first open](../../crates/viewer/src/embed.rs) · [Shell startup](../../crates/app-runtime/src/shell.rs) · [Library cache](../../crates/app-details/src/io.rs) · [Scene pipeline cache](../../crates/scene-render/src/lib.rs) · [Bundled fonts](../../crates/scene-text/src/fonts.rs) · [Lazy equipment pictures](../../crates/dashboard-base/src/products/equipment_icon.rs) · [Inline batch guard](../../crates/recording/src/threads.rs) · [Startup bench](../../tools/local/startup_bench.py)
