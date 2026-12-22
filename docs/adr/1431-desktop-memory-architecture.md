# 1431. Desktop memory architecture and bounds

Release runs of `battleplan.exe` previously held `499 MB` Private Working Set (`690 MB` Commit) on an idle Analytics page, grew to `5,160 MB` Private Working Set (`5,398 MB` Commit) during fast playback, and retained `5,400 MB` Private Working Set (`5,986 MB` Commit) after opening and closing the Campaign Map. This ADR records the data-structure, cache, allocator, thread-pool, and GPU residency architecture used to reduce these costs without slowing playback, scrubbing, or hover, while preserving exact recorded facts, honest `"not recorded"` states, first-class mod support, and 1,500-country scaling with no made-up caps.

## Desktop budget and ownership

The desktop budget is under 1,000,000,000 bytes of private working set, including peaks. Measure private bytes separately. Windows includes GPU backing in private bytes even while those pages have no physical working set. Section 6 describes that cost. The earlier per-scenario figures below are historical targets for their benchmark.

Opening the recording installs a reader. The embedded viewer requests its document on the first frame or export. A full-page map leaves the dashboard as it stands: its page, widget models and reader caches are kept, it is neither drawn nor updated while the map covers it, and coming back shows it at once and seeks it to the playhead. Leaving the map parks the map the same way: its scene, textures and playhead stay on the device, its size-dependent render targets, shadow maps and post chain are released, and coming back revives it in one frame instead of loading it again. A parked map ends when its recording, history, game folders or surface format change, or the recording closes. Tearing either down on every visit cost 2.5 s to come back to the map and 105 ms to come back to the dashboard, to save memory the next visit paid for again. A map tile can still use the live dashboard alongside it. An art batch shares one catalogue until its last request finishes.

The widget picker can request a still while the dashboard remains visible. Its widgets keep their displayed models and give up the live query caches before rendering the still. Hover follows the widget ID across a layout change and ends when the page is released. Embedded maps and previews on the same recording reader can reuse the open scene when the folders, verification settings, visual choices, quality and source generation agree. Each keeps its own playback position. The reader holds a weak reference so closing the last view releases the scene. Loads with explicit visual fallback decisions resolve those independently.

Each step of the map's load runs as soon as the steps it uses are done. The graphics thread starts together with the graph, and each part of the scene is built once what it draws from is there. The terrain bitmaps are a step of their own: textures, rivers, borders, snow and the map frame need them and need no shader. The first picture does not wait for supply trains it does not draw. Their wagon models are the largest set of models the load reads. When the camera opens above the height where trains appear, the scene is handed over without them, and the same thread then reads and builds them, so their textures are not on the graphics card while the load's own sources still are. When the camera opens below that height they start with the other parts, and the first picture waits for them, as it does if the camera is on its way there. When someone zooms in before they are ready, the rails fade in as usual and the trains start their own fade once they are there. An export waits for every part. The prebuilt scene and its sprite pass use the same device texture cache. Device loss rebuilds the textures through that same reader. The bitmap cache and scene share one palette index per pixel. During upload the renderer expands adjacent indices into the same four-channel texture one strip at a time. The camera cover owns its terrain stream and reuses common patches when panning. The sources are freed on a background thread at normal priority: freeing takes the content graph's lock, and a slower thread could hold it while someone waits. The playhead reads the columns declared by the active layers. When playback pauses the displayed mirrors answer interactions. The feed stops its look-ahead worker and gives up its column cursors. A cursor survives until its last continuous reader leaves. Playback resumes from the displayed hour.

The playhead interns text once across its tables. Each layer borrows the immutable text pages through its mirror, stores text IDs in its rows and owns its subsequent edits. A row index holds only slot numbers and compares the original 128-bit keys on collision. The recording reader, its mirrors and each layer build that index on the first lookup. Only the primary playhead keeps column cursors between frames. Secondary readers can follow a column without extending its lifetime across a pause. Materializing the whole recording dictionary in every layer that uses one text column multiplied memory on each seek.

