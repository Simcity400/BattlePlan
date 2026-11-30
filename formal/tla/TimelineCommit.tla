--------------------------- MODULE TimelineCommit ---------------------------
(***************************************************************************)
(* Models: crates/timeline/src/writer.rs (Writer::publish, Writer::resume, *)
(*         Writer::roll_back), crates/timeline/src/cursor.rs (read_slots,  *)
(*         latest_commit, Timeline::open, Timeline::refresh),              *)
(*         crates/timeline/src/view.rs (every read bounded by the selected *)
(*         commit), crates/timeline/src/sys.rs (the presence lock).        *)
(*                                                                         *)
(* Leaves out: the memory mapping and remapping (every read here is a      *)
(* coherent read of the file, which is what a following reader does and    *)
(* what a settled reader's rule guarantees); salvage (only the fallback to *)
(* an older slot is modelled as a rollback); partial-day (open) records,   *)
(* directory slots and records as separate writes (one index entry per     *)
(* reading stands for them); the coarse pass; more than one reader; more   *)
(* than N = 3 readings.                                                    *)
(*                                                                         *)
(* Reading i's payload bytes sit at file position i, so the file length is *)
(* the highest position holding bytes and a commit's data end is its       *)
(* frontier f. Each reading also has an index entry that points at its     *)
(* bytes. Both are written into the page cache; sync makes everything      *)
(* written so far durable. Two checksummed commit slots name the frontier; *)
(* the writer writes slot (seq % 2), and a slot write can be observed      *)
(* torn. A slot can be selected only when it is valid and fits the file.   *)
(* A value names the writer session that wrote it.                         *)
(*                                                                         *)
(* Writer process crash: the page cache survives, a torn slot stays torn,  *)
(* the writer's locks are released. System crash: every write since the    *)
(* last sync independently reaches the disk or not, a changed slot may also *)
(* be torn, all processes die. Truncation (its own budget): the file loses *)
(* a tail while nothing has it open, keeping a commit that still fits.     *)
(*                                                                         *)
(* Resume is clean when the newest valid slot fits: it keeps both slots    *)
(* and may or may not manage to cut the uncommitted tail. Otherwise it is   *)
(* a rollback: it takes the presence lock exclusively (refused while a     *)
(* reader is present), cuts the tail, syncs, overwrites the other slot,    *)
(* syncs, and releases the lock. A reader is present from open to close    *)
(* and cannot open while the lock is held exclusively.                     *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS N, MaxCrashes, MaxTruncations,
          CommitBeforeSync, ReaderTrustsIndex, SingleSlot, RetainSuperseded, RollbackIgnoresReaders

Slots == {0, 1}
Readings == 1..N
Sessions == 0..(MaxCrashes + MaxTruncations + 1)
Torn == [seq |-> 0, f |-> 0, ok |-> FALSE]
SlotOf(seq) == IF SingleSlot THEN 0 ELSE seq % 2
Rollback == {"exclusive", "cut", "resumeSync", "retire", "retireSync", "release"}

VARIABLES dataC, dataD, idxC, idxD, slotC, slotD,
          wpc, wsess, wnext, wseq, wf, wslot, wexcl,
          rpc, rsel, rseq, rslots, ri, rIdx, rData,
          crashes, truncations, crashedRetiring

vars == <<dataC, dataD, idxC, idxD, slotC, slotD, wpc, wsess, wnext, wseq, wf, wslot, wexcl,
          rpc, rsel, rseq, rslots, ri, rIdx, rData, crashes, truncations, crashedRetiring>>
writer == <<wpc, wsess, wnext, wseq, wf, wslot, wexcl>>
reader == <<rpc, rsel, rseq, rslots, ri, rIdx, rData>>
budgets == <<crashes, truncations, crashedRetiring>>

FileLen(data) == IF \E i \in Readings : data[i] /= 0
                 THEN CHOOSE i \in Readings : data[i] /= 0 /\ \A j \in Readings : data[j] /= 0 => j <= i
                 ELSE 0
Fits(slot, data) == slot.ok /\ slot.f <= FileLen(data)
Cut(data, k) == [i \in Readings |-> IF i > k THEN 0 ELSE data[i]]
Present == rpc /= "absent"

SlotValues == [seq : 0..((MaxCrashes + MaxTruncations + 1) * (N + 1) + 1), f : 0..N, ok : BOOLEAN]

TypeOK ==
    /\ dataC \in [Readings -> Sessions] /\ dataD \in [Readings -> Sessions]
    /\ idxC \in [Readings -> Sessions] /\ idxD \in [Readings -> Sessions]
    /\ slotC \in [Slots -> SlotValues] /\ slotD \in [Slots -> SlotValues]
    /\ wpc \in {"idle", "index", "sync", "slot", "slotEnd", "lateSync", "dead", "truncate"} \cup Rollback
    /\ wnext \in 1..(N + 1) /\ wf \in 0..N /\ wslot \in Slots /\ wexcl \in BOOLEAN
    /\ rpc \in {"absent", "slot0", "slot1", "fit", "pick", "index", "data", "checked"}
    /\ rsel \in 0..N /\ rslots \in [Slots -> SlotValues] /\ ri \in Readings
    /\ crashes \in 0..MaxCrashes /\ truncations \in 0..MaxTruncations /\ crashedRetiring \in BOOLEAN

Init ==
    /\ dataC = [i \in Readings |-> 0] /\ dataD = dataC
    /\ idxC = [i \in Readings |-> 0] /\ idxD = idxC
    /\ slotC = [s \in Slots |-> IF s = SlotOf(1) THEN [seq |-> 1, f |-> 0, ok |-> TRUE] ELSE Torn]
    /\ slotD = slotC
    /\ wpc = "idle" /\ wsess = 1 /\ wnext = 1 /\ wseq = 1 /\ wf = 0 /\ wslot = SlotOf(1) /\ wexcl = FALSE
    /\ rpc = "absent" /\ rsel = 0 /\ rseq = 0 /\ rslots = [s \in Slots |-> Torn]
    /\ ri = 1 /\ rIdx = 0 /\ rData = 0
    /\ crashes = 0 /\ truncations = 0 /\ crashedRetiring = FALSE

ReaderGone ==
    /\ rpc' = "absent" /\ rsel' = 0 /\ rseq' = 0 /\ rslots' = [s \in Slots |-> Torn]
    /\ ri' = 1 /\ rIdx' = 0 /\ rData' = 0

(* Writer::put: payload bytes appended at the file's end. *)
WriteData ==
    /\ wpc = "idle" /\ wnext <= N
    /\ dataC' = [dataC EXCEPT ![wnext] = wsess]
    /\ wpc' = "index"
    /\ UNCHANGED <<dataD, idxC, idxD, slotC, slotD, wsess, wnext, wseq, wf, wslot, wexcl, reader, budgets>>

(* Writer::put_record and Writer::slot: the entry that points at the bytes. *)
WriteIndex ==
    /\ wpc = "index"
    /\ idxC' = [idxC EXCEPT ![wnext] = wsess]
    /\ wnext' = wnext + 1
    /\ wpc' = "idle"
    /\ UNCHANGED <<dataC, dataD, idxD, slotC, slotD, wsess, wseq, wf, wslot, wexcl, reader, budgets>>

(* Writer::publish begins once something new was appended. *)
StartCommit ==
    /\ wpc = "idle" /\ wnext - 1 > wf
    /\ wpc' = IF CommitBeforeSync THEN "slot" ELSE "sync"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, wsess, wnext, wseq, wf, wslot, wexcl, reader, budgets>>

(* File::sync_data: everything in the cache, slots and truncations too. *)
Sync ==
    /\ wpc \in {"sync", "lateSync", "resumeSync", "retireSync"}
    /\ dataD' = dataC /\ idxD' = idxC /\ slotD' = slotC
    /\ wpc' = CASE wpc = "sync" -> "slot"
               [] wpc = "lateSync" -> "idle"
               [] wpc = "resumeSync" -> "retire"
               [] wpc = "retireSync" -> "release"
    /\ UNCHANGED <<dataC, idxC, slotC, wsess, wnext, wseq, wf, wslot, wexcl, reader, budgets>>

(* The commit slot write starts: until it ends a reader can see it torn. *)
BeginSlot ==
    /\ wpc = "slot"
    /\ wslot' = SlotOf(wseq + 1)
    /\ slotC' = [slotC EXCEPT ![SlotOf(wseq + 1)] = Torn]
    /\ wpc' = "slotEnd"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotD, wsess, wnext, wseq, wf, wexcl, reader, budgets>>

EndSlot ==
    /\ wpc = "slotEnd"
    /\ slotC' = [slotC EXCEPT ![wslot] = [seq |-> wseq + 1, f |-> wnext - 1, ok |-> TRUE]]
    /\ wseq' = wseq + 1 /\ wf' = wnext - 1
    /\ wpc' = IF CommitBeforeSync THEN "lateSync" ELSE "idle"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotD, wsess, wnext, wslot, wexcl, reader, budgets>>

WriterCrash ==
    /\ wpc /= "dead" /\ crashes < MaxCrashes
    /\ wpc' = "dead" /\ wexcl' = FALSE /\ crashes' = crashes + 1
    /\ crashedRetiring' = (crashedRetiring \/ wpc = "retireSync")
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, wsess, wnext, wseq, wf, wslot, reader, truncations>>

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
    /\ wpc' = "dead" /\ wexcl' = FALSE /\ crashes' = crashes + 1
    /\ crashedRetiring' = (crashedRetiring \/ wpc = "retireSync")
    /\ ReaderGone
    /\ UNCHANGED <<wsess, wnext, wseq, wf, wslot, truncations>>

(* The file loses its tail while nothing has it open, short of every commit. *)
Truncation ==
    /\ wpc = "dead" /\ ~Present /\ truncations < MaxTruncations
    /\ \E k \in 0..N :
           /\ k < FileLen(dataC)
           /\ \E s \in Slots : Fits(slotC[s], Cut(dataC, k)) /\ Fits(slotD[s], Cut(dataD, k))
           /\ dataC' = Cut(dataC, k) /\ dataD' = Cut(dataD, k)
    /\ truncations' = truncations + 1
    /\ UNCHANGED <<idxC, idxD, slotC, slotD, writer, reader, crashes, crashedRetiring>>

NewestFitting == CHOOSE s \in Slots : Fits(slotC[s], dataC) /\ \A t \in Slots : Fits(slotC[t], dataC) => slotC[t].seq <= slotC[s].seq
NewestValid == CHOOSE s \in Slots : slotC[s].ok /\ \A t \in Slots : slotC[t].ok => slotC[t].seq <= slotC[s].seq

(* Writer::resume: latest_commit over the file; clean if that is the newest valid slot. *)
ResumePick ==
    /\ wpc = "dead" /\ \E s \in Slots : Fits(slotC[s], dataC)
    /\ wslot' = NewestFitting
    /\ wf' = slotC[NewestFitting].f /\ wseq' = slotC[NewestFitting].seq
    /\ wpc' = IF NewestFitting = NewestValid THEN "truncate" ELSE "exclusive"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, wsess, wnext, wexcl, reader, budgets>>

(* Clean resume: set_len may fail on a mapped file; carry on either way. *)
CleanTruncate ==
    /\ wpc = "truncate"
    /\ \E cut \in BOOLEAN : dataC' = IF cut THEN Cut(dataC, wf) ELSE dataC
    /\ wsess' = wsess + 1 /\ wnext' = wf + 1 /\ wpc' = "idle"
    /\ UNCHANGED <<dataD, idxC, idxD, slotC, slotD, wseq, wf, wslot, wexcl, reader, budgets>>

(* Rollback: try_lock(Presence, exclusive). Refused while a reader is present. *)
TakeExclusive ==
    /\ wpc = "exclusive"
    /\ IF RollbackIgnoresReaders \/ ~Present
       THEN wexcl' = TRUE /\ wpc' = "cut"
       ELSE wexcl' = FALSE /\ wpc' = "dead"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, wsess, wnext, wseq, wf, wslot, reader, budgets>>

RollbackTruncate ==
    /\ wpc = "cut"
    /\ dataC' = Cut(dataC, wf)
    /\ wsess' = wsess + 1 /\ wnext' = wf + 1
    /\ wpc' = IF RetainSuperseded THEN "release" ELSE "resumeSync"
    /\ UNCHANGED <<dataD, idxC, idxD, slotC, slotD, wseq, wf, wslot, wexcl, reader, budgets>>

(* Writer::roll_back: between its two syncs, the zeroed slot write. *)
Retire ==
    /\ wpc = "retire"
    /\ slotC' = [slotC EXCEPT ![1 - wslot] = Torn]
    /\ wpc' = "retireSync"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotD, wsess, wnext, wseq, wf, wslot, wexcl, reader, budgets>>

Release ==
    /\ wpc = "release"
    /\ wexcl' = FALSE /\ wpc' = "idle"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, wsess, wnext, wseq, wf, wslot, reader, budgets>>

(* Timeline::open: try_lock(Presence, shared), refused while held exclusively. *)
Arrive ==
    /\ rpc = "absent" /\ ~wexcl
    /\ rpc' = "slot0"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rseq, rslots, ri, rIdx, rData, budgets>>

Leave ==
    /\ rpc = "slot0"
    /\ ReaderGone
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, budgets>>

(* read_slots takes both slots in one positional read; model them apart. *)
ReadSlot(i, next) ==
    /\ rslots' = [rslots EXCEPT ![i] = slotC[i]] /\ rpc' = next
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rseq, ri, rIdx, rData, budgets>>
ReadSlot0 == rpc = "slot0" /\ ReadSlot(0, "slot1")
ReadSlot1 == rpc = "slot1" /\ ReadSlot(1, "fit")

(* latest_commit, later than the slot read: the newest newer slot that fits now. *)
Fit ==
    /\ rpc = "fit"
    /\ LET seen == {s \in Slots : Fits(rslots[s], dataC) /\ rslots[s].seq > rseq}
       IN IF seen = {}
          THEN UNCHANGED <<rsel, rseq>>
          ELSE LET c == CHOOSE s \in seen : \A t \in seen : rslots[t].seq <= rslots[s].seq
               IN rsel' = rslots[c].f /\ rseq' = rslots[c].seq
    /\ rpc' = "pick"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rslots, ri, rIdx, rData, budgets>>

Indexed == IF \E i \in Readings : idxC[i] /= 0
           THEN CHOOSE i \in Readings : idxC[i] /= 0 /\ \A j \in Readings : idxC[j] /= 0 => j <= i
           ELSE 0

Reach == IF ReaderTrustsIndex THEN Indexed ELSE rsel

Pick ==
    /\ rpc = "pick"
    /\ IF Reach = 0
       THEN rpc' = "slot0" /\ ri' = ri
       ELSE \E i \in 1..Reach : ri' = i /\ rpc' = "index"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rseq, rslots, rIdx, rData, budgets>>

(* View::day_record, then View::payload: two separate reads. *)
ReadIndex ==
    /\ rpc = "index"
    /\ rIdx' = idxC[ri] /\ rpc' = "data"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rseq, rslots, ri, rData, budgets>>

ReadData ==
    /\ rpc = "data"
    /\ rData' = dataC[ri] /\ rpc' = "checked"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rseq, rslots, ri, rIdx, budgets>>

Again ==
    /\ rpc = "checked"
    /\ rpc' = "slot0"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rseq, rslots, ri, rIdx, rData, budgets>>

Next ==
    \/ WriteData \/ WriteIndex \/ StartCommit \/ Sync \/ BeginSlot \/ EndSlot
    \/ WriterCrash \/ SystemCrash \/ Truncation
    \/ ResumePick \/ CleanTruncate \/ TakeExclusive \/ RollbackTruncate \/ Retire \/ Release
    \/ Arrive \/ Leave \/ ReadSlot0 \/ ReadSlot1 \/ Fit \/ Pick \/ ReadIndex \/ ReadData \/ Again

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

(* Reachability witness, expected to be violated: the writer crashes after  *)
(* writing the zeroed slot and before syncing it.                           *)
NoCrashWhileRetiring == ~crashedRetiring
=============================================================================
