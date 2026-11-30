--------------------------- MODULE TimelineCommit ---------------------------
(***************************************************************************)
(* Models: crates/timeline/src/writer.rs (Writer::publish, Writer::resume), *)
(*         crates/timeline/src/cursor.rs (latest_commit, Timeline::refresh),*)
(*         crates/timeline/src/view.rs (every read bounded by the commit).  *)
(*                                                                         *)
(* One timeline file. Each reading has payload bytes (data) and an index   *)
(* entry that points at them (a record entry or a directory slot). Both    *)
(* are written into the page cache; sync makes everything written so far   *)
(* durable. Two checksummed commit slots name the committed frontier; the  *)
(* writer writes slot (seq % 2), and a slot write can be observed torn.    *)
(* A value names the writer session that wrote it, so a reader that ends   *)
(* up with bytes from another session, or none, has read a reading that    *)
(* was never written for the index it used.                                *)
(*                                                                         *)
(* Writer process crash: the page cache survives, a torn slot stays torn.  *)
(* System crash: every write since the last sync independently reaches the *)
(* disk or not, a slot that changed may also be torn, all processes die.   *)
(* Resume reads the cache, takes the valid slot with the highest sequence,  *)
(* and truncates data past its frontier; index entries past the frontier   *)
(* (directory slots) are not truncated and stay stale.                     *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS N, MaxCrashes, CommitBeforeSync, ReaderTrustsIndex, SingleSlot

Slots == {0, 1}
Readings == 1..N
Sessions == 0..(MaxCrashes + 1)
Torn == [seq |-> 0, f |-> 0, ok |-> FALSE]
SlotOf(seq) == IF SingleSlot THEN 0 ELSE seq % 2

VARIABLES dataC, dataD, idxC, idxD, slotC, slotD,
          wpc, wsess, wnext, wseq, wf, wslot,
          rpc, rf, rseq, rtmp, ri, rIdx, rData, crashes

vars == <<dataC, dataD, idxC, idxD, slotC, slotD, wpc, wsess, wnext, wseq, wf, wslot,
          rpc, rf, rseq, rtmp, ri, rIdx, rData, crashes>>
disk == <<dataD, idxD, slotD>>
writer == <<wpc, wsess, wnext, wseq, wf, wslot>>
reader == <<rpc, rf, rseq, rtmp, ri, rIdx, rData>>

SlotValues == [seq : 0..((MaxCrashes + 1) * (N + 1) + 1), f : 0..N, ok : BOOLEAN]

TypeOK ==
    /\ dataC \in [Readings -> Sessions] /\ dataD \in [Readings -> Sessions]
    /\ idxC \in [Readings -> Sessions] /\ idxD \in [Readings -> Sessions]
    /\ slotC \in [Slots -> SlotValues] /\ slotD \in [Slots -> SlotValues]
    /\ wpc \in {"idle", "index", "sync", "slot", "slotEnd", "lateSync", "dead"}
    /\ wnext \in 1..(N + 1) /\ wf \in 0..N /\ wslot \in Slots
    /\ rpc \in {"slot0", "slot1", "pick", "index", "data", "checked"}
    /\ rf \in 0..N /\ ri \in Readings /\ crashes \in 0..MaxCrashes

Init ==
    /\ dataC = [i \in Readings |-> 0] /\ dataD = dataC
    /\ idxC = [i \in Readings |-> 0] /\ idxD = idxC
    /\ slotC = [s \in Slots |-> IF s = SlotOf(1) THEN [seq |-> 1, f |-> 0, ok |-> TRUE] ELSE Torn]
    /\ slotD = slotC
    /\ wpc = "idle" /\ wsess = 1 /\ wnext = 1 /\ wseq = 1 /\ wf = 0 /\ wslot = 0
    /\ rpc = "slot0" /\ rf = 0 /\ rseq = 0 /\ rtmp = Torn /\ ri = 1 /\ rIdx = 0 /\ rData = 0
    /\ crashes = 0

(* Writer::put: payload bytes appended to the pending buffer and written. *)
WriteData ==
    /\ wpc = "idle" /\ wnext <= N
    /\ dataC' = [dataC EXCEPT ![wnext] = wsess]
    /\ wpc' = "index"
    /\ UNCHANGED <<dataD, idxC, idxD, slotC, slotD, wsess, wnext, wseq, wf, wslot, reader, crashes>>

(* Writer::put_record and Writer::slot: the entry that points at the bytes. *)
WriteIndex ==
    /\ wpc = "index"
    /\ idxC' = [idxC EXCEPT ![wnext] = wsess]
    /\ wnext' = wnext + 1
    /\ wpc' = "idle"
    /\ UNCHANGED <<dataC, dataD, idxD, slotC, slotD, wsess, wseq, wf, wslot, reader, crashes>>

(* Writer::publish begins once something new was appended. *)
StartCommit ==
    /\ wpc = "idle" /\ wnext - 1 > wf
    /\ wpc' = IF CommitBeforeSync THEN "slot" ELSE "sync"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, wsess, wnext, wseq, wf, wslot, reader, crashes>>

(* File::sync_data: everything in the cache, the previous commit slot too. *)
Sync ==
    /\ wpc \in {"sync", "lateSync"}
    /\ dataD' = dataC /\ idxD' = idxC /\ slotD' = slotC
    /\ wpc' = IF wpc = "sync" THEN "slot" ELSE "idle"
    /\ UNCHANGED <<dataC, idxC, slotC, wsess, wnext, wseq, wf, wslot, reader, crashes>>

(* The commit slot write starts: until it ends a reader can see it torn. *)
BeginSlot ==
    /\ wpc = "slot"
    /\ wslot' = SlotOf(wseq + 1)
    /\ slotC' = [slotC EXCEPT ![SlotOf(wseq + 1)] = Torn]
    /\ wpc' = "slotEnd"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotD, wsess, wnext, wseq, wf, reader, crashes>>

EndSlot ==
    /\ wpc = "slotEnd"
    /\ slotC' = [slotC EXCEPT ![wslot] = [seq |-> wseq + 1, f |-> wnext - 1, ok |-> TRUE]]
    /\ wseq' = wseq + 1 /\ wf' = wnext - 1
    /\ wpc' = IF CommitBeforeSync THEN "lateSync" ELSE "idle"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotD, wsess, wnext, wslot, reader, crashes>>

WriterCrash ==
    /\ wpc /= "dead" /\ crashes < MaxCrashes
    /\ wpc' = "dead" /\ crashes' = crashes + 1
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, wsess, wnext, wseq, wf, wslot, reader>>

Persisted(cache, durable) ==
    {f \in [Readings -> Sessions] : \A i \in Readings : f[i] \in {cache[i], durable[i]}}
SlotOutcomes(s) == IF slotC[s] = slotD[s] THEN {slotD[s]} ELSE {slotD[s], slotC[s], Torn}

SystemCrash ==
    /\ crashes < MaxCrashes
    /\ \E dd \in Persisted(dataC, dataD), id \in Persisted(idxC, idxD),
          s0 \in SlotOutcomes(0), s1 \in SlotOutcomes(1) :
           /\ dataD' = dd /\ dataC' = dd /\ idxD' = id /\ idxC' = id
           /\ slotD' = [s \in Slots |-> IF s = 0 THEN s0 ELSE s1]
           /\ slotC' = [s \in Slots |-> IF s = 0 THEN s0 ELSE s1]
    /\ wpc' = "dead" /\ crashes' = crashes + 1
    /\ rpc' = "slot0" /\ rf' = 0 /\ rseq' = 0 /\ rtmp' = Torn /\ ri' = 1 /\ rIdx' = 0 /\ rData' = 0
    /\ UNCHANGED <<wsess, wnext, wseq, wf, wslot>>

Valid(s) == slotC[s].ok
Newest == CHOOSE s \in Slots : Valid(s) /\ \A t \in Slots : Valid(t) => slotC[t].seq <= slotC[s].seq

(* Writer::resume: latest_commit over the cache, then set_len to its end. *)
Resume ==
    /\ wpc = "dead" /\ \E s \in Slots : Valid(s)
    /\ wf' = slotC[Newest].f /\ wseq' = slotC[Newest].seq /\ wnext' = slotC[Newest].f + 1
    /\ dataC' = [i \in Readings |-> IF i > slotC[Newest].f THEN 0 ELSE dataC[i]]
    /\ wsess' = wsess + 1 /\ wpc' = "idle"
    /\ UNCHANGED <<dataD, idxC, idxD, slotC, slotD, wslot, reader, crashes>>

(* latest_commit reads the two slots one after the other. *)
ReadSlot0 ==
    /\ rpc = "slot0"
    /\ rtmp' = slotC[0] /\ rpc' = "slot1"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rf, rseq, ri, rIdx, rData, crashes>>

Indexed == IF \E i \in Readings : idxC[i] /= 0
           THEN CHOOSE i \in Readings : idxC[i] /= 0 /\ \A j \in Readings : idxC[j] /= 0 => j <= i
           ELSE 0

ReadSlot1 ==
    /\ rpc = "slot1"
    /\ LET seen == {x \in {rtmp, slotC[1]} : x.ok}
           best == IF seen = {} THEN Torn ELSE CHOOSE x \in seen : \A y \in seen : y.seq <= x.seq
       IN IF ReaderTrustsIndex
          THEN rf' = Indexed /\ rseq' = rseq
          ELSE IF best.ok /\ best.seq > rseq
               THEN rf' = best.f /\ rseq' = best.seq
               ELSE UNCHANGED <<rf, rseq>>
    /\ rpc' = "pick"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rtmp, ri, rIdx, rData, crashes>>

Pick ==
    /\ rpc = "pick"
    /\ IF rf = 0
       THEN rpc' = "slot0" /\ ri' = ri
       ELSE \E i \in 1..rf : ri' = i /\ rpc' = "index"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rf, rseq, rtmp, rIdx, rData, crashes>>

(* View::day_record, then View::payload: two separate reads of the mapping. *)
ReadIndex ==
    /\ rpc = "index"
    /\ rIdx' = idxC[ri] /\ rpc' = "data"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rf, rseq, rtmp, ri, rData, crashes>>

ReadData ==
    /\ rpc = "data"
    /\ rData' = dataC[ri] /\ rpc' = "checked"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rf, rseq, rtmp, ri, rIdx, crashes>>

Again ==
    /\ rpc = "checked"
    /\ rpc' = "slot0"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rf, rseq, rtmp, ri, rIdx, rData, crashes>>

Next ==
    \/ WriteData \/ WriteIndex \/ StartCommit \/ Sync \/ BeginSlot \/ EndSlot
    \/ WriterCrash \/ SystemCrash \/ Resume
    \/ ReadSlot0 \/ ReadSlot1 \/ Pick \/ ReadIndex \/ ReadData \/ Again

Spec == Init /\ [][Next]_vars

(* A reader never takes bytes that were not written for the entry it used. *)
ReaderSafe == rpc = "checked" => rIdx = rData /\ rData /= 0

(* A durable commit never names a reading whose bytes or entry are not durable. *)
DurableCommit ==
    \A s \in Slots : slotD[s].ok => \A i \in 1..slotD[s].f : dataD[i] /= 0 /\ dataD[i] = idxD[i]

(* After any crash the disk still holds a valid commit to resume from. *)
Recoverable == \E s \in Slots : slotD[s].ok

(* A resumed writer's frontier only names readings that are present. *)
ResumedFrontier == wpc /= "dead" => \A i \in 1..wf : dataC[i] /= 0 /\ dataC[i] = idxC[i]
=============================================================================
