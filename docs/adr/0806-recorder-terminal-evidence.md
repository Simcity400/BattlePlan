# 0806. Recorder terminal evidence

Terminal evidence published when a capture stops, and the history a passive finalization may recover from it.

## Publish terminal evidence independently of collector unload

Readiness and detachment waits follow collector status and step progress. A stalled step has its own deadline, and progressing waits have a total cap. One hook publication can be silent while the game threads are suspended, so the inactivity deadline allows for observed slow publications. Finalization monitors inactivity rather than imposing a duration limit on useful work. Advisory step and progress files can fail without blocking finalization or hiding in-process counters. Status is read more frequently for tray admission and progress than for command-line messages.

`thread_cpu` reads CPU time through the calling thread's pseudo-handle. `GetThreadTimes` writes into four distinct, owned `FILETIME` values. Each is plain data with a valid zero representation.

Collector completion follows joined spool and status writers and release of the output lock. It proves the spool is final independently of collector unload, whose delay or retained-thread reason is reported separately. A complete terminal witness is authoritative even while the collector is loaded. A concurrent partial write is not evidence until its checksum validates. Recovery validates the whole witness after the spool is final. Standalone detach checks that same terminal result before printing success, including when the controlling recorder exits near completion. An explicit Discard of a failed capture preserves diagnostics and drops the hours it is safe to discard. Its pending cleanup can remove spool, copied collector and evidence only after collector absence or process exit. Failure reports retain bounded recent diagnostics and no captured hours.

A refresh request is published whole under a unique token. The corresponding reply acknowledges the same token. Withdrawal after acknowledgement or abandonment prevents a later attach from acting on the request. The collector, rather than the CLI, performs the next hourly full refresh.

The benchmark metrics reader has a positional entry point. `bench.ps1` invokes its configured reader directly with the recording path, branch, first hour and last hour. The recorder recognizes the recording path first and dispatches to its metrics reader so the script can use the reader for the candidate's format.

Abandoned sessions are reconciled only when no recorder holds their claim and the collector is known to be absent, or the process has exited. Busy or failed recovery can retry while idle. Waiting hours are listed before writing them, preserving the user's Save or Discard choice even if finalization subsequently fails. A session with no spooled hours differs from a session whose loads were omitted. Unreadable waiting hours remain unknown and listed. Successful publication or cutback clears the relevant campaign from other ended sessions' waiting lists. Save names waiting recordings from their own content stacks, and can reuse resolved localisation across a stack and installation.

[Recorder stop and abandoned-session handling](../../crates/recorder/src/recording.rs) · [Terminal history witness](./0806-recorder-terminal-evidence.md#recover-only-history-supported-by-a-terminal-witness)

## Recover only history supported by a terminal witness

Passive finalization reads the same codecs as the collector. A modern session must have a prepared terminal witness matching its process session identity. Prepared identity alone is evidence of no published failure. A declared failed capture requires a valid terminal witness. It then projects the committed prefix and uncommitted ranges for the relevant campaign from the terminal bundle. A failure-only segment may have no spool file. Finalization validates the already published prefix and does not re-add loss already present after an earlier save. It names a lost hour only if no committed frame or recorded gap already accounts for it.

Resolve an admitted loss range before the attempt that failed. Adjacent losses on one branch become one gap. Checkpoints may move earlier committed records from the spool into the recording. Recovery derives the branch tracker and the last committed hour from both places. A context record may commit before a branch's first clock. If a witnessed branch follows the previous one with a continuous clock, native invalidation proves the transition. Otherwise recovery uses only the branch evidence it has. A campaign with lost hours and no recording can return loss records without inventing a saved file. The terminal loss revision stays unsaved.

Finishing first reconciles interrupted discards. Sessions report damage, refusals and partial outcomes even when some campaigns were written successfully. Inspection keeps a capture mode's excluded table absent and distinguishes unrecorded timing data from zero. Character inspection resolves a template token only when the recorded lexical table is complete and holds that token.

For live history requests, classic file replacement can be refused while a delete-sharing reader holds the prior request. Publish a replacement rather than updating the request in place, and track whether an error happened before or after rename. A temporarily unwitnessed flush after rename can still leave a loan visible to its reader, so its requested return remains pending. An unresolved return prevents another loan of the same campaign.

[Spool and terminal witness recovery](../../crates/recorder-replay/src/replay_io.rs) · [Lost hour publication](../../crates/recorder-replay/src/replay_io/ending.rs) · [History requests](../../crates/recorder/src/recording/history_requests.rs)