A layer waiting for a deferred table keeps its last published picture. Once all of its inputs catch up it composes from the current mirrors, just as it does after a seek. A parked layer previously kept every intervening step, including changes to unrelated tables, for as long as the playhead stayed ahead of the worker.

The shell registers a stale recording immediately so progress and cancellation are available. It starts background work after the map loading pass, allowing the rebuild scheduler to see the resident scene when assigning work. After acquiring the update lock, the rebuild compares the on-disk revision with the open recording. A match shares the recording's session fact slice and its decoded pack with playback. A newer revision supplies its own facts. Only one recording rebuild runs in the shell at a time. Closing the recording cancels queued work or joins the active worker.

Playback and the background rebuild stream the same column format. An active cursor holds one part. When it exhausts the changes in a part, the first hour beyond that part is the next wake-up even if the following part has yet to load. The rebuild's immutable lexical pool keeps the text in insertion order in one byte array. Its hash table holds only IDs, resolving collisions against the original bytes.

## Top baseline consumers

Before any code changes, heap profiling and Windows counters on the untouched release binary (`1920×1080`, Spain recording, Economy page) identified the primary consumers:

- **Uncompressed per-bucket series maps (`dashboard-live` + `views::series`):** `~4,435 MB` across closed bucket `BTreeMap<u64, Bucket>` tables and `~429 MB` in `Kept::present` duplicate series buffers.
- **Unbounded map GPU + CPU residency (`viewer`, `viewer-runtime`, `shader-pipeline`):** DX12 default backend + leaked `device_shared` `wgpu::Device` (`120 MB` VRAM) + separate artwork `wgpu::Device` + unrecycled `wgpu::Instance` and staging buffers retained `~1,090 MB` Commit and `~218 MB` GPU-dedicated memory even after closing the Map.
- **Duplicated content graphs and session facts (`content-reader-*`, `recording-facts`, `app-content::art`, `viewer-playback`):** full `SESSION_FACTS` buffered in RAM (`15–30 MB` across multiple callers), uncompressed `Localisation` (`15–100 MB`), two independent `SpriteSet` trees (`~40 MB`), eager GUI AST parsing (`~60 MB`), eager `ideas()` / `characters()` (`~19 MB`), and per-file `Vec<u8>` / `BTreeMap` trees inside `ResolvedLayers` (`~28 MB`).
- **Unbounded caches (`recording`, `dashboard-live`, `dataset::keyed`, `dashboard-text::artwork`, `content-art::equipment_icon`):** `56 MB` recording epoch cache, `20 MB` materialised lanes, `16 MB` spare buffers, unbounded `Resolved`, artwork PNG, and equipment-icon caches.
- **Allocator and thread-pool slack (`engine-heap`, `dashboard-engine`, `viewer-runtime`, `zstd`):** mimalloc v3 512 KiB medium pages holding `> 10 KiB` buffers, `20+` worker threads across redundant rayon pools, and `zstd::bulk` contexts leaking into Windows `GetProcessHeap()` instead of going through the global allocator.

## Architecture and decisions

### 1. Compact compressed closed series and bounded view caches

- `dataset::closed::ClosedChunk` stores up to `64` buckets per chunk in CSR + run-length form (`keys`, `offsets`, `runs`, `full_sums`, `extras`), delta-encoding `keys` and SoA-encoding `body` separately with zstd level 1 (`windowLog <= 17`) routed through `engine_allocation::zstd`.
- `DECOMPRESSED_CACHE` is bounded to `16` chunks / `8 MiB` LRU. `keys_in_range` decodes only the tiny delta-encoded key list without decoding or caching the chunk body.
- `views::series::Kept` deletes `Kept::present` and bounds `Kept::lines` to `128` LRU entries with chunk-major `Closed::prime_keys` so multi-line charts avoid chunk thrashing.
- `dashboard-live` bounds window stocks (`WINDOWS_KEPT = 64`, `WINDOWS_BYTES_CAP = 24 MiB`), spans (`64`), logs (`64`), followed states (`FOLLOWED_BYTES = 10 MiB`), and formed tables (`FORMED_KEPT = 64`, `FORMED_BYTES = 8 MiB`). Switching shifts calls `Stock::drop_active_state()`, and moving to a full-page map releases inactive caches on the live branch owners.
- Designed for `1,500` countries with no country caps: a `1,500`-country × `512`-bucket stress test verifies `< 1 MiB` total storage and exact key/sum recovery across every country.

