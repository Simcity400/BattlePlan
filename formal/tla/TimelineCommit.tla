--------------------------- MODULE TimelineCommit ---------------------------
(***************************************************************************)
(* Models: crates/timeline/src/writer.rs (Writer::publish, Writer::resume), *)
(*         crates/timeline/src/cursor.rs (read_slots, latest_commit,        *)
(*         Timeline::open, Timeline::refresh), crates/timeline/src/view.rs  *)
(*         (every read bounded by the selected commit).                    *)
(*                                                                         *)
(* Leaves out: the memory mapping and remapping (every read here is a      *)
(* coherent read of the file, which is what a following reader does and    *)
(* what a settled reader's rule guarantees); a file that does not resume   *)
(* (Writer::resume returns Corrupt and Cache::writer rebuilds it, which is *)
(* a new file); partial-day records, directory slots and records as        *)
(* separate writes (one index entry per reading stands for them); the      *)
(* coarse pass; more than one reader; more than N readings.                *)
(* The model excludes accidental matches of a slot's 224-bit BLAKE3        *)
(* digest (a mixed body could in principle hash to a splice of the two      *)
(* digests); that is why SlotOutcomes and a reader's view of a slot have    *)
(* no third commit.                                                         *)
(*                                                                         *)
(* What the store detects, and what it does not claim. It detects an       *)
(* incomplete write of a commit or directory slot; a commit or directory   *)
(* slot that came from another place in the file or from another file,     *)
(* because each is bound to its place and to the file's creation value;    *)
(* and damaged bytes inside a record or a data block. It does not claim to *)
(* detect a whole valid record or data block from another file arriving at *)
(* the same offset, nor that a cache file still exists after a power loss: *)
(* a file that exists is consistent, and a missing one is rebuilt.         *)
(* Payload and record integrity is a CRC-32: accidental damage, not chosen *)
(* bytes.                                                                  *)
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
(* A slot is valid or damaged. Creation writes both slots before the file  *)
(* has its name: the initial commit and a copy of it at sequence 0. A      *)
(* damaged slot remembers the commit its bytes still mostly hold, so a     *)
(* later partial write over it can restore that commit, checksum and all.  *)
(* A slot names the session that published it.                             *)
(*                                                                         *)
(* Writer process crash: the page cache survives, a slot being written     *)
(* stays damaged. System crash: every write since the last sync reaches    *)
(* the disk or not; a changed slot may instead be damaged, and a partial   *)
(* write over a damaged slot, finished or still in progress, may restore   *)
(* what it remembers; all processes die. Resume proceeds only when the    *)
(* slots hold two consecutive valid commits, each in the slot its parity   *)
(* names, and the newer one fits and loads; it cuts the uncommitted tail   *)
(* or, when it cannot, leaves it. Otherwise it is Corrupt and the file is  *)
(* rebuilt (not modelled: a rebuild is a new file).                        *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS N, MaxCrashes, CommitBeforeSync, ReaderTrustsIndex, SingleSlot, FallBack, ResumeOverDamage

Slots == {0, 1}
Readings == 1..N
Sessions == 0..(MaxCrashes + 1)
Older == [seq |-> 0, f |-> 0, sess |-> 1, state |-> "valid"]
Damage(slot) == [slot EXCEPT !.state = "damaged"]
Restore(slot) == [slot EXCEPT !.state = "valid"]
SlotOf(seq) == IF SingleSlot THEN 0 ELSE seq % 2

VARIABLES dataC, dataD, idxC, idxD, slotC, slotD,
          wpc, wsess, wnext, wseq, wf, wslot, woverDamage,
          rpc, rsel, rsess, rseq, rslots, ri, rIdx, rData,
          crashes, restarted, crashedAfterRestart

vars == <<dataC, dataD, idxC, idxD, slotC, slotD, wpc, wsess, wnext, wseq, wf, wslot, woverDamage,
          rpc, rsel, rsess, rseq, rslots, ri, rIdx, rData, crashes, restarted, crashedAfterRestart>>
writer == <<wpc, wsess, wnext, wseq, wf, wslot, woverDamage>>
reader == <<rpc, rsel, rsess, rseq, rslots, ri, rIdx, rData>>
budgets == <<crashes, restarted, crashedAfterRestart>>

FileLen(data) == IF \E i \in Readings : data[i] /= 0
                 THEN CHOOSE i \in Readings : data[i] /= 0 /\ \A j \in Readings : data[j] /= 0 => j <= i
                 ELSE 0
Fits(slot, data) == slot.state = "valid" /\ slot.f <= FileLen(data)
Cut(data, k) == [i \in Readings |-> IF i > k THEN 0 ELSE data[i]]

SlotValues == [seq : 0..((MaxCrashes + 1) * (N + 1) + 1), f : 0..N, sess : Sessions,
               state : {"valid", "damaged"}]

TypeOK ==
    /\ dataC \in [Readings -> Sessions] /\ dataD \in [Readings -> Sessions]
    /\ idxC \in [Readings -> Sessions] /\ idxD \in [Readings -> Sessions]
    /\ slotC \in [Slots -> SlotValues] /\ slotD \in [Slots -> SlotValues]
    /\ wpc \in {"idle", "index", "sync", "slot", "slotEnd", "lateSync", "dead", "truncate"}
    /\ wnext \in 1..(N + 1) /\ wf \in 0..N /\ wslot \in Slots /\ woverDamage \in BOOLEAN
    /\ rpc \in {"absent", "slot0", "slot1", "fit", "pick", "index", "data", "checked"}
    /\ rsel \in 0..N /\ rsess \in Sessions /\ rslots \in [Slots -> SlotValues] /\ ri \in Readings
    /\ crashes \in 0..MaxCrashes /\ restarted \in BOOLEAN /\ crashedAfterRestart \in BOOLEAN

Init ==
    /\ dataC = [i \in Readings |-> 0] /\ dataD = dataC
    /\ idxC = [i \in Readings |-> 0] /\ idxD = idxC
    /\ slotC = [s \in Slots |-> IF s = SlotOf(1) THEN [seq |-> 1, f |-> 0, sess |-> 1, state |-> "valid"] ELSE Older]
    /\ slotD = slotC
    /\ wpc = "idle" /\ wsess = 1 /\ wnext = 1 /\ wseq = 1 /\ wf = 0 /\ wslot = SlotOf(1) /\ woverDamage = FALSE
    /\ rpc = "absent" /\ rsel = 0 /\ rsess = 0 /\ rseq = 0 /\ rslots = [s \in Slots |-> Older]
    /\ ri = 1 /\ rIdx = 0 /\ rData = 0
    /\ crashes = 0 /\ restarted = FALSE /\ crashedAfterRestart = FALSE

ReaderGone ==
    /\ rpc' = "absent" /\ rsel' = 0 /\ rsess' = 0 /\ rseq' = 0 /\ rslots' = [s \in Slots |-> Older]
    /\ ri' = 1 /\ rIdx' = 0 /\ rData' = 0

(* Writer::put: payload bytes appended at the file's end. *)
WriteData ==
    /\ wpc = "idle" /\ wnext <= N
    /\ dataC' = [dataC EXCEPT ![wnext] = wsess]
    /\ wpc' = "index"
    /\ UNCHANGED <<dataD, idxC, idxD, slotC, slotD, wsess, wnext, wseq, wf, wslot, woverDamage, reader, budgets>>

(* Writer::put_record and Writer::slot: the entry that points at the bytes. *)
WriteIndex ==
    /\ wpc = "index"
    /\ idxC' = [idxC EXCEPT ![wnext] = wsess]
    /\ wnext' = wnext + 1
    /\ wpc' = "idle"
    /\ UNCHANGED <<dataC, dataD, idxD, slotC, slotD, wsess, wseq, wf, wslot, woverDamage, reader, budgets>>

(* Writer::publish begins once something new was appended. *)
StartCommit ==
    /\ wpc = "idle" /\ wnext - 1 > wf
    /\ wpc' = IF CommitBeforeSync THEN "slot" ELSE "sync"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, wsess, wnext, wseq, wf, wslot, woverDamage, reader, budgets>>

(* File::sync_data: everything in the cache, slots and truncations too. *)
Sync ==
    /\ wpc \in {"sync", "lateSync"}
    /\ dataD' = dataC /\ idxD' = idxC /\ slotD' = slotC
    /\ wpc' = IF wpc = "sync" THEN "slot" ELSE "idle"
    /\ UNCHANGED <<dataC, idxC, slotC, wsess, wnext, wseq, wf, wslot, woverDamage, reader, budgets>>

(* The commit slot write starts: until it ends the slot is damaged. *)
BeginSlot ==
    /\ wpc = "slot"
    /\ wslot' = SlotOf(wseq + 1)
    /\ woverDamage' = (slotC[SlotOf(wseq + 1)].state = "damaged")
    /\ slotC' = [slotC EXCEPT ![SlotOf(wseq + 1)] = Damage(slotC[SlotOf(wseq + 1)])]
    /\ wpc' = "slotEnd"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotD, wsess, wnext, wseq, wf, reader, budgets>>

EndSlot ==
    /\ wpc = "slotEnd"
    /\ slotC' = [slotC EXCEPT ![wslot] = [seq |-> wseq + 1, f |-> wnext - 1, sess |-> wsess, state |-> "valid"]]
    /\ wseq' = wseq + 1 /\ wf' = wnext - 1
    /\ wpc' = IF CommitBeforeSync THEN "lateSync" ELSE "idle"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotD, wsess, wnext, wslot, woverDamage, reader, budgets>>

CrashCounted ==
    /\ crashes' = crashes + 1
    /\ crashedAfterRestart' = (crashedAfterRestart \/ (restarted /\ wpc = "slotEnd"))
    /\ UNCHANGED restarted

WriterCrash ==
    /\ wpc /= "dead" /\ crashes < MaxCrashes
    /\ wpc' = "dead" /\ CrashCounted
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, wsess, wnext, wseq, wf, wslot, woverDamage, reader>>

Persisted(cache, durable) ==
    {f \in [Readings -> Sessions] : \A i \in Readings : f[i] \in {cache[i], durable[i]}}
Writing(s) == wpc = "slotEnd" /\ wslot = s
SlotOutcomes(s) ==
    IF slotC[s] = slotD[s] /\ ~Writing(s) THEN {slotD[s]}
    ELSE {slotD[s], slotC[s], Damage(slotD[s]), Damage(slotC[s])}
         \cup (IF slotD[s].state = "damaged" THEN {Restore(slotD[s])} ELSE {})

SystemCrash ==
    /\ crashes < MaxCrashes
    /\ \E dd \in Persisted(dataC, dataD), id \in Persisted(idxC, idxD),
          s0 \in SlotOutcomes(0), s1 \in SlotOutcomes(1) :
           /\ dataD' = dd /\ dataC' = dd /\ idxD' = id /\ idxC' = id
           /\ slotD' = [s \in Slots |-> IF s = 0 THEN s0 ELSE s1]
           /\ slotC' = [s \in Slots |-> IF s = 0 THEN s0 ELSE s1]
    /\ wpc' = "dead" /\ CrashCounted
    /\ ReaderGone
    /\ UNCHANGED <<wsess, wnext, wseq, wf, wslot, woverDamage>>

Valid(s) == slotC[s].state = "valid"
Loads(s) == \A i \in 1..slotC[s].f : dataC[i] /= 0 /\ dataC[i] = idxC[i]
NewestValid == CHOOSE s \in Slots : Valid(s) /\ \A t \in Slots : Valid(t) => slotC[t].seq <= slotC[s].seq

(* Writer::resume: two consecutive commits in their own slots, and the     *)
(* newest fits and loads. FallBack may take any fitting slot;              *)
(* ResumeOverDamage ignores the slot rule.                                 *)
InOrder ==
    /\ \A s \in Slots : Valid(s) /\ slotC[s].seq % 2 = s
    /\ (slotC[0].seq + 1 = slotC[1].seq \/ slotC[1].seq + 1 = slotC[0].seq)

Resume ==
    /\ wpc = "dead" /\ \E s \in Slots : Valid(s)
    /\ ResumeOverDamage \/ InOrder
    /\ \E s \in Slots :
           /\ IF FallBack THEN Fits(slotC[s], dataC) ELSE s = NewestValid /\ Fits(slotC[s], dataC)
           /\ Loads(s)
           /\ wslot' = s /\ wf' = slotC[s].f /\ wseq' = slotC[s].seq
    /\ wpc' = "truncate"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, wsess, wnext, woverDamage, reader, budgets>>

(* set_len may fail on a mapped file; carry on either way. *)
ResumeTruncate ==
    /\ wpc = "truncate"
    /\ \E cut \in BOOLEAN : dataC' = IF cut THEN Cut(dataC, wf) ELSE dataC
    /\ wsess' = wsess + 1 /\ wnext' = wf + 1 /\ wpc' = "idle" /\ restarted' = TRUE
    /\ UNCHANGED <<dataD, idxC, idxD, slotC, slotD, wseq, wf, wslot, woverDamage, reader, crashes, crashedAfterRestart>>

(* Timeline::open and dropping the cursor. *)
Arrive ==
    /\ rpc = "absent"
    /\ rpc' = "slot0"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rsess, rseq, rslots, ri, rIdx, rData, budgets>>

Leave ==
    /\ rpc = "slot0"
    /\ ReaderGone
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, budgets>>

(* read_slots takes both slots in one positional read; model them apart.  *)
(* While a slot write over a damaged slot is in progress, the bytes read   *)
(* may already restore the commit the damaged slot remembers.             *)
Readable(i) ==
    {slotC[i]} \cup (IF Writing(i) /\ woverDamage THEN {Restore(slotC[i])} ELSE {})
ReadSlot(i, next) ==
    /\ \E v \in Readable(i) : rslots' = [rslots EXCEPT ![i] = v]
    /\ rpc' = next
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rsess, rseq, ri, rIdx, rData, budgets>>
ReadSlot0 == rpc = "slot0" /\ ReadSlot(0, "slot1")
ReadSlot1 == rpc = "slot1" /\ ReadSlot(1, "fit")

(* latest_commit, later than the slot read: the newest newer slot that fits now. *)
Fit ==
    /\ rpc = "fit"
    /\ LET seen == {s \in Slots : Fits(rslots[s], dataC) /\ rslots[s].seq > rseq}
       IN IF seen = {}
          THEN UNCHANGED <<rsel, rsess, rseq>>
          ELSE LET c == CHOOSE s \in seen : \A t \in seen : rslots[t].seq <= rslots[s].seq
               IN rsel' = rslots[c].f /\ rsess' = rslots[c].sess /\ rseq' = rslots[c].seq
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
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rsess, rseq, rslots, rIdx, rData, budgets>>

(* View::day_record, then View::payload: two separate reads. *)
ReadIndex ==
    /\ rpc = "index"
    /\ rIdx' = idxC[ri] /\ rpc' = "data"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rsess, rseq, rslots, ri, rData, budgets>>

ReadData ==
    /\ rpc = "data"
    /\ rData' = dataC[ri] /\ rpc' = "checked"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rsess, rseq, rslots, ri, rIdx, budgets>>

Again ==
    /\ rpc = "checked"
    /\ rpc' = "slot0"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, slotC, slotD, writer, rsel, rsess, rseq, rslots, ri, rIdx, rData, budgets>>

Next ==
    \/ WriteData \/ WriteIndex \/ StartCommit \/ Sync \/ BeginSlot \/ EndSlot
    \/ WriterCrash \/ SystemCrash \/ Resume \/ ResumeTruncate
    \/ Arrive \/ Leave \/ ReadSlot0 \/ ReadSlot1 \/ Fit \/ Pick \/ ReadIndex \/ ReadData \/ Again

Spec == Init /\ [][Next]_vars

(* Every reading a reader returns is covered by the commit it selected,   *)
(* was written for the entry it used by that commit's session or an       *)
(* earlier one, and is durable right now.                                 *)
ReaderSafe ==
    rpc = "checked" =>
        /\ ri <= rsel /\ rIdx <= rsess
        /\ rData /= 0 /\ rData = rIdx
        /\ dataD[ri] = rData /\ idxD[ri] = rIdx

(* Every slot a reader could select now is over durable data and entries. *)
SelectableDurable ==
    \A s \in Slots : Fits(slotC[s], dataC) =>
        \A i \in 1..slotC[s].f :
            /\ dataC[i] /= 0 /\ dataC[i] = idxC[i] /\ idxC[i] <= slotC[s].sess
            /\ dataD[i] = dataC[i] /\ idxD[i] = idxC[i]

(* A durable commit that fits the durable file names only durable readings. *)
DurableCommit ==
    \A s \in Slots : Fits(slotD[s], dataD) => \A i \in 1..slotD[s].f : dataD[i] /= 0 /\ dataD[i] = idxD[i]

(* After any crash the disk still holds a valid commit no older than the  *)
(* one before the writer's last, and the newest valid one fits.            *)
Recoverable ==
    /\ \E s \in Slots : slotD[s].state = "valid" /\ slotD[s].seq + 1 >= wseq
    /\ \A s \in Slots : (slotD[s].state = "valid" /\ \A t \in Slots : slotD[t].state = "valid" => slotD[t].seq <= slotD[s].seq)
                        => Fits(slotD[s], dataD)

(* When both slots survive a crash intact, they still hold two consecutive *)
(* commits, each in its own slot: a crash preserves their order. A crash   *)
(* during a slot write may leave that slot damaged, and resume then        *)
(* refuses the file; it may also leave the old slot whole, and the file    *)
(* resumes.                                                                *)
UndamagedInOrder == (wpc = "dead" /\ \A s \in Slots : Valid(s)) => InOrder

(* A resumed writer's frontier only names readings that are present. *)
ResumedFrontier == wpc = "idle" => \A i \in 1..wf : dataC[i] /= 0 /\ dataC[i] = idxC[i]

(* Reachability witness, expected to be violated: a crash during the slot  *)
(* write of a commit made after a completed resume.                        *)
NoCrashAfterRestart == ~crashedAfterRestart
=============================================================================
