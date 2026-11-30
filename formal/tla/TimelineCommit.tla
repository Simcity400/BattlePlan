--------------------------- MODULE TimelineCommit ---------------------------
(***************************************************************************)
(* Models: crates/timeline/src/writer.rs (Writer::publish, Writer::resume, *)
(*         Writer::retire_other_slot),                                     *)
(*         crates/timeline/src/cursor.rs (read_slots, latest_commit,       *)
(*         Timeline::refresh), crates/timeline/src/view.rs (every read     *)
(*         bounded by the selected commit).                                *)
(*                                                                         *)
(* One timeline file. Reading i's payload bytes sit at file position i, so *)
(* the file length is the highest position holding bytes and a commit's    *)
(* data end is its frontier f. Each reading also has an index entry that   *)
(* points at its bytes (a record entry or a directory slot). Both are      *)
(* written into the page cache; sync makes everything written so far       *)
(* durable. Two checksummed commit slots name the frontier; the writer     *)
(* writes slot (seq % 2), and a slot write can be observed torn. A slot    *)
(* can be selected only when it is valid and its data end fits the file.   *)
(* A value names the writer session that wrote it.                         *)
(*                                                                         *)
(* Writer process crash: the page cache survives, a torn slot stays torn.  *)
(* System crash: every write since the last sync independently reaches the *)
(* disk or not, a changed slot may also be torn, all processes die.        *)
(* Truncation: the file loses a tail (a crash or damage), keeping at least *)
(* one commit that still fits; index entries (directory slots) stay.       *)
(* Resume picks the newest fitting slot, truncates the tail past it, then  *)
(* syncs, overwrites the other slot so it cannot validate, and syncs again *)
(* before any append can grow the file.                                    *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS N, MaxCrashes, CommitBeforeSync, ReaderTrustsIndex, SingleSlot, RetainSuperseded, ReaderSkipsConfirm

Slots == {0, 1}
Readings == 1..N
Sessions == 0..(MaxCrashes + 1)
Torn == [seq |-> 0, f |-> 0, ok |-> FALSE]
SlotOf(seq) == IF SingleSlot THEN 0 ELSE seq % 2

VARIABLES dataC, dataD, idxC, idxD, slotC, slotD,
          wpc, wsess, wnext, wseq, wf, wslot,
          rpc, rsel, rseq, rslots, rcand, ri, rIdx, rData, crashes

vars == <<dataC, dataD, idxC, idxD, slotC, slotD, wpc, wsess, wnext, wseq, wf, wslot,
          rpc, rsel, rseq, rslots, rcand, ri, rIdx, rData, crashes>>
writer == <<wpc, wsess, wnext, wseq, wf, wslot>>
reader == <<rpc, rsel, rseq, rslots, rcand, ri, rIdx, rData>>

FileLen(data) == IF \E i \in Readings : data[i] /= 0
                 THEN CHOOSE i \in Readings : data[i] /= 0 /\ \A j \in Readings : data[j] /= 0 => j <= i
                 ELSE 0
Fits(slot, data) == slot.ok /\ slot.f <= FileLen(data)
Cut(data, k) == [i \in Readings |-> IF i > k THEN 0 ELSE data[i]]

SlotValues == [seq : 0..((MaxCrashes + 1) * (N + 1) + 1), f : 0..N, ok : BOOLEAN]

TypeOK ==
    /\ dataC \in [Readings -> Sessions] /\ dataD \in [Readings -> Sessions]
    /\ idxC \in [Readings -> Sessions] /\ idxD \in [Readings -> Sessions]
    /\ slotC \in [Slots -> SlotValues] /\ slotD \in [Slots -> SlotValues]
    /\ wpc \in {"idle", "index", "sync", "slot", "slotEnd", "lateSync", "dead",
                "truncate", "resumeSync", "retire", "retireSync"}
    /\ wnext \in 1..(N + 1) /\ wf \in 0..N /\ wslot \in Slots
    /\ rpc \in {"slot0", "slot1", "fit", "confirm", "pick", "index", "data", "checked"}
    /\ rsel \in 0..N /\ rslots \in [Slots -> SlotValues] /\ rcand \in Slots
    /\ ri \in Readings /\ crashes \in 0..MaxCrashes

Init ==
    /\ dataC = [i \in Readings |-> 0] /\ dataD = dataC
    /\ idxC = [i \in Readings |-> 0] /\ idxD = idxC
    /\ slotC = [s \in Slots |-> IF s = SlotOf(1) THEN [seq |-> 1, f |-> 0, ok |-> TRUE] ELSE Torn]
    /\ slotD = slotC
    /\ wpc = "idle" /\ wsess = 1 /\ wnext = 1 /\ wseq = 1 /\ wf = 0 /\ wslot = SlotOf(1)
    /\ rpc = "slot0" /\ rsel = 0 /\ rseq = 0 /\ rslots = [s \in Slots |-> Torn] /\ rcand = 0
    /\ ri = 1 /\ rIdx = 0 /\ rData = 0
    /\ crashes = 0

ReaderReset ==
    /\ rpc' = "slot0" /\ rsel' = 0 /\ rseq' = 0 /\ rslots' = [s \in Slots |-> Torn] /\ rcand' = 0
    /\ ri' = 1 /\ rIdx' = 0 /\ rData' = 0

(* Writer::put: payload bytes appended at the file's end. *)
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

(* File::sync_data: everything in the cache, slots and truncations too. *)
Sync ==
    /\ wpc \in {"sync", "lateSync", "resumeSync", "retireSync"}
    /\ dataD' = dataC /\ idxD' = idxC /\ slotD' = slotC
    /\ wpc' = CASE wpc = "sync" -> "slot"
               [] wpc = "lateSync" -> "idle"
               [] wpc = "resumeSync" -> "retire"
               [] wpc = "retireSync" -> "idle"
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
    /\ ReaderReset
    /\ UNCHANGED <<wsess, wnext, wseq, wf, wslot>>

(* The file loses its tail while nothing has it open, short of every commit. *)
Truncation ==
    /\ wpc = "dead" /\ crashes < MaxCrashes
    /\ \E k \in 0..N :
           /\ k < FileLen(dataC)
           /\ \E s \in Slots : Fits(slotC[s], Cut(dataC, k)) /\ Fits(slotD[s], Cut(dataD, k))
           /\ dataC' = Cut(dataC, k) /\ dataD' = Cut(dataD, k)
    /\ crashes' = crashes + 1
    /\ ReaderReset
    /\ UNCHANGED <<idxC, idxD, slotC, slotD, writer>>

Newest(slots, data) ==
    CHOOSE s \in Slots : Fits(slots[s], data) /\ \A t \in Slots : Fits(slots[t], data) => slots[t].seq <= slots[s].seq

(* Writer::resume: latest_commit over the file, as two steps: pick, then set_len. *)
ResumePick ==
    /\ wpc = "dead" /\ \E s \in Slots : Fits(slotC[s], dataC)
    /\ wslot' = Newest(slotC, dataC)
    /\ wf' = slotC[Newest(slotC, dataC)].f /\ wseq' = slotC[Newest(slotC, dataC)].seq
    /\ wpc' = "truncate"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, wsess, wnext, reader, crashes>>

ResumeTruncate ==
    /\ wpc = "truncate"
    /\ dataC' = Cut(dataC, wf)
    /\ wsess' = wsess + 1 /\ wnext' = wf + 1
    /\ wpc' = IF RetainSuperseded THEN "idle" ELSE "resumeSync"
    /\ UNCHANGED <<dataD, idxC, idxD, slotC, slotD, wseq, wf, wslot, reader, crashes>>

(* Writer::retire_other_slot: between its two syncs, the zeroed slot write. *)
Retire ==
    /\ wpc = "retire"
    /\ slotC' = [slotC EXCEPT ![1 - wslot] = Torn]
    /\ wpc' = "retireSync"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotD, wsess, wnext, wseq, wf, wslot, reader, crashes>>

(* read_slots takes both slots in one positional read; model them apart. *)
ReadSlot(i, next) ==
    /\ rslots' = [rslots EXCEPT ![i] = slotC[i]] /\ rpc' = next
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rseq, rcand, ri, rIdx, rData, crashes>>
ReadSlot0 == rpc = "slot0" /\ ReadSlot(0, "slot1")
ReadSlot1 == rpc = "slot1" /\ ReadSlot(1, "fit")

Accept(c) == rsel' = rslots[c].f /\ rseq' = rslots[c].seq

(* latest_commit, later than the slot read: the newest newer slot that fits now. *)
Fit ==
    /\ rpc = "fit"
    /\ LET seen == {s \in Slots : Fits(rslots[s], dataC) /\ rslots[s].seq > rseq}
       IN IF seen = {}
          THEN rpc' = "pick" /\ UNCHANGED <<rsel, rseq, rcand>>
          ELSE LET c == CHOOSE s \in seen : \A t \in seen : rslots[t].seq <= rslots[s].seq
               IN /\ rcand' = c
                  /\ IF ReaderSkipsConfirm
                     THEN Accept(c) /\ rpc' = "pick"
                     ELSE rpc' = "confirm" /\ UNCHANGED <<rsel, rseq>>
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rslots, ri, rIdx, rData, crashes>>

(* latest_commit reads the slots again and keeps the choice only if it is still there. *)
Confirm ==
    /\ rpc = "confirm"
    /\ IF slotC[rcand] = rslots[rcand] THEN Accept(rcand) ELSE UNCHANGED <<rsel, rseq>>
    /\ rpc' = "pick"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rslots, rcand, ri, rIdx, rData, crashes>>

Indexed == IF \E i \in Readings : idxC[i] /= 0
           THEN CHOOSE i \in Readings : idxC[i] /= 0 /\ \A j \in Readings : idxC[j] /= 0 => j <= i
           ELSE 0

Reach == IF ReaderTrustsIndex THEN Indexed ELSE rsel

Pick ==
    /\ rpc = "pick"
    /\ IF Reach = 0
       THEN rpc' = "slot0" /\ ri' = ri
       ELSE \E i \in 1..Reach : ri' = i /\ rpc' = "index"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rseq, rslots, rcand, rIdx, rData, crashes>>

(* View::day_record, then View::payload: two separate reads. *)
ReadIndex ==
    /\ rpc = "index"
    /\ rIdx' = idxC[ri] /\ rpc' = "data"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rseq, rslots, rcand, ri, rData, crashes>>

ReadData ==
    /\ rpc = "data"
    /\ rData' = dataC[ri] /\ rpc' = "checked"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rseq, rslots, rcand, ri, rIdx, crashes>>

Again ==
    /\ rpc = "checked"
    /\ rpc' = "slot0"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rseq, rslots, rcand, ri, rIdx, rData, crashes>>

Next ==
    \/ WriteData \/ WriteIndex \/ StartCommit \/ Sync \/ BeginSlot \/ EndSlot
    \/ WriterCrash \/ SystemCrash \/ Truncation \/ ResumePick \/ ResumeTruncate \/ Retire
    \/ ReadSlot0 \/ ReadSlot1 \/ Fit \/ Confirm \/ Pick \/ ReadIndex \/ ReadData \/ Again

Spec == Init /\ [][Next]_vars

(* Every reading a reader returns is covered by the commit it selected,   *)
(* was written for the entry it used, and is durable right now.          *)
ReaderSafe ==
    rpc = "checked" =>
        /\ ri <= rsel
        /\ rData /= 0 /\ rData = rIdx
        /\ dataD[ri] = rData /\ idxD[ri] = rIdx

(* Every slot a reader could select now is over durable data and entries. *)
SelectableDurable ==
    \A s \in Slots : Fits(slotC[s], dataC) =>
        \A i \in 1..slotC[s].f :
            /\ dataC[i] /= 0 /\ dataC[i] = idxC[i]
            /\ dataD[i] = dataC[i] /\ idxD[i] = idxC[i]

(* A durable commit that fits the durable file names only durable readings. *)
DurableCommit ==
    \A s \in Slots : Fits(slotD[s], dataD) => \A i \in 1..slotD[s].f : dataD[i] /= 0 /\ dataD[i] = idxD[i]

(* After any crash the disk still holds a valid commit that fits. *)
Recoverable == \E s \in Slots : Fits(slotD[s], dataD)

(* A resumed writer's frontier only names readings that are present. *)
ResumedFrontier == wpc = "idle" => \A i \in 1..wf : dataC[i] /= 0 /\ dataC[i] = idxC[i]
=============================================================================
