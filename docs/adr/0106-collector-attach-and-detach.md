# 0106. Collector attachment and detach

How the collector attaches to one game process, admits acquisition only after every hook family has reported, and proves quiescence before it unloads. Hook patching itself is in [0203-hook-publication.md](0203-hook-publication-and-taps.md#keep-hook-publication-and-restoration-within-one-suspension-owner).

## One collector per game process
The process-start identity tells game instances apart even when Windows reuses a process ID. Each game process admits one collector through a named mutex, taken before any game read or hook installation. A refused detach keeps the mutex while it retains the published shared state: its live relays still belong to that attachment, so no other collector may take over.

The recorder creates the session folder, names the lifecycle events and supplies immutable demand up front. Absent map event choices admit every family. Campaigns on the history exclusion list omit their previous recording history. Collector and recorder hold the same exclusive output reservation through capture and finalization, including for campaigns with no replay yet. The collector unlocks before signalling completion, because the recorder may finalize as soon as it sees that event. Lifecycle events may be signalled, reset or waited on from any thread; only their owner closes the handle, on drop.

[Attachment and admission](../../crates/collector-runtime/src/runtime.rs)

## Verify sites before reading or hooking
The runtime prepares immutable metadata before publishing hooks and resolves game sites through the located image; the executable stays mapped for the process lifetime. An unknown build warns, then verifies or withholds each part by name. On the reference build every resolved site must match its expected position. Essential families must verify before the remaining game reads and hooks proceed. A nonessential family that fails its sentinel stays uninstalled and its tables use the normal unobserved read path.

## Prepare workers before publishing hooks
Prepare the worker-panic guard and early-exit diagnostics before spawning workers. A request for an unavailable diagnostic sampler fails at attachment. Hook timing starts before installation; the sampler starts paused so it stays out of the publication suspension, and its failure takes the common unwind path. The runtime joins the sampler before restoring hooks or joining the workers it samples. Conversion helpers, sizing and the frame builder take part in worker quiescence even though the spool owns their handles. Missing workers degrade instead of failing: no helper means serial spool work, no sizing worker moves sizing to the spool, no builder leaves frame construction to the capture that needs one, and no off-thread capture worker means captures hold the game.

Sizing starts from the live country registry and weather demand. The registry may be empty at the menu, so sizing grows again after load. Weather capacity includes edges retained from a native rebuild before attachment. Occupation watches are prepared off-thread from state demand so the first capture can certify its initial hover rows.

## Open admission only after every family reports
Plain hook families publish under one shared suspension. Taps with unwind retention, split or multi-step publications, the hourly hook and world lifetime publish separately. A collect error limits the batch to its eligible prefix. Report every result in chain order, including rollback failures, and run each family's own validation and bookkeeping. The hourly entry is ordered last; because it can run before the reports settle, admission stays closed until every family has reported. Open admission before enabling off-thread capture. Status names the family that failed or was busy at the installation deadline; that reason is built once on the runtime thread and kept until unload.

## Keep observation until quiescence is proven
Keep observation installed until the hourly entry is restored and every admitted acquisition finishes. Restore independent families even if another refuses. An ended hour waiting to be captured may drain at the next command batch's return, also while paused; if the wait expires, the loss is preserved in the recording. After admission closes, an acquisition counted before the close stays active until its lease drops; sequentially consistent ordering excludes later entries. Stop the capture thread after all acquisition leases finish. Windows reuses thread IDs, so exited capture and sampler threads are removed from the quiescence exclusions.

Each restore round visits every unfinished family. Shared restoration uses one thread census and suspension for its participants, keeps per-family results, and runs the other families' separate paths. Prepared restoration visits each family's next publication. World invalidation stays installed until older native invocations can no longer reach post-readers; recheck that after restoring other families in the same round, because those attempts may consume the deadline. A world family that became ready still gets its first attempt. A successful publication advances the round with no idle delay; a prepared attempt counts toward repeated restoration failure.

Stop the sampler before any restoration suspension. Thread snapshot and open may allocate beforehand; during suspension use only scalar counts and instruction pointers and drop no owners. A mutation can still be inside its native original outside collector code, so suspended and unsuspended checks share one flight predicate. Resume every owned suspension, or prove its thread exited, before reporting any resume failure; a reported failure prevents releasing the retained roots. Shared-suspension timing belongs to the family whose checks and writes produced it.

## Retain what a live relay can reach
Stopping acquisition and joining readers does not prove callbacks and relays are safe to unload. If a patch cannot be restored or the final quiet check fails, teardown retains every object a live relay can reference; its published pointer prevents unload and keeps the first terminal fault beside the new stop diagnostic. A callback that escaped its runner guard can leave a running marker after worker shutdown and also refuses release. On successful restoration, join spool and status readers before releasing the final hook state.

Detach drains decode first, in FIFO hour order; decoded frames go to the spool's ready queue, and undrainable work takes the loss path. Only after producers stop may the spool consume the final loss batch. The recorder reports the changing queue length as drain progress. When collector threads remain or quiescence cannot be proved, report safe retention through `collector.resident.txt` and keep the image resident rather than unload memory a thread may still execute. Production refusals and regression cases share one detach refusal boundary.

The restoration test treats a pending cache flush as incomplete and checks later independent cases are still visited. The publication guard test uses capacity overflow to exercise refusal classification without allocator hooks or a huge allocation. Stage tests use an absent temporary directory so no capture files land in the checkout.

[Restoration and drain](../../crates/collector-runtime/src/runtime.rs)
