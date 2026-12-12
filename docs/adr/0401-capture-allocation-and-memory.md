# 0401. Capture allocation and memory

Checked allocation in the capture, memory attribution for measurement builds, and large-block heap routing.

## Report allocation refusal at the owning capture boundary

The collector and spool writer use checked reservation rather than the process-aborting heap paths. Allocation-free hooks admit or report checked growth. Operating-system memory, resource and commit-quota exhaustion count as allocation refusal. Capture normally becomes terminal on a refusal. Advisory sizing is optional and never stops capture. A contained operation reports failure to its owner while advisory work nested inside it remains advisory. A writer can finish a payload handed to it before capture became terminal, but a new refusal still fails that write. The process-global hook tests isolate that state in a separate process.

There is an empty-vector fallback for checked construction behind the pre-install and publication guards. Advisory constructors can abandon optional storage. A contained caller discards the result on refusal. The resulting empty vector carries no usable capacity guarantee and must not be grown in place of the refused allocation. Batch reservation follows sequential vector growth to keep capacity-based capture metrics comparable. Exact boxed-slice conversion avoids an infallible shrinking reallocation.

Worker calls return freed pages between tasks, limited to one collection per interval and thread. Otherwise their allocator can wait until a future allocation in the same segment to return pages. A shared value uses one checked allocation and supports strong owners without weak references because stable `Arc::new` cannot return a refusal. Allocation failure drops the value. The owner count follows the usual reference-count bounds, and only exclusive ownership grants mutable access.

`collect`, `oom` and `allocation_attempt` only cast raw function pointers stored by their typed setters. `boxed` allocates a writable block for `T` or uses an aligned dangling pointer for zero-sized `T`, moves the value into it once and gives its layout-matched ownership to `Box`. `boxed_slice` transfers elements once and removes the old vector's element ownership. `SharedBox` only crosses threads with `T: Send + Sync`. Each owner keeps its allocation live and exposes only shared access until `get_mut` proves uniqueness. The last owner's release/acquire synchronization leads to one drop of the original box.

Compression and decompression contexts use the same global allocator, with checked growth attributed to the context holder. The compression window can cap the match-table shape based on the requested window alone, even when a dictionary prefix is supplied. Prefixed frames require the original prefix at decode. Unknown and erroneous advertised content sizes are excluded, and a frame-size read reports the stored length of the first complete frame. Decoding into uninitialized storage relies on zstd reporting exactly the prefix it wrote.

`Holder::memory` supplies a static holder to the zstd allocation callback. `allocate` and `free` agree on the aligned header that carries the allocation size, and allocation failure returns a null pointer to zstd. `Error` reads a static terminated name or a numeric code without passing a borrow to native code. Frame-size and content-size helpers pass only the supplied input extent. A context may move to another thread but is used by one owner at a time. One-shot methods pass live buffers and expose only the output zstd reports writing. `compress_append_prefixed` completes the prefixed frame before the call returns. `decompress_append_prefixed` clears the native prefix reference even on failure. `stream` commits only the bytes zstd advanced past in the reserved destination.

The spill scope travels to worker threads with their other task context. A family emit gets its own retained state while using the shared spill folder. The first request constructs a value, and a later request of another type receives none.

[Checked allocation](../../crates/engine-allocation/src/lib.rs) · [Shared ownership](../../crates/engine-allocation/src/shared_box.rs) · [zstd allocation](../../crates/engine-allocation/src/zstd.rs) · [Spill scope](../../crates/engine-allocation/src/spill.rs)

## Attribute memory to originating work across threads

The measurement build tags allocations with the thread's current owner and kind, then charges deallocation to the original label even on another thread. Task handoff carries the same label. An explicit owner represents a family, and unattributed work and process-wide setup remain separate. Overflowed owner names contribute to the other bucket. The feature is reserved for measurement because the allocator wrapper and its counters add their own work. Allocation denial can be enabled independently for targeted tests.

Each phase records the per-label peaks, total tracked peak, the nearest per-label reading and OS memory counters. An allocation still held at the reading is tagged with the epoch it precedes. When the family's emit frees it afterward, that amount identifies projected output that was still in flight at the peak. Process-lifetime memory peaks cannot restart for each phase, so a sampler tracks the current working set and commit independently. The recorded hour is the most recent hour named at the peak reading. The wrapped allocator can report its own effective committed bytes and size classes through callbacks that allocate nothing.

The tracking header records label and epoch, keeping the block layout aligned. Attribution overhead and allocator rounding have separate categories. Size-class increases caused by the header are measured separately from the header's own bytes. The thread's counts are batched by moved bytes and label count. Sampling pauses shared counting while holding every listed slot so the allocator call and its count cannot straddle a snapshot. A slot enters the list only outside the allocator and remains alive for reuse after its thread ends. A thread without a slot uses the shared gate. Snapshot allocation occurs before stopping counting, and measurement callbacks cannot allocate while the gate and slots are held.

