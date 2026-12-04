# 0106. History requests and continuity

Refresh and close requests to the history file, withholding of tables that meet a withheld game site, and the continuity and loss intervals tracked at the spool's durable boundary.

## Fence history handoff and preserve named table withholding

The history worker handles request I/O. It hands close and release commands to the spool only after every capture sequence through the request’s fence has released ownership. Waiting uses nonblocking mailbox access on the spool. A busy mailbox defers transfer of the refresh-failure flag so status can report it later. The history worker runs optional refresh requests with the spool status allocation phase even though refresh polling moved off that thread. Tests exercise the warning, request-removal boundary, and finalization through the session’s last journal frame.

`recorder refresh` uses its own request and acknowledgement filenames per token. Accept a request once even if acknowledgement or removal fails. The requester may withdraw it after acknowledgement and before removal. Refresh covers every scheduled table, including daily, static, and sliced ones, for the first update that returns after acceptance. Capture reads that hour on the next hourly entry. This preserves observation continuity and leaves recovery’s `force_next` separate. The history worker handles the request files without holding the spool or sending anything to the game. For history close requests, a newer token supersedes an earlier close even if the earlier operation completed without acknowledgement.

The recorder supplies scripted map demand before attachment. The collector keeps the demand fixed for the session. If a table encounters a withheld game site, subsequent frames report the withheld site by name instead of carrying rows taken without it.

[History mailbox](../../crates/collector-runtime/src/runtime/history_requests.rs) · [Scripted map demand](../../crates/collector-states/src/scripted_maps.rs) · [Table withholding](../../crates/collector-spool/src/site_withholding.rs)

## Track continuity at the spool’s durable boundary

Each attach uses its own spool root. Opening a previous unfinalized root would hide its history from branch tracking and risk reassigning a branch ID. The replay’s campaign spelling, including case, also names its spool directory. Native invalidation can signal a transition without changing the stored clock operands, so branch admission checks the invalidation witness separately. A load starts at the loaded hour when the first hourly update after the load returns. Detach cannot supply a sample for an unreturned update.

On a reattach that continues a recorded branch, the first observation ends an interval in which event completeness was lost. Record that interval from the last read before detachment to the first observed hour after reattachment. A new branch begins its own interval. If the first observation’s context has been written but its frame fails, the loss still ends at that observation and the unwritten frame remains a gap. Keep the loss once across retries. An invalid campaign identity cannot succeed through another open, so preflight lets consumption count it once as unattributed loss.

Preparation may do file I/O, but it leaves the caller’s capture and loss acknowledgments untouched. After successful preflight, consume the loss witnesses and the frame once. Detach runs the same preflight before consuming its last losses. Rotate a segment only at an already encoded keyframe so segment packing does not reset the encoder. Queued work may use its admitted baseline only once admission succeeds. A failed write cancels the queued suffix, and a later branch start can change parent when an earlier queued hour is lost. Codec failures close partially published contexts as well. Complete bytes that survived a failed flush can still be recovered, once.

A halted native capture makes later hours gaps naming that reason, with no repeated full-refresh request. Recoverable write failures can request a refresh. A failed static or staggered read should not wait for its next ordinary slot, while permanent refusals are applied after the retry decision. Preserve the original failure when detach or sync also fails. A failed or racing background sizing hint is counted without promoting it to a session warning because it loses no captured data.

The collector leases the history file while recording. For a checkpoint it lets the recorder append the closed journal segments, then retakes the file. A session close must refer to the load the collector is on, and a segment becomes settled only when no writer can append to it. Wait for work already queued to reach the journals before exposing their contents to a reader. History requests carry a correlation token and return a token-matched acknowledgment or a named refusal. A context that failed to close is returned to the capture side once.

[Spool processing and history handoff](../../crates/collector-spool/src/spooling.rs) · [Write-behind recovery tests](../../crates/collector-spool/src/spooling/write_behind_tests.rs)
