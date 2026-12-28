# 1460. Count hours at the boundary the collector can prove

The game can change the world again between an hourly update and the end of its command batch. A reading that spans that change can look complete and still describe a world that never existed.

## Decision

Close the gate to new writers before counting the ones already inside. Count a writer before it passes the gate. In a race at least one must see the other. A thread waiting outside has yet to write. Admit one reader and reopen the gate on every way out. Work that needs only the copy can run after the gate opens.

A hook can certify that a table stayed the same only while it witnessed every change that matters. The first read of a stretch, a gap, a change of world and a lost or interrupted read invalidate reuse. A refresh asks for a full reading at the next capture, including daily tables. Acknowledging the request says it reached the collector. It says nothing about what the next read found.

Try to read a newly loaded world at batch returns until its first update. Account separately for a world that never yielded an hour. If another update overtakes one still waiting for a read, count the lost hour. Never label the later state with the earlier time.

A trap in a hook ends recording. Close admission, drain the work already admitted and account for the remaining hours once. A fault in the collector must be visible in the recording even when the game carries on.

[Attachment and detach](0106-collector-attach-and-detach.md) · [Capture](../../pkg/collector/capture/capture.blood) · [Cadence](0902-hourly-cadence-audit.md)