### 2. Bounded recording reader and compact directory

- `recording::Limits::ASSIGNED` is `{ epoch_cache: 12 MiB, materialised: 6 MiB }`, per-lane `own_cap = cap.min(4 MiB)`, and `set_spare_cap(1 MiB)`.
- `recording::facts::FactSlice` streams `SESSION_FACTS` directly from the recording file or temp-backed `SpilledFact` without materialising full fact packs in RAM (`facts = 0` during idle, playback, map, and post-map).
- `recording_format::directory::EpochParts` stores the common single-part epoch inline (`Empty | One(EpochPart) | Many(Vec<EpochPart>)`), eliminating tens of thousands of tiny `Vec` allocations during `RunDir::decode`.
- `Reader::release_inactive_caches()` clears unkept lanes, trims the epoch/keys cache to `1 MiB`, releases deferred facts, and frees reader scratch buffers.
- `replay::campaign::recorded::Recorded` shares `controls: Arc<[ControlRecord]>` instead of cloning `~3.15 MiB`.

### 3. Flat content layers, split compressed localisation, and lazy definitions

- `content_reader_layers::ResolvedLayers` flattens `effective`, `folders`, and `inventory_paths` into contiguous byte pools (`EffectiveList`, `FolderMap`, `PathList`), retains only art paths in playback mode, clears `layer.files` after `finish()`, caps `Pack::kept` to `1` chunk (`2 MiB`) cleared when background jobs settle, and shrinks Windows `ReadDirectoryChangesW` buffers from `64 KiB` to `4 KiB`.
- `content_reader_layers::kept::CompressedTable` partitions entries into short (`<= 96 B`, 32-entry blocks) and long (`> 96 B`, 16-entry blocks) groups inside one contiguous zstd-6 pool, lazily decoding per block via `OnceLock` so short UI label lookups never decompress long event/focus descriptions. Exact sorted iteration order is preserved via a 2-way merge iterator.
- `content_reader_gfx::SpriteSet` stores declarations in a lossless compact representation (`Declared::Compact`) deduplicated by `Weak` reference across `recording-facts` and `app-content::art`.
- `content_reader_gui` exposes targeted window/button sprite readers so `country_flags` and `resources` do not build full GUI ASTs.
- `content_reader_politics::ideas::read_tags` reads only `common/idea_tags/` (`~5 KiB`), keeping full `ideas()`, `characters()`, and `names()` lazy in `recording-facts::Definitions`.
- `dataset::keyed::Resolved` is capped at `8,192` entries per dataset; `content_art::equipment_icon` caps `chosen` at `16,384`; `dashboard_text::artwork::Table` bounds in-RAM PNGs to `6 MiB` LRU with disk reload.

### 4. Allocator, zstd routing, and thread pools

