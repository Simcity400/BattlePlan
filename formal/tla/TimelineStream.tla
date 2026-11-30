--------------------------- MODULE TimelineStream ---------------------------
(***************************************************************************)
(* Models: crates/timeline/src/stream.rs (StreamWriter::append_hour,       *)
(*         StreamWriter::publish, StreamWriter::resume, StreamCursor::     *)
(*         hours) over the shared file layer in crates/timeline/src/      *)
(*         file.rs.                                                        *)
(*                                                                         *)
(* Builds on TimelineCommit. The two alternating commit slots, their slot  *)
(* invariant and the rule that a resume proceeds only from two            *)
(* consecutive valid commits are the ones TimelineCommit checks, and the  *)
(* stream kind uses that code unchanged. Here they are one commit in the  *)
(* page cache and one on the disk: what a reader or a resume selects is   *)
(* the newest commit that survived, never a third. This module adds what  *)
(* the stream kind does on top: its payload is appended, each hour's      *)
(* index entry names the end of that hour's bytes and holds their         *)
(* checksum, a commit covers the payload and the index through its        *)
(* frontier, and a resume cuts the file to the committed data end and     *)
(* continues from the frontier.                                            *)
(*                                                                         *)
(* Hour i's records are payload position i; an hour with nothing appended *)
(* adds an index entry and no byte, which changes no rule here. A value   *)
(* names the writer session that wrote it, 0 is no bytes. Writes go to    *)
(* the page cache; sync makes everything written so far durable. A writer *)
(* process crash keeps the page cache; a system crash keeps any subset of *)
(* the unsynced writes and kills every process. A reader checks an hour's *)
(* bytes against the checksum in its index entry and refuses a mismatch.  *)
(*                                                                         *)
(* Leaves out: the first hour written at creation (it is an ordinary      *)
(* append here); several hours per commit beyond N; the mapping (a        *)
(* settled reader maps only what a commit that completes the stream       *)
(* covers, which is never written again); more than one reader.           *)
(*                                                                         *)
(* What the model abstracts, and so cannot show. Each hour is one payload  *)
(* token and one index token, where the code has empty hours, hours of any *)
(* length and index entries batched until publish. No transition damages a *)
(* byte already synced, so neither the integrity of the committed prefix   *)
(* nor the strength of the per-hour check is examined here; the crate's    *)
(* tests examine both. ResumeSafe speaks only of bytes after the frontier  *)
(* a resume continues from. Payload integrity is a CRC-32: accidental      *)
(* damage, not chosen bytes.                                               *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS N, MaxCrashes, CommitBeforeSync, ReaderTrustsLength, ResumeAtLength

Hours == 1..N
Sessions == 0..(MaxCrashes + 1)
Commits == [f : 0..N, sess : Sessions]

VARIABLES dataC, dataD, idxC, idxD, comC, comD,
          wpc, wsess, wnext, wf,
          rpc, rf, rsess, rh, rIdx, rData,
          crashes

vars == <<dataC, dataD, idxC, idxD, comC, comD, wpc, wsess, wnext, wf,
          rpc, rf, rsess, rh, rIdx, rData, crashes>>
writer == <<wpc, wsess, wnext, wf>>
reader == <<rpc, rf, rsess, rh, rIdx, rData>>

FileLen(data) == IF \E i \in Hours : data[i] /= 0
                 THEN CHOOSE i \in Hours : data[i] /= 0 /\ \A j \in Hours : data[j] /= 0 => j <= i
                 ELSE 0
Fits(com, data) == com.f <= FileLen(data)
Cut(data, k) == [i \in Hours |-> IF i > k THEN 0 ELSE data[i]]
Persisted(cache, durable) ==
    {f \in [Hours -> Sessions] : \A i \in Hours : f[i] \in {cache[i], durable[i]}}

TypeOK ==
    /\ dataC \in [Hours -> Sessions] /\ dataD \in [Hours -> Sessions]
    /\ idxC \in [Hours -> Sessions] /\ idxD \in [Hours -> Sessions]
    /\ comC \in Commits /\ comD \in Commits
    /\ wpc \in {"idle", "index", "sync", "commit", "lateSync", "dead", "truncate"}
    /\ wsess \in Sessions /\ wnext \in 1..(N + 1) /\ wf \in 0..N
    /\ rpc \in {"absent", "commit", "pick", "index", "data", "checked"}
    /\ rf \in 0..N /\ rsess \in Sessions /\ rh \in Hours /\ rIdx \in Sessions /\ rData \in Sessions
    /\ crashes \in 0..MaxCrashes

Init ==
    /\ dataC = [i \in Hours |-> 0] /\ dataD = dataC
    /\ idxC = [i \in Hours |-> 0] /\ idxD = idxC
    /\ comC = [f |-> 0, sess |-> 1] /\ comD = comC
    /\ wpc = "idle" /\ wsess = 1 /\ wnext = 1 /\ wf = 0
    /\ rpc = "absent" /\ rf = 0 /\ rsess = 0 /\ rh = 1 /\ rIdx = 0 /\ rData = 0
    /\ crashes = 0

ReaderGone ==
    /\ rpc' = "absent" /\ rf' = 0 /\ rsess' = 0 /\ rh' = 1 /\ rIdx' = 0 /\ rData' = 0

(* StreamWriter::append_hour: the hour's whole records at the payload's end. *)
Append ==
    /\ wpc = "idle" /\ wnext <= N
    /\ dataC' = [dataC EXCEPT ![wnext] = wsess]
    /\ wpc' = "index"
    /\ UNCHANGED <<dataD, idxC, idxD, comC, comD, wsess, wnext, wf, reader, crashes>>

(* The hour's index entry, in its fixed place, before any commit covers it. *)
Index ==
    /\ wpc = "index"
    /\ idxC' = [idxC EXCEPT ![wnext] = wsess]
    /\ wnext' = wnext + 1 /\ wpc' = "idle"
    /\ UNCHANGED <<dataC, dataD, idxD, comC, comD, wsess, wf, reader, crashes>>

(* StreamWriter::publish: payload and index, File::sync_data, then the slot. *)
StartCommit ==
    /\ wpc = "idle" /\ wnext - 1 > wf
    /\ wpc' = IF CommitBeforeSync THEN "commit" ELSE "sync"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, comC, comD, wsess, wnext, wf, reader, crashes>>

Sync ==
    /\ wpc \in {"sync", "lateSync"}
    /\ dataD' = dataC /\ idxD' = idxC /\ comD' = comC
    /\ wpc' = IF wpc = "sync" THEN "commit" ELSE "idle"
    /\ UNCHANGED <<dataC, idxC, comC, wsess, wnext, wf, reader, crashes>>

Commit ==
    /\ wpc = "commit"
    /\ comC' = [f |-> wnext - 1, sess |-> wsess]
    /\ wf' = wnext - 1
    /\ wpc' = IF CommitBeforeSync THEN "lateSync" ELSE "idle"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, comD, wsess, wnext, reader, crashes>>

WriterCrash ==
    /\ wpc /= "dead" /\ crashes < MaxCrashes
    /\ wpc' = "dead" /\ crashes' = crashes + 1
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, comC, comD, wsess, wnext, wf, reader>>

SystemCrash ==
    /\ crashes < MaxCrashes
    /\ \E dd \in Persisted(dataC, dataD), id \in Persisted(idxC, idxD), cm \in {comC, comD} :
           /\ dataC' = dd /\ dataD' = dd /\ idxC' = id /\ idxD' = id /\ comC' = cm /\ comD' = cm
    /\ wpc' = "dead" /\ crashes' = crashes + 1
    /\ ReaderGone
    /\ UNCHANGED <<wsess, wnext, wf>>

(* StreamWriter::resume: the selected commit must fit the file and its     *)
(* frontier hour must verify; then the tail past the data end is cut       *)
(* (set_len may fail; carry on either way) and appending continues at the  *)
(* frontier. ResumeAtLength continues at the file's length instead.        *)
FrontierLoads(com) == IF com.f = 0 THEN TRUE ELSE dataC[com.f] /= 0 /\ dataC[com.f] = idxC[com.f]

Resume ==
    /\ wpc = "dead" /\ Fits(comC, dataC) /\ FrontierLoads(comC)
    /\ wf' = comC.f
    /\ wnext' = IF ResumeAtLength THEN FileLen(dataC) + 1 ELSE comC.f + 1
    /\ wpc' = "truncate"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, comC, comD, wsess, reader, crashes>>

ResumeTruncate ==
    /\ wpc = "truncate"
    /\ \E cut \in BOOLEAN : dataC' = IF cut /\ ~ResumeAtLength THEN Cut(dataC, wf) ELSE dataC
    /\ wsess' = wsess + 1 /\ wpc' = "idle"
    /\ UNCHANGED <<dataD, idxC, idxD, comC, comD, wnext, wf, reader, crashes>>

(* StreamCursor::open and refresh, then hours(from, through): the newest  *)
(* commit that fits, an hour no later than its frontier, the hour's index *)
(* entry and then its bytes, each a separate read. ReaderTrustsLength     *)
(* reads as far as the file's length instead of the commit.               *)
Arrive ==
    /\ rpc = "absent" /\ rpc' = "commit"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, comC, comD, writer, rf, rsess, rh, rIdx, rData, crashes>>

Leave ==
    /\ rpc = "commit" /\ ReaderGone
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, comC, comD, writer, crashes>>

ReadCommit ==
    /\ rpc = "commit"
    /\ IF Fits(comC, dataC) /\ comC.f >= rf
       THEN rf' = comC.f /\ rsess' = comC.sess
       ELSE UNCHANGED <<rf, rsess>>
    /\ rpc' = "pick"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, comC, comD, writer, rh, rIdx, rData, crashes>>

Reach == IF ReaderTrustsLength THEN FileLen(dataC) ELSE rf

Pick ==
    /\ rpc = "pick"
    /\ IF Reach = 0
       THEN rpc' = "commit" /\ UNCHANGED rh
       ELSE \E h \in 1..Reach : rh' = h /\ rpc' = "index"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, comC, comD, writer, rf, rsess, rIdx, rData, crashes>>

ReadIndex ==
    /\ rpc = "index"
    /\ rIdx' = idxC[rh] /\ rpc' = "data"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, comC, comD, writer, rf, rsess, rh, rData, crashes>>

ReadData ==
    /\ rpc = "data"
    /\ rData' = dataC[rh]
    /\ rpc' = IF dataC[rh] /= 0 /\ dataC[rh] = rIdx THEN "checked" ELSE "commit"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, comC, comD, writer, rf, rsess, rh, rIdx, crashes>>

Again ==
    /\ rpc = "checked" /\ rpc' = "commit"
    /\ UNCHANGED <<dataC, dataD, idxC, idxD, comC, comD, writer, rf, rsess, rh, rIdx, rData, crashes>>

Next ==
    \/ Append \/ Index \/ StartCommit \/ Sync \/ Commit
    \/ WriterCrash \/ SystemCrash \/ Resume \/ ResumeTruncate
    \/ Arrive \/ Leave \/ ReadCommit \/ Pick \/ ReadIndex \/ ReadData \/ Again

Spec == Init /\ [][Next]_vars

(* A reader never returns a byte past a commit it has verified: the hour  *)
(* it returns is covered by the commit it selected, was written by that    *)
(* commit's session or an earlier one, and is durable now.                 *)
ReaderSafe ==
    rpc = "checked" =>
        /\ rh <= rf /\ rIdx <= rsess
        /\ dataD[rh] = rData /\ idxD[rh] = rIdx

(* Every commit a reader could select now covers durable bytes and         *)
(* entries that agree.                                                     *)
SelectableDurable ==
    Fits(comC, dataC) =>
        \A i \in 1..comC.f :
            /\ dataC[i] /= 0 /\ dataC[i] = idxC[i] /\ idxC[i] <= comC.sess
            /\ dataD[i] = dataC[i] /\ idxD[i] = idxC[i]

(* Resume never continues over bytes it did not commit: between the        *)
(* frontier it resumed from and where it appends next, every byte is this  *)
(* session's own.                                                          *)
ResumeSafe ==
    wpc \in {"idle", "index", "sync", "commit", "lateSync"} =>
        \A i \in (wf + 1)..(wnext - 1) : dataC[i] = wsess
(* Reachability witness, expected to be violated: a session that resumed *)
(* after a crash publishes a commit, so the correct configuration's pass  *)
(* covers resumes and the commits that follow them.                       *)
NoResumedCommit == comC.sess < 2
=============================================================================