Owner names use a per-thread cache so entering an already named label avoids the registry lock. zstd working memory has its own context owner so it does not disappear into the native library's default heap. In a regular build the attribution calls are no-ops.

`Slot::with` and `Stilled::drain` access a slot's `UnsafeCell` only with that slot's `busy` lock held. `Local::guard` initializes a slot's link before publication and claims it exclusively. The published slots remain allocated so `slots`, `Guard::drop` and `counted` can dereference them through the list and thread-local pointer. The label type's scope cannot move to another thread. `rounded` and the committed-byte sampler load function pointers stored by `measure_sizes` and `measure_allocator` respectively, with matching signatures. The OS sampler passes the current process pseudo-handle and an owned writable block of the requested size.

The `tagged` helper writes the counting allocator's header in the prefix created by the widened allocator layout. Allocation supplies enough aligned prefix space before the requested bytes, and `tag` is only valid for a pointer handed out by this wrapper. The header remains readable when freeing or reallocating that block.

[Memory attribution](../../crates/engine-allocation/src/labels.rs) · [Context ownership](../../crates/engine-allocation/src/zstd.rs)

## Route large heap blocks directly to Windows pages

Layout alone selects the backend so a block always returns through the allocator that supplied it. Normal requests use mimalloc. Large requests within the system's reservation-alignment limit reserve address space through Windows and commit only the pages they need. This avoids mimalloc's larger size classes and slice rounding. The reservation can grow in place. Shrinking decommits the trailing pages, and growth proceeds only within an uncommitted region of the same reservation.

Large freed blocks hold their own list headers while waiting for reuse. Each size class covers an octave, and a higher class can serve any request from a lower one. A same-class request chooses the smallest fitting block. Higher classes supply the oldest block from the first available class. The summary bits let allocation skip empty classes without locking, and a rotating sweep lets an untouched class release expired blocks. Contention falls back to fresh pages or immediate release. Unlinked chains are released after the class lock has been dropped.

The short retention window balances reuse against committed memory. Immediate release and recommit added about a tenth to the CPU time of a 13-year preparation benchmark, while a longer window saved little more and kept gigabytes committed. Small-block pages commit on demand. The application sets allocator options before worker threads run and has workers collect between tasks, since a worker can free pages and remain idle long enough to miss allocation-driven purging. Dropping the preparation guard also collects.

Reallocation keeps a small block only when its usable size can serve the new request without excessive slack. The thread that first calls into mimalloc may be reallocating a block allocated on another thread. The bundled v3 allocator's realloc path can dereference an uninitialized thread heap, so the wrapper checks usable size or allocates, copies and frees. The regression test keeps the process global allocator as the system allocator to preserve that first-call condition. Large-block pooling tests inject the time so expiry assertions need no wait.

Heap diagnostics read the pinned mimalloc option and statistics layout. A statistics layout the allocator rejects yields an unavailable result instead of a memory count, and the snapshot uses stack storage so it can be taken inside the allocator. The large-block counters distinguish overlapping calls from callers that actually found a held class lock.

### Unsafe operation invariants

`Heap` routes deallocation with the same layout rule as allocation. During `Heap::realloc`, the allocator contract supplies the valid requested size and the original alignment. `return_freed_memory_promptly` sets purge options before concurrent access. The `retention` queries require no allocation pointer. `committed` passes a buffer whose first words identify its size and version, which mimalloc checks before writing statistics.

`Kept::push` writes a header only to a freed reservation's committed, aligned base with room for that header. `Kept::{expire, take, take_oldest}` dereference only bases whose headers were written by `push`. The owning class lock protects unlinking. `release_chain` reads headers before releasing their bases after unlinking. `release` receives the base of a reservation created by `alloc_at`.

`alloc_at` can decommit only the trailing committed pages of a reused reservation. A fresh allocation first reserves the address range and then commits its front pages, which start zeroed. `resize` decommits only committed pages in the block's own reservation. Its zeroed `MEMORY_BASIC_INFORMATION` is valid for `VirtualQuery`, and growth commits the uncommitted tail only after verifying that Windows reports the same allocation base and sufficient space.

In `large_blocks_are_their_own_pages_reused_by_size_and_given_back`, the sequential cases free each reservation once with the same injected time so it remains eligible for reuse. The threaded cases read initialized bytes only after successful allocation, write only their own live block, and free it once after verification. The live-address set asserts that separate threads never receive the same live base.

[Heap routing](../../crates/engine-heap/src/lib.rs) · [Large blocks](../../crates/engine-heap/src/pages.rs) · [First-realloc regression](../../crates/engine-heap/tests/first_realloc.rs)