- `engine-heap` keeps mimalloc v3 tuned for immediate OS decommit (`purge_delay = 0`, `arena_purge_mult = 1`, `purge_decommits = 1`, `page_commit_on_demand = 1`, `page_full_retain = 0`, `page_reclaim_on_free = 1`, `arena_eager_commit = 0`, `arena_reserve = 16 MiB`, `generic_collect = 1000`, `page_cross_thread_max_reclaim = 4`, `allow_thp = 0`, `minimal_purge_size = 64 KiB`).
- `pages::LARGE` is `8 KiB` (below mimalloc v3's `10 KiB` small-object threshold), so no allocation enters 512 KiB medium pages. The heap retains at most `2 MiB` of freed large blocks across all size classes.
- All zstd compression and decompression in `dataset::closed`, `content-reader-layers::kept`, and `content-reader-layers::content::facts` routes through `engine_allocation::zstd` so zstd contexts allocate from `pages` and decommit on drop rather than leaking into Windows `GetProcessHeap()`.
- `viewer_runtime::parallel::name_shared_pool()` gives the global rayon pool one thread fewer than the usable processors, 1 to 12; `dashboard-engine` keeps `page-update` isolated to `2..=4` threads (`usable_processors().saturating_sub(1).clamp(2, 4)`, preventing Frame 1 and playback work-stealing from the global rayon pool) and registers both `page-update` and `projector` pools in `dashboard_engine::broadcast_workers`.
- The global rayon pool runs only work that never waits for a lock. A thread that waits in that pool picks up any other queued job. A map layer picked up in the middle of a recording read waited for the row readers' lock, whose holder was waiting for that same read, and the map stood still for good after a seek. A step of the map side therefore runs its layers, and posts its row views beside them, on workers of its own (`step_workers` in `playhead_host.rs`), which take up no other job while they wait.
- `engine_allocation::collect()` uses non-forced `engine_heap::collect_gentle()` (`mi_collect(false)`) throttled to `250 ms` on worker threads, while `app-kit::Pool` trims idle workers via `recv_timeout` and `shell::frame::draw()` broadcasts `engine_heap::return_freed` at most once per second.

### 5. GPU backend, residency, and clean Map teardown

- On Windows, `shader-pipeline` selects Vulkan first with DX12 fallback (DX12 added `71–103 MB` Commit and `40–87 MB` GPU-dedicated memory across every non-map scenario).
- `shader_pipeline::artwork::share_device` shares the main `wgpu::Device` and `wgpu::Queue` instead of creating a second device. That shared handle lives until the process exits. A software driver executes submitted work on its own threads, and lavapipe compiles shader variants with LLVM there. On Linux, `exit()` runs the libraries' static destructors while those threads still run, so an exit with a frame in flight ran LLVM's destructors under that compile and ended the process with SIGSEGV. `Shell::shutdown` therefore waits for the queue to go idle, but on Windows it does not wait and elsewhere it waits at most 1 s. Windows' `ExitProcess` ends the other threads before any library unloads, so the race does not exist there, and on WARP a headless session can hold more than 10 s of queued frames, which an unbounded wait kept from exiting. One second covers the last frames of an ordinary exit; a longer queue still exits on time and keeps the old risk.
- `viewer-gpu` configures `wgpu::MemoryHints::Manual { suballocated_device_memory_block_size: 4 MiB..8 MiB }` and bounds texture/terrain/coastline upload batches to `4 MiB`.
- `viewer_runtime::device_shared::drop_device()` clears cached per-device map handles when the Map closes (fixing a `120 MB` VRAM leak where the old `wgpu::Device` stayed alive).
- A map that ends (its recording closed or changed, or a parked map no longer fits) is torn down: teardown retires pending uploads and per-device resources even if the first picture was interrupted. The shell creates a replacement device on the same wgpu instance on its background teardown thread and swaps it into service only if no map, shown or parked, holds a scene on the old one. Device IDs are unique within one instance. Sharing that instance lets outgoing and incoming art workers use device-keyed caches concurrently without a pipeline cache ID resolving against the wrong device. Dropping the old device releases its GPU allocations and the outstanding driver work.

### 6. NVIDIA Windows WDDM `0x404` Commit floor after Map close

On Windows with NVIDIA drivers (tested on both Vulkan `nvoglv64.dll` and DX12 `nvwgf2umx.dll`), allocating `DEVICE_LOCAL` VRAM for the Map causes WDDM to back driver allocations with `MEM_PRIVATE` `PAGE_WRITECOMBINE` (`0x404`) Commit pages. A standalone Vulkan test (`vkAllocateMemory(DEVICE_LOCAL)` → `vkFreeMemory` → `vkDestroyDevice` → `vkDestroyInstance` → `FreeLibrary(nvoglv64.dll)`) confirmed that once `256 MB` of `DEVICE_LOCAL` memory is allocated in-process, `260 MB` of `0x404` Commit remains permanently pinned until process exit even though `GPU_Ded` drops to `0` and physical Working Set drops back to baseline.

Because of this OS/driver behavior, in-process Commit after opening and closing the Map includes a driver-pinned `~200–300 MB` floor while `GPU_Ded` returns completely to `~60 MB` and `PrivWS` drops back near `300 MB`. Isolating the Map in a child process (`--map-worker`) would avoid the driver commit floor on exit, but would require cross-process texture sharing and reopening the recording and content stack—directly conflicting with the sibling `"Neon: map startup under 500 ms"` lane. We therefore keep the Map in-process and recycle the GPU device cleanly on close.

## Shared pieces and trade-offs with sibling Neon lanes

- **`Neon: map startup under 500 ms`:** Recycling `Gpu` on the shared `wgpu::Instance` off the UI thread on `MapEffect::Destroy` releases `~720 MB` VRAM and `~1.2 GB` Commit without stalling the leave-map transition, and cancels cleanly if the user reopens the Map before the background open completes. Warm re-opening the Map after a completed recycle rebuilds GPU resources on the fresh device (reusing disk/content caches and `scene-pipeline-cache.bin`). Shared files: `crates/viewer/src/embed.rs`, `crates/viewer-runtime/src/device_shared.rs`, `crates/viewer-gpu/src/gpu_contract.rs`, `crates/app-runtime/src/shell.rs`.
- **`Neon: cold start under 400 ms`:** Preserves ADR 1430's `PreparedGpu` ICD startup cache, concurrent `Shell::prepare`/`assemble`, `instance_for`/`share_instance`, and `scene-pipeline-cache.bin`; adding shared artwork device, `4–8 MiB` wgpu suballocation blocks, and skipping duplicate `Localisation` keeps Library memory at `~59 MiB` PrivWS / `~131 MiB` Commit while staying under the 400 ms cold-start budget. Shared files: `crates/shader-pipeline/src/gpu.rs`, `crates/app-runtime/src/entry.rs`, `crates/viewer-runtime/src/parallel.rs`, `crates/dashboard-base/src/catalogue.rs`.
- **`Neon: weak hardware`:** Keeping `page-update` isolated to `2..=4` threads (trimmed via `broadcast_workers`), capping the global rayon pool to `2..=4` threads, and keeping `WINDOWS_BYTES_CAP = 24 MiB` / `pages::LARGE = 8 KiB` preserves cold-start, playback, and scrub performance while scaling smoothly to 40+ concurrent widgets well inside the `< 1 GB` Private WS budget. Shared files: `crates/dashboard-engine/src/page.rs`, `crates/dashboard-live/src/live.rs`, `crates/views/src/series.rs`, `crates/engine-heap/src/lib.rs`.

## Memory benchmark

Run `python tools/dev.py memory-bench --recording Spain [--exe PATH] [--game DIR] [--user DIR]` to check a release binary against the budgets below (GPU-dedicated memory and `map_open` are reported separately):

```toml
[memory-benchmark]
library_private_ws_mib = 100
library_commit_mib = 180
analytics_idle_private_ws_mib = 220
analytics_idle_commit_mib = 300
analytics_play_private_ws_mib = 300
analytics_play_commit_mib = 350
after_map_private_ws_mib = 360
```

[Closed series](../../crates/dataset/src/closed.rs) · [Compressed table](../../crates/content-reader-layers/src/kept.rs) · [Heap](../../crates/engine-heap/src/lib.rs) · [Pages](../../crates/engine-heap/src/pages.rs) · [Dashboard live](../../crates/dashboard-live/src/live.rs) · [GPU contract](../../crates/viewer-gpu/src/gpu_contract.rs) · [Shell frame](../../crates/app-runtime/src/shell/frame.rs) · [Memory bench](../../tools/local/memory_bench.py)
