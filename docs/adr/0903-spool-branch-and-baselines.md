# 0903. Spool branches and frame baselines

How the recorder spool tracks branches, clocks and queued writes, and when the frame baseline of each table commits after a write.

## Distinguish observed clocks, queued writes and durable history

Start a branch on a load, native world invalidation or clock discontinuity. A load signal wins even if known gaps cover the skipped range. A consecutive observed hour can still be a load. A failed load-signal read leaves the last known signal in force, with the failure recorded separately. Widen before comparing adjacent clocks so wrap at the signed boundary is a discontinuity. Known gaps describe exact missing ranges. The first command clock can precede the first frame at the same hour.

Record `loaded_hour` only from the first callback after a witnessed load. Losing that callback leaves the loaded clock unknown. `first_hour` identifies the first actually observed clock, and a recovered tail can seed the last observation without pretending the missing callbacks ran. A process creates one session identity. Resuming attaches to the same identity and still checks later observations for discontinuity. Recovery seeds parentage only from fully decoded and retained hours, preserving the exact gaps.

Observe once per callback and reuse the observation when storage retries. Perform fallible validation before mutating the tracker. Copy the returned gap notes into the stream. Admission can count an already queued hour as parentage evidence because cancelling that write also cancels every later queued branch start that relied on it. Acknowledgement adds a successfully written hour to the tracker's recorded history. Observing a clock alone gives no parentage evidence. A lost hour never fills a gap just because both endpoints were observed.

The replay frame crate owns the envelope shared by spool records and replay blocks. Filesystem I/O stays in the replay crate. The header keeps its magic, format, payload length and CRC in little-endian order. The decoder shares the same allocation bound for both kinds of record.

[Branch tracker](../../crates/replay-frame/src/branches.rs) · [Spool record envelope](../../crates/replay-frame/src/envelope.rs)

## Commit recording frame baselines after the write

Each table has its own baseline. The encoder stages baseline changes while it prepares a frame and publishes them only after the spool write succeeds. A refused or truncated acquisition invalidates that table's complete baseline. A truncated walk can supply observed rows while its absent keys remain unknown. A gap in the spool stream leaves the next delta tied to the last successfully written baseline on the branch. The advance for the clock always validates against the enclosing hour.

The encoder accepts producer-certified inputs when the encoder, branch, previous hour and destination agree with its held baseline. An identical shared allocation can reuse the row validation, with the enclosing-hour checks still in force. A compared input requires a complete acquisition and exact equality for its omitted rows, with stable keys and positions. Use a complete input when that comparison sees a change in membership. An owner slice replaces every row of the supplied owners and applies only to a complete shared baseline. A keyframe requires complete state and retains continuity only where the branch and predecessor justify it.

Round owned row values to their display steps before committing the encoder baseline. This makes the committed value equal to what the reader rebuilds. Segments emitted by helper threads must produce the same bytes as serial encoding. The commit retires old baselines and unused input to the caller for deferred destruction. A slice that changes row counts reserves storage before each affected baseline moves, and slice updates run before the other tables. A non-clock row validation error can become an unavailable table with its reason. Frame, baseline, allocation and I/O failures remain errors.

Readers distinguish omission by capture mode, tables delegated to native capture, partial evidence, and recorded layouts they must withhold. Keep the bytes consumed under the source format even when a table is discarded. Append-only historical fields use the source mask width and ordered prefix. Unretained updates still have their fields and keys validated, with the decoded row storage discarded as soon as possible.

Immutable recorded update cells can be shared between readers while reconstruction baselines remain private to each decoder. Keep the cells of retained tables only. An owning frame moves uniquely held cells and copies shared ones. A decoder revalidates the portion a delta can change. A keyframe starts an independent reconstruction and a fresh change span even when it shares allocations with another view.

Record acquisition separately from timing. A nonzero sentinel denotes a read whose individual duration is unknown. The published recording retains this read evidence, the callback total, pool bytes and dropped frames. Spools keep individual durations in nanoseconds. A carried snapshot is only evidence of a read when a source hour marks one.

[Frame types](../../crates/replay-frame/src/frame.rs) · [Encoder](../../crates/replay-frame/src/frame/encoder.rs) · [Decoder](../../crates/replay-frame/src/frame/decoder.rs) · [Wire codec](../../crates/replay-frame/src/frame/wire.rs)
