# 0008. Capture frames and decode handoff

The collector's capture frame pool and its ready and decode queues, the FIFO handoff to the decode worker, and the recycled payload pools that feed it.

## Give each captured hour stable frame ownership

The callback takes the newest free frame so it tends to reuse warm storage. If none is free, it grows the pool while the spool is making progress. The frame builder prepares the next frame and a spare off the game thread. A stalled spool stops growth and an hour without a free frame is recorded as lost. On recovery, the pool frees excess frames with a one-frame gap between the grow and shrink thresholds to avoid alternating between the two as the spool catches up.

Frame slots live in doubling segments and keep their index for the life of the pool. The callback and frame builder can both publish a segment. The losing allocation was never published and can be dropped after the comparison. An installed segment remains mapped until the pool drops. Its decode and ready queues link slot indices through separate links held by the slots themselves. Producers append without allocating or waiting for a consumer, while consumers serialize on the queue tail. A consumer can see an empty result while the newest append is still linking.

A slot may move from vacant to held before a frame is installed. Publishing it free changes its state before incrementing the free count. Taking a slot first reserves the count, then claims the slot with a state compare-and-swap. A return can either acquire a new age stamp or preserve the old one when it restores a lease. Only the holder may fill the decode job, publish the frame's byte gauge, or relinquish the frame. Reusing a slot advances its generation. The pool converts installed frames back to their boxes while the holder gives them up, or on teardown after callback quiescence and the spool join.

The single capture assigns a sequence before acquiring rows. It publishes that sequence into a held slot and advances the published sequence when the capture exits. A captured fence waits for every capture through its sequence to finish acquisition and, if it published a frame, return that frame from downstream. Recycling clears the slot sequence. Captures that start after the fence and captures that exit without a frame cannot hold it open.

Sizing, the frame builder, and the spool change allocation capacities under one lock on collector-owned threads. On guard drop the writer chooses the inactive slot, waits for its readers to leave, copies the capacities, and publishes the slot. A callback reads without the writer lock. It pins the current index, validates the index again, copies only the pinned current slot, and unpins it after copying. Those steps keep readers away from concurrent writes to the inactive slot and allow a retry only after publication changed the observed index.

The status gauge reports installed, free, and in-flight frames and memory. Slot allocation bytes include embedded decode jobs, and the frame byte gauge is the latest measured size. Timing and count fields distinguish callback growth, prepared frames, and loss during stalls.

[Capacity publication](../../crates/collector-capture/src/frame_capacities.rs) · [Frame fence](../../crates/collector-workers/src/frame_fence.rs) · [Frame pool](../../crates/collector-capture/src/frame_pool.rs)

## Preserve capture order with one FIFO decode handoff

The game thread fills a decode job in its frame slot so it does not move the job through its stack. Every frame goes through the same FIFO, including frames with no refresh payload. The frame-linked queue waits for no capacity and lets a backlog use more frames. This keeps handoff order independent of decode time or the frame's diagnostic sequence label. The consumer owns the slot from the pop through the ready handoff and leaves no frame reference or context lease live at publication. A dropped unpublished reservation clears its slot field by field.

Each staged payload freezes per-table activity and owns its copied bytes. Decode must honor that activity even when the envelope would request a different cadence or a forced refresh. A refresh flag names a promised payload. An undeclared payload can mean acquisition already installed typed results. A declared missing payload, a decode panic, or a refused raw-log index has an explicit table-specific failure. Typed fallbacks are decided during acquisition. Accepted decode has no retry of live memory. A refused contained allocation costs only its family's tables. Optional failures leave inactive tables and other owned results alone.

The cadence table is authoritative. A family enters staging if any of its rows are due. Shared paths still account acquisition time once, charging the groups slot for army upgrades, land theatres and orders groups for their shared roots, deployment conveyors and licences for their walks, building construction and occupation settings for theirs, and the hub, definitions, fuel and weather regions slots for their shared inputs. The bases, registrations and aces share one acquisition log across the air and fog packs. The per-frame table timings measure the copies only. Decode has separate calibration measurements and charges the whole grown frame before handing it to the spool.

The worker drains retired staging payloads after taking each frame and before publishing it. The callback has then retired that frame's rejected payloads, and no reuse of the frame can add a new retirement to that drain. An incomplete frame returns its held-store loans before publication so subsequent capture cannot reuse partial results. The presentation loan has no raw decode dependency and returns before unrelated work can stall it.

Retirement transfers storage on the game thread and wakes an idle worker even when no frame was enqueued. A contended queue or refused growth releases that payload locally rather than making the callback wait. The worker prepares space for every in-flight frame, grows and clears retired payloads, and keeps one per held frame beyond the steady pool. As the backlog clears, retention returns to the steady size. A staging miss can borrow an empty payload and size it on the worker. A whole-frame allocation refusal follows the existing loss path. Backlog memory must account for retained arenas as well as typed frame storage.

The loader prepares queues and pools before callbacks can reach them, maintains the worker watchdog and releases ownership only after quiescence. Failed detach retains anything reachable from a callback. A competing unpublished initializer may drop only its own allocation. Normal detach stops and joins decode, then the loader drains any remaining jobs synchronously with a fresh memo while the spool still consumes ready frames. The worker or that quiescent loader is the only retirement consumer. Detach drains decode before the spool so queued hours keep their order.

[Decode and payload handoff](../../crates/collector-capture/src/decode.rs) · [Handoff and retirement regressions](../../crates/collector-capture/src/decode/tests.rs) · [Authoritative table cadence](../../crates/replay-data/src/cadence.rs)

## Recycle capture payloads off the game thread

The hourly callback takes a ready payload from its family's pool with a try-lock. If the lock is held or the pool is empty, it takes a vacant job and grows what it actually reads. Vacant payloads allocate nothing while a worker owns the ready buffers. Retiring a job queues it for the decode worker, which clears it, grows it from observed demand when necessary, and returns it to the pool. The callback can continue without blocking on worker pool maintenance.

The steady pool size is a retention target. Backlogged frame slots add capacity to that target so a worker can keep up when the backlog drains. Once the backlog clears the worker discards excess payloads. It also keeps sealed source/control plans that decoded successfully, because production decode leaves the captured bytes intact.

The sizing thread presizes idle payloads for map dimension and registry changes. New dimensions must reach idle jobs before the first hourly copy on the new branch. The game thread can still fall back to a vacant job if sizing holds the pool. New modifier hints also update jobs prepared before the campaign loaded. For `keep()`, the loader publishes `SHARED` before it starts the decode worker and clears it after joining that worker. This makes the lookup valid for the worker's lifetime.

[Decode pools](../../crates/collector-capture/src/decode/pools.rs) · [Capture frame pool](../../crates/collector-capture/src/frame_pool.rs)
