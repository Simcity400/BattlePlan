# 0106. Spool encoder baselines

How the spool compares, encodes and writes hourly tables against the encoder's baseline, with its conversion helpers and the status handoff after each write.

## Reuse the encoder’s baselines without changing spool bytes

The spool compares only complete hourly tables with a baseline for the exact branch and hour. A keyframe, restart, gap, mistyped table, or missing baseline leaves validation and encoding to the ordinary path. Clock and MapEvents are excluded because their rows describe the enclosing hour. Other cadences keep their existing carried or sliced inputs. The comparison order prioritizes expensive tables so helper work finishes sooner.

Daily slot-12 training progress uses the ordinary carried path according to the recorded cadence decision. [Cadence audit](0902-hourly-cadence-audit.md)

An equal table retains the baseline. A sparse change can release unchanged owned rows early only when membership and key positions match and the baseline permits row updates. Membership changes, unavailable storage, and refused row updates keep the complete input. Dense changes keep the full path for 24 hours because replacing most rows costs more than normal encoding. The compared forms carry the encoder’s baseline token, and the encoder verifies it again. Equality in encoded fields produces the same spool bytes even if cached rows differ in fields the codec never writes. Temporary comparison slots use an allocation-free empty reason and are restored before encoding.

The spool and its persistent helpers encode large table segments against shared baselines and assemble them in table order. Segmentation adds an allocation and byte copy, so small tables encode in place. If one segment fails, in-place encoding reports its error. Synthetic campaigns lower the threshold to exercise the same assembly path with small inputs.

File writes have a separate ordered owner and keep capture and encoder storage on the spool side. Pending receipts may occupy up to half the admission budget so writes can complete and release those receipts. Idle sync failures create a completion without a frame. Allocation-failure tests can hand the writer one turn at a time to keep allocator call order reproducible.

[Comparison](../../crates/collector-spool/src/spool_compare.rs) · [Segmentation](../../crates/collector-spool/src/spool_segments.rs) · [File writer](../../crates/collector-spool/src/spool_writer.rs)

## Hand status off and finish writes against one encoder baseline

Decode publication, roster changes, and a stop request wake the spool. The spool prepares live clocks only between game ticks. The loader owns and joins the status writer. The spool hands over status and content snapshots without waiting on status I/O. A status snapshot borrows `Shared` only while the loader retains it and joins the spool.

Early callbacks without a readable attributable clock accumulate until the recorder can write them beside the corresponding session identity. While campaign setup retries, retain its frame and earlier witnesses. A refusal tied to immutable identity or history cannot recover by retrying. End the spool so the loader requests restoration and publishes the precise failure.

Conversion owns all inputs needed by encoding and diagnostics. Return the capture storage before potentially slow output when ownership allows it. If retry publication still needs the frame, retain it until that publication completes. A conversion failure before a write has a known unpublished batch. An interrupted write instead needs the spool’s uncertain-write handling. Complete prepared writes before starting the next frame or flush so comparison tokens still name the current encoder baseline. Bound the time spent consuming ready frames so a sustained backlog cannot starve sizing, flushing or status.

For a status-file replacement on Windows, prefer POSIX rename semantics so a reader with delete sharing may retain the old file while the new name takes effect. Use classic replacement when the status volume does not support POSIX rename. A classic replacement may be refused while a reader holds the old file. Keep the unsupported result for the attachment to avoid repeated probes.

The replacement regression uses canonical extended-length paths and checks both delete-sharing modes, including bounded retry when a reader denies deletion. Construct the temporary directory guard before opening readers so assertion failures clean up the test files. Status-snapshot tests change the source between measurement and serialization to confirm they use one owned observation.

[Spool runtime and status replacement](../../crates/collector-runtime/src/runtime.rs)

## Join borrowed spool work before returning or unwinding

Persistent conversion helpers start before hook publication and park between hours. The spool uses eligible CPUs beyond its own, up to the number of available packs, and limits parallel comparison and encoding to two helpers. Frame priority manages promotion without EcoQoS or CPU-set confinement. Callers fix output positions so work produces the same result as serial processing.

`SpoolHelper::join` sends a borrowed `Sync` job into a helper with the borrow erased and runs its own share locally. The helper can dereference the pointer only while it owns the running job. The caller waits through publication and completion, including when its own share unwinds. The `Finish` guard performs the wait on unwind, and the normal path propagates a helper panic only after the helper releases the job. A helper that has ended can no longer hold the pointer. Nested joins propagate the same lifetime rule to every helper involved.

[Helper implementation](../../crates/collector-workers/src/spool_helper.rs)
