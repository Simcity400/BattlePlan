--------------------------- MODULE BakePublication ---------------------------
(***************************************************************************)
(* Models: crates/bake/src/lib.rs (Publication, publish_job, bake, rebake, *)
(* rebake_with), crates/bake/src/drive.rs (produce, finish, rebuild), the  *)
(* manifest files of crates/dataset/src/store.rs (write_manifest,          *)
(* displace_manifest, take_back_manifest, settle_manifest, manifest_for)   *)
(* and the unit files of crates/timeline (Cache::writer, open, discard).   *)
(*                                                                         *)
(* One recording identity and branch id with two chains of segments (a     *)
(* changed join choice). A unit key holds the chain (dataset::cache_key),  *)
(* so each chain's units are their own files; the manifest and its         *)
(* displaced copy are one file each per branch id. A unit is Files files   *)
(* (an hour file and its level files), each absent, whole or damaged, as   *)
(* the store's models describe them: a commit is atomic, a kill leaves the *)
(* last one. A partial file is folded into absent: only a damaged file is  *)
(* ever removed, so no rule here tells the two apart. A writer holds the   *)
(* unit's writer lock; a reader's presence lock makes every removal refuse.*)
(*                                                                         *)
(* Procs slots run a bake of either chain, or the app's rebake of a unit   *)
(* it found damaged, interleaved freely: nothing keeps them apart beyond   *)
(* the per-file locks (the app starts a bake process per branch id it      *)
(* shows, the command line or a second app start more, a rebake runs in    *)
(* the app's pool). Each manifest operation is a step and a kill may fall  *)
(* between any two; an I/O error there ends the run as a kill does. One    *)
(* reader, standing for all, asks manifest_for for a chain, holds units by *)
(* the keys of the manifest it was handed, and starts a rebake of a held   *)
(* unit whose checksums fail.                                              *)
(*                                                                         *)
(* Abstracted, soundly: contents are tokens (the store's checksums turn    *)
(* damage into a refusal; its models check that); a unit's writing is one  *)
(* step to any later state of its files, which covers a kill between its   *)
(* commits; a job is one unit, and the code's joint settling of a job is   *)
(* one order the model explores; a process runs its units one at a time.   *)
(* Eviction, other branches and content variants are left out.             *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS Chains, Units, Procs, Files, MaxRuns, MaxKills, MaxDamage,
          ByBranchOnly, PublishBeforeVerify, SettleAtPublish,
          RebakeIgnoresReaders, FreshPublicationPerJob, VerifyFirstFileOnly

FileIds == 1..Files
None == "none"
States == {"absent", "whole", "damaged"}
Checked == IF VerifyFirstFileOnly THEN {1} ELSE FileIds
Symmetry == {x @@ y @@ z : x \in Permutations(Chains), y \in Permutations(Units), z \in Permutations(Procs)}

VARIABLES
    file,       \* file[c][u][f]: the store's view of each unit file
    lock,       \* lock[c][u]: the process holding the unit's writer lock, or None
    manifest,   \* the chain branch-N.manifest names, or None
    displaced,  \* the chain branch-N.displaced names, or None
    proc,       \* each process: program counter, unit, outcome, Publication state
    rChain, rMan, rHeld,   \* the reader: chain asked for, manifest handed, units held
    verified,   \* ghost: chains of which some run has verified a unit whole
    flaw,       \* ghost: a check passed a unit while one of its files was not whole
    safe,       \* ghost: chains whose complete bake is published and not yet superseded
    relit,      \* ghost: a run put back in place the chain it had taken back
    scar, recovered, runs, kills, damages

vars == <<file, lock, manifest, displaced, proc, rChain, rMan, rHeld,
          verified, flaw, safe, relit, scar, recovered, runs, kills, damages>>
reader == <<rChain, rMan, rHeld>>
budget == <<runs, kills, damages>>
ghosts == <<verified, flaw, safe, relit, scar, recovered>>

Idle == [pc |-> "off", kind |-> "bake", ch |-> None, cur |-> None, out |-> "none",
         todo |-> {}, missed |-> FALSE, wrote |-> FALSE, trusted |-> FALSE, again |-> FALSE,
         written |-> FALSE, bad |-> FALSE, tookBack |-> FALSE]

TypeOK ==
    /\ file \in [Chains -> [Units -> [FileIds -> States]]]
    /\ lock \in [Chains -> [Units -> Procs \cup {None}]]
    /\ manifest \in Chains \cup {None} /\ displaced \in Chains \cup {None}
    /\ \A p \in Procs : proc[p].pc \in {"off", "discard", "acquire", "write", "verify", "settle",
                                        "tb1", "tb2", "d1", "d2", "finish"}
    /\ rChain \in Chains /\ rMan \in Chains \cup {None} /\ rHeld \subseteq Units

Init ==
    /\ file = [c \in Chains |-> [u \in Units |-> [f \in FileIds |-> "absent"]]]
    /\ lock = [c \in Chains |-> [u \in Units |-> None]]
    /\ manifest = None /\ displaced = None
    /\ proc = [p \in Procs |-> Idle]
    /\ rChain \in Chains /\ rMan = None /\ rHeld = {}
    /\ verified = {} /\ flaw = FALSE /\ safe = {} /\ relit = FALSE
    /\ scar = FALSE /\ recovered = FALSE /\ runs = 0 /\ kills = 0 /\ damages = 0

Held(c, u) == rMan = c /\ u \in rHeld
Damaged(c, u) == \E f \in FileIds : file[c][u][f] = "damaged"
Opens(c, u) == file[c][u][1] /= "absent"
Gone(c, u) == [file EXCEPT ![c][u] = [f \in FileIds |-> "absent"]]
Unlock(p) == lock' = [lock EXCEPT ![proc[p].ch][proc[p].cur] = None]
Set(p, r) == proc' = [proc EXCEPT ![p] = r]

(* After a unit settles: a stop or failure ends the run (finish does      *)
(* nothing), a rebake ends, a bake takes any unit left; a Skipped unit     *)
(* counts as finished but is missed.                                       *)
Then(r) == LET m == r.missed \/ r.out \notin {"none", "baked"} IN
           IF r.kind = "rebake" \/ r.out = "ended" THEN {Idle}
           ELSE IF r.todo = {} THEN {[r EXCEPT !.pc = "finish", !.cur = None, !.out = "none", !.missed = m]}
           ELSE {[r EXCEPT !.pc = "acquire", !.cur = u, !.todo = @ \ {u}, !.out = "none", !.missed = m,
                           !.again = FALSE] : u \in r.todo}
Go(p, r) == \E n \in Then(r) : Set(p, n)

(* dataset::manifest_for: the branch's manifest, and only for the chain it *)
(* was baked from. ByBranchOnly is the lookup by branch id alone.          *)
ManifestFor(c) == IF ByBranchOnly \/ manifest = c THEN manifest ELSE None

(* bake::bake: trusted when the manifest was this chain's at the start.    *)
Start(p, c) ==
    /\ proc[p].pc = "off" /\ runs < MaxRuns
    /\ Go(p, [Idle EXCEPT !.ch = c, !.todo = Units, !.trusted = (manifest = c)])
    /\ runs' = runs + 1
    /\ UNCHANGED <<file, lock, manifest, displaced, reader, ghosts, kills, damages>>

(* A read of a held unit is refused by its checksums (dataset::Failure::  *)
(* Damaged) and the app runs bake::rebake of it under its own joins.      *)
StartRebake(p, u) ==
    /\ proc[p].pc = "off" /\ runs < MaxRuns /\ u \in rHeld /\ Damaged(rMan, u)
    /\ Set(p, [Idle EXCEPT !.pc = "discard", !.kind = "rebake", !.ch = rChain, !.cur = u, !.again = TRUE])
    /\ runs' = runs + 1
    /\ UNCHANGED <<file, lock, manifest, displaced, reader, ghosts, kills, damages>>

(* rebake_with: Cache::discard refuses while a writer or a reader holds    *)
(* the file, and the refusal is reported as Skipped(ReadersPresent).       *)
Discard(p) ==
    LET c == proc[p].ch  u == proc[p].cur IN
    /\ proc[p].pc = "discard"
    /\ IF lock[c][u] /= None \/ (Held(c, u) /\ ~RebakeIgnoresReaders)
       THEN Set(p, [proc[p] EXCEPT !.pc = "settle", !.out = "held"]) /\ UNCHANGED file
       ELSE Set(p, [proc[p] EXCEPT !.pc = "acquire"]) /\ file' = Gone(c, u)
    /\ UNCHANGED <<lock, manifest, displaced, reader, ghosts, budget>>

(* drive::acquire through Cache::writer: another writer is WriterBusy; a   *)
(* resume may diagnose damage, whose removal refuses while held.           *)
Acquire(p) ==
    LET c == proc[p].ch  u == proc[p].cur  r == [proc[p] EXCEPT !.pc = "write", !.wrote = FALSE] IN
    /\ proc[p].pc = "acquire"
    /\ IF lock[c][u] /= None
       THEN Set(p, [proc[p] EXCEPT !.pc = "settle", !.out = "busy"]) /\ UNCHANGED <<file, lock>>
       ELSE \/ Set(p, r) /\ lock' = [lock EXCEPT ![c][u] = p] /\ UNCHANGED file
            \/ /\ Damaged(c, u)
               /\ IF Held(c, u)
                  THEN Set(p, [proc[p] EXCEPT !.pc = "settle", !.out = "held"]) /\ UNCHANGED <<file, lock>>
                  ELSE Set(p, r) /\ lock' = [lock EXCEPT ![c][u] = p] /\ file' = Gone(c, u)
    /\ UNCHANGED <<manifest, displaced, reader, ghosts, budget>>

(* drive::produce: absent files may be written whole; the unit goes to    *)
(* its check once the files it completes (Checked) are, or it ends.        *)
Write(p) ==
    LET c == proc[p].ch  u == proc[p].cur  r == proc[p] IN
    /\ r.pc = "write"
    /\ \E g \in [FileIds -> States] :
          /\ \A f \in FileIds : g[f] = file[c][u][f] \/ (file[c][u][f] = "absent" /\ g[f] = "whole")
          /\ file' = [file EXCEPT ![c][u] = g]
          /\ \/ /\ \A f \in Checked : g[f] /= "absent"
                /\ Set(p, [r EXCEPT !.pc = "verify", !.wrote = (r.wrote \/ g /= file[c][u])]) /\ UNCHANGED lock
             \/ Set(p, [r EXCEPT !.pc = "settle", !.out = "ended"]) /\ Unlock(p)
    /\ UNCHANGED <<manifest, displaced, reader, ghosts, budget>>

(* drive::finish: a trusted run closes an unwritten complete unit         *)
(* unchecked; otherwise a failed scan removes the files (refused while     *)
(* held) and rebuilds once, then Skipped(Corrupt); a rebake is the rebuild.*)
Verify(p) ==
    LET c == proc[p].ch  u == proc[p].cur  r == proc[p] IN
    /\ r.pc = "verify"
    /\ Unlock(p)
    /\ IF ~r.wrote /\ r.trusted /\ ~r.again
       THEN Set(p, [r EXCEPT !.pc = "settle", !.out = "baked"]) /\ UNCHANGED <<file, verified, flaw>>
       ELSE IF \A f \in Checked : file[c][u][f] = "whole"
       THEN /\ Set(p, [r EXCEPT !.pc = "settle", !.out = "baked"])
            /\ verified' = verified \cup {c} /\ flaw' = (flaw \/ \E f \in FileIds : file[c][u][f] /= "whole")
            /\ UNCHANGED file
       ELSE IF Held(c, u)
       THEN Set(p, [r EXCEPT !.pc = "settle", !.out = "held"]) /\ UNCHANGED <<file, verified, flaw>>
       ELSE /\ Set(p, IF r.again THEN [r EXCEPT !.pc = "settle", !.out = "corrupt"]
                      ELSE [r EXCEPT !.pc = "acquire", !.again = TRUE])
            /\ file' = Gone(c, u) /\ UNCHANGED <<verified, flaw>>
    /\ UNCHANGED <<manifest, displaced, reader, safe, relit, scar, recovered, budget>>

(* Publication::settle, under its lock: held damage takes the chain back   *)
(* for the rest of the run; else the first baked unit that opens publishes.*)
Settle(p) ==
    LET r0 == proc[p]  c == r0.ch
        r == IF FreshPublicationPerJob THEN [r0 EXCEPT !.written = FALSE, !.bad = FALSE] ELSE r0 IN
    /\ r.pc = "settle"
    /\ IF r.out = "held"
       THEN Set(p, [r EXCEPT !.pc = "tb1", !.bad = TRUE, !.written = FALSE])
       ELSE IF ~r.bad /\ ~r.written /\ (r.out = "baked" \/ PublishBeforeVerify) /\ Opens(c, r.cur)
       THEN Set(p, [r EXCEPT !.pc = "d1"])
       ELSE Go(p, r)
    /\ UNCHANGED <<file, lock, manifest, displaced, reader, ghosts, budget>>

(* take_back_manifest: remove the manifest if it names this chain; then    *)
(* rename the displaced copy, whatever it names, over the manifest.        *)
TakeBackRemove(p) ==
    /\ proc[p].pc = "tb1"
    /\ manifest' = IF manifest = proc[p].ch THEN None ELSE manifest
    /\ safe' = IF manifest = proc[p].ch THEN safe \ {proc[p].ch} ELSE safe
    /\ Set(p, [proc[p] EXCEPT !.pc = "tb2"])
    /\ UNCHANGED <<file, lock, displaced, reader, verified, flaw, relit, scar, recovered, budget>>

TakeBackRestore(p) ==
    /\ proc[p].pc = "tb2"
    /\ IF displaced /= None
       THEN manifest' = displaced /\ displaced' = None /\ relit' = (relit \/ displaced = proc[p].ch)
       ELSE UNCHANGED <<manifest, displaced, relit>>
    /\ Go(p, [proc[p] EXCEPT !.tookBack = TRUE])
    /\ UNCHANGED <<file, lock, reader, verified, flaw, safe, scar, recovered, budget>>

(* displace_manifest: copy another chain's manifest aside.                 *)
Displace(p) ==
    /\ proc[p].pc = "d1"
    /\ displaced' = IF manifest \notin {None, proc[p].ch} THEN manifest ELSE displaced
    /\ Set(p, [proc[p] EXCEPT !.pc = "d2"])
    /\ UNCHANGED <<file, lock, manifest, reader, ghosts, budget>>

(* write_manifest: a temporary file renamed over the manifest.             *)
(* SettleAtPublish removes the displaced copy here instead of at finish.   *)
Publish(p) ==
    /\ proc[p].pc = "d2"
    /\ manifest' = proc[p].ch /\ relit' = (relit \/ proc[p].tookBack)
    /\ displaced' = IF SettleAtPublish THEN None ELSE displaced
    /\ Go(p, [proc[p] EXCEPT !.written = TRUE])
    /\ UNCHANGED <<file, lock, reader, verified, flaw, safe, scar, recovered, budget>>

(* Publication::finish on Ended::Complete: settle_manifest removes the     *)
(* displaced copy. A clean bake, one that baked every unit itself,         *)
(* supersedes the earlier complete bake.                                   *)
Finish(p) ==
    LET r == proc[p]  c == r.ch  clean == r.written /\ ~r.bad /\ ~r.missed IN
    /\ r.pc = "finish"
    /\ displaced' = IF r.written /\ ~r.bad THEN None ELSE displaced
    /\ safe' = IF clean THEN (IF manifest = c THEN {c} ELSE {}) ELSE safe
    /\ recovered' = (recovered \/ (clean /\ manifest = c /\ scar))
    /\ Set(p, Idle)
    /\ UNCHANGED <<file, lock, manifest, reader, verified, flaw, relit, scar, budget>>

(* A kill between any two file operations; the system frees its locks.    *)
Kill(p) ==
    /\ proc[p].pc /= "off" /\ kills < MaxKills
    /\ Set(p, Idle)
    /\ lock' = [c \in Chains |-> [u \in Units |-> IF lock[c][u] = p THEN None ELSE lock[c][u]]]
    /\ scar' = (scar \/ proc[p].pc \in {"verify", "d2", "tb2"})
    /\ kills' = kills + 1
    /\ UNCHANGED <<file, manifest, displaced, reader, verified, flaw, safe, relit, recovered, runs, damages>>

Damage(c, u, f) ==
    /\ file[c][u][f] = "whole" /\ damages < MaxDamage
    /\ file' = [file EXCEPT ![c][u][f] = "damaged"] /\ damages' = damages + 1
    /\ UNCHANGED <<lock, manifest, displaced, proc, reader, ghosts, runs, kills>>

(* The reader: a new store per ask; units held until closed or re-asked. *)
Ask(c) ==
    /\ rChain' = c /\ rMan' = ManifestFor(c) /\ rHeld' = {}
    /\ UNCHANGED <<file, lock, manifest, displaced, proc, ghosts, budget>>

Open(u) ==
    /\ rMan /= None /\ u \notin rHeld /\ Opens(rMan, u) /\ rHeld' = rHeld \cup {u}
    /\ UNCHANGED <<file, lock, manifest, displaced, proc, rChain, rMan, ghosts, budget>>

Close(u) ==
    /\ u \in rHeld /\ rHeld' = rHeld \ {u}
    /\ UNCHANGED <<file, lock, manifest, displaced, proc, rChain, rMan, ghosts, budget>>

Next ==
    \/ \E p \in Procs : \/ \E c \in Chains : Start(p, c)
                        \/ \E u \in Units : StartRebake(p, u)
                        \/ Discard(p) \/ Acquire(p) \/ Write(p) \/ Verify(p) \/ Settle(p)
                        \/ TakeBackRemove(p) \/ TakeBackRestore(p) \/ Displace(p) \/ Publish(p)
                        \/ Finish(p) \/ Kill(p)
    \/ \E c \in Chains, u \in Units, f \in FileIds : Damage(c, u, f)
    \/ \E c \in Chains : Ask(c)
    \/ \E u \in Units : Open(u) \/ Close(u)

Spec == Init /\ [][Next]_vars

(* 2. A reader is handed only its chain's manifest and keys units by it   *)
(* (store.rs manifest_for; facts_tests a_bake_under_other_joins_...).      *)
ManifestSpeaksForItsChain == rMan \in {None, rChain}

(* 1. A manifest is on disk only after a run verified a unit of its chain *)
(* (lib.rs Publication::settle; review_tests completed_resume_verifies_...).*)
PublishedOnlyAfterVerify == manifest /= None => manifest \in verified

(* 1. A check passes a unit only when every one of its files is whole     *)
(* (drive.rs finish: scan_chain against the committed frontier).           *)
VerifiedIsWhole == ~flaw

(* 3. A complete published bake stays on disk, as manifest or displaced   *)
(* copy, until a later bake bakes every unit cleanly or a run takes it     *)
(* back for damage (store.rs displace/take_back/settle_manifest;           *)
(* review_tests a_displaced_manifest_comes_back_when_its_successor_...).   *)
EarlierCompleteKept == \A c \in safe : manifest = c \/ displaced = c

(* 4. A held unit is never removed (timeline remove_locked; lib.rs        *)
(* rebake_with; review_tests held_damaged_unit_is_not_reported_rebuilt).   *)
HeldNotRemoved == \A u \in rHeld : Opens(rMan, u)

(* 4. A run that took its chain back for held damage puts nothing naming  *)
(* that chain back in place (lib.rs settle; review_tests damage_found_     *)
(* after_publication_...: "no manifest names B").                          *)
TakenBackStaysDown == ~relit

(* 5. Witness: after a kill mid-check or mid-publication a fresh bake     *)
(* bakes every unit and publishes, with no manual step.                    *)
NoRecoveryAfterKill == ~recovered
=============================================================================
