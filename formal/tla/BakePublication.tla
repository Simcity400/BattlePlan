--------------------------- MODULE BakePublication ---------------------------
(***************************************************************************)
(* Models: crates/bake/src/lib.rs (plan_units, Publication, publish_job,   *)
(* bake), drive.rs and streams.rs (run_lanes, finish, discard), the        *)
(* manifests and dataset::discard_unit of crates/dataset/src/store.rs      *)
(* (write_manifest, take_back_manifest, published) and the unit files of   *)
(* crates/timeline (Cache::writer, open, discard, discard_stream).         *)
(*                                                                         *)
(* One recording identity and branch id with two chains of segments (a     *)
(* changed join choice). A unit key holds the chain, and so does a         *)
(* manifest's file name: each chain has its own manifest, published by a   *)
(* temporary file and a rename, and taken back by removing it. A unit is   *)
(* Files files that are whole only together (a chain file; a chain file    *)
(* with an hour stream and its level files; or the streams alone); each is *)
(* absent, whole or damaged, as the store's models describe them (a commit *)
(* is atomic, a kill leaves the last one; a partial file is folded into    *)
(* absent: only a damaged file is ever removed by a bake). File 1 is the   *)
(* one a unit's "held" check opens. A unit's hours and days are written    *)
(* together, so a file has no pass. A writer holds the unit's writer lock; *)
(* a reader's presence lock on a file makes that file's removal refuse.    *)
(*                                                                         *)
(* Procs slots run a bake of either chain, or the app's discard of a unit  *)
(* its reader found damaged, interleaved freely: nothing keeps them apart  *)
(* beyond the per-file locks. The bake is the one writer of units; a       *)
(* discard only removes files, and the next bake finds the unit not whole. *)
(* A kill may fall between any two steps; an I/O error there ends the run  *)
(* as a kill does. One reader, standing for all, asks for a chain's        *)
(* manifest, holds files of the units of the manifest it was handed, and   *)
(* starts a discard of a held unit whose checksums fail.                   *)
(*                                                                         *)
(* Abstracted, soundly: contents are tokens (the store's checksums turn    *)
(* damage into a refusal; its models check that); a unit's writing is one  *)
(* step to any later state of its files, which covers a kill between its   *)
(* commits; a job is one unit, and the code's joint settling of a job is   *)
(* one order the model explores; a process runs its units one at a time.   *)
(* A dataset withheld for its fold's fault ends its units unbaked, which   *)
(* is a unit that ends without being verified, already one of the model's *)
(* behaviours; no invariant here speaks of it.                             *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS Chains, Units, Procs, Files, MaxRuns, MaxKills, MaxDamage,
          ByBranchOnly, PublishBeforeVerify, SharedManifest, PresentWithoutManifest,
          DiscardIgnoresReaders, FreshPublicationPerJob, VerifyFirstFileOnly

FileIds == 1..Files
None == "none"
States == {"absent", "whole", "damaged"}
Checked == IF VerifyFirstFileOnly THEN {1} ELSE FileIds
Symmetry == {x @@ y @@ z : x \in Permutations(Chains), y \in Permutations(Units), z \in Permutations(Procs)}

VARIABLES
    file,       \* file[c][u][f]: the store's view of each unit file
    lock,       \* lock[c][u]: the process holding the unit's writer lock, or None
    published,  \* the chains whose manifest file is on disk
    proc,       \* each process: program counter, unit, outcome, Publication state
    rChain, rMan, rHeld,   \* the reader: chain asked for, manifest handed, files held
    verified,   \* ghost: chains of which some run has verified a unit whole
    flaw,       \* ghost: a unit counted baked while one of its files was not whole
    safe,       \* ghost: chains whose complete bake is published and not taken back
    relit,      \* ghost: a run published the chain it had taken back
    scar, recovered, runs, kills, damages

vars == <<file, lock, published, proc, rChain, rMan, rHeld,
          verified, flaw, safe, relit, scar, recovered, runs, kills, damages>>
reader == <<rChain, rMan, rHeld>>
budget == <<runs, kills, damages>>
ghosts == <<verified, flaw, safe, relit, scar, recovered>>

Idle == [pc |-> "off", kind |-> "bake", ch |-> None, cur |-> None, out |-> "none", todo |-> {},
         missed |-> FALSE, known |-> FALSE, plan |-> {}, pres |-> {}, scn |-> {}, again |-> FALSE, written |-> FALSE,
         bad |-> FALSE, tookBack |-> FALSE, left |-> {}, refused |-> FALSE, why |-> "none"]

TypeOK ==
    /\ file \in [Chains -> [Units -> [FileIds -> States]]]
    /\ lock \in [Chains -> [Units -> Procs \cup {None}]]
    /\ published \subseteq Chains
    /\ rChain \in Chains /\ rMan \in Chains \cup {None} /\ rHeld \subseteq (Units \X FileIds)

Init ==
    /\ file = [c \in Chains |-> [u \in Units |-> [f \in FileIds |-> "absent"]]]
    /\ lock = [c \in Chains |-> [u \in Units |-> None]]
    /\ published = {}
    /\ proc = [p \in Procs |-> Idle]
    /\ rChain \in Chains /\ rMan = None /\ rHeld = {}
    /\ verified = {} /\ flaw = FALSE /\ safe = {} /\ relit = FALSE
    /\ scar = FALSE /\ recovered = FALSE /\ runs = 0 /\ kills = 0 /\ damages = 0

HeldFile(c, u, f) == rMan = c /\ <<u, f>> \in rHeld
Whole(c, u) == \A f \in FileIds : file[c][u][f] = "whole"
Opens(c, u) == file[c][u][1] /= "absent"
Unlock(p) == lock' = [lock EXCEPT ![proc[p].ch][proc[p].cur] = None]
Set(p, r) == proc' = [proc EXCEPT ![p] = r]

(* After a unit settles: a stop or failure ends the run, else the bake     *)
(* takes any unit left; a Skipped unit is missed (Ended::Skipped). A unit  *)
(* the plan decided goes straight to settling: present (no file is         *)
(* touched) or, scanned with no manifest for its chain, baked.             *)
Then(r) == LET m == r.missed \/ r.out \notin {"none", "baked", "present"} IN
           IF r.out = "ended" THEN {Idle}
           ELSE IF r.todo = {} THEN {[r EXCEPT !.pc = "finish", !.cur = None, !.out = "none", !.missed = m]}
           ELSE {[r EXCEPT !.pc = IF u \in r.pres \cup r.scn THEN "settle" ELSE "acquire", !.cur = u, !.todo = @ \ {u},
                           !.out = IF u \in r.pres THEN "present" ELSE IF u \in r.scn THEN "baked" ELSE "none",
                           !.pres = @ \ {u}, !.scn = @ \ {u}, !.missed = m, !.again = FALSE] : u \in r.todo}
Go(p, r) == \E n \in Then(r) : Set(p, n)

(* dataset::published opens the one file named for the chain and its span. *)
(* ByBranchOnly stands for a lookup by branch id alone, which may hand any *)
(* chain's.                                                                *)
Handed(c) == IF ByBranchOnly THEN (IF published = {} THEN {None} ELSE published)
             ELSE IF c \in published THEN {c} ELSE {None}

(* bake::bake: asks once whether its chain is published, then plans.       *)
Start(p, c) ==
    /\ proc[p].pc = "off" /\ runs < MaxRuns
    /\ Set(p, [Idle EXCEPT !.pc = "plan", !.ch = c, !.todo = Units, !.plan = Units, !.known = c \in published])
    /\ runs' = runs + 1
    /\ UNCHANGED <<file, lock, published, reader, ghosts, kills, damages>>

(* bake::plan_units, one unit at a time, before any job: a unit whose      *)
(* files all open complete in hours and days (header reads, which a        *)
(* damaged payload passes and a damaged header fails) is present when the  *)
(* chain's manifest was found; with none it is scanned, and counts as      *)
(* baked only if its files check. PresentWithoutManifest skips that scan.  *)
(* Any other unit is folded.                                               *)
Checks(c, u) == \A f \in FileIds : file[c][u][f] = "whole"
Plan(p) ==
    LET r == proc[p]  c == r.ch IN
    /\ r.pc = "plan"
    /\ IF r.plan = {}
       THEN Go(p, [r EXCEPT !.known = FALSE]) /\ UNCHANGED verified
       ELSE \E u \in r.plan, complete \in BOOLEAN :
              LET scanned == complete /\ ~r.known /\ (PresentWithoutManifest \/ Checks(c, u)) IN
              /\ complete => \A f \in FileIds : file[c][u][f] /= "absent"
              /\ ~complete => \E f \in FileIds : file[c][u][f] /= "whole"
              /\ Set(p, [r EXCEPT !.plan = @ \ {u}, !.pres = IF complete /\ r.known THEN @ \cup {u} ELSE @,
                                  !.scn = IF scanned THEN @ \cup {u} ELSE @])
              /\ verified' = IF scanned /\ ~PresentWithoutManifest THEN verified \cup {c} ELSE verified
    /\ UNCHANGED <<file, lock, published, reader, flaw, safe, relit, scar, recovered, budget>>

(* The app, after a read of a held file is refused by its checksums        *)
(* (Failure::Damaged), releases its own readers of that unit (other        *)
(* readers may still hold files of it) and calls dataset::discard_unit for *)
(* the chain of the store it reads.                                        *)
StartDiscard(p, u) ==
    /\ proc[p].pc = "off" /\ runs < MaxRuns
    /\ \E f \in FileIds : <<u, f>> \in rHeld /\ rMan /= None /\ file[rMan][u][f] = "damaged"
    /\ \E release \in BOOLEAN : rHeld' = IF release THEN {uf \in rHeld : uf[1] /= u} ELSE rHeld
    /\ Set(p, [Idle EXCEPT !.pc = "rm", !.kind = "discard", !.ch = rMan, !.cur = u, !.left = FileIds, !.why = "discard"])
    /\ runs' = runs + 1
    /\ UNCHANGED <<file, lock, published, rChain, rMan, ghosts, kills, damages>>

(* Cache::discard and discard_stream, one file at a time in key order: a    *)
(* writer or a reader on a file refuses that file. discard_unit goes on    *)
(* past a refusal and ends, removing nothing else and publishing nothing.  *)
(* In the bake's removal after a failed check the chain file's refusal     *)
(* ends it and a stream's does not, so either may follow; a refusal is     *)
(* Skipped(ReadersPresent), and a whole removal rebuilds once, then        *)
(* Skipped(Corrupt). DiscardIgnoresReaders removes a held file.            *)
Remove(p) ==
    LET c == proc[p].ch  u == proc[p].cur  r == proc[p]  f == CHOOSE g \in r.left : \A h \in r.left : g <= h IN
    /\ r.pc = "rm"
    /\ IF r.left = {}
       THEN /\ Set(p, IF r.why = "discard" THEN Idle
                      ELSE IF r.refused THEN [r EXCEPT !.pc = "settle", !.out = "held"]
                      ELSE IF r.again THEN [r EXCEPT !.pc = "settle", !.out = "corrupt"]
                      ELSE [r EXCEPT !.pc = "acquire", !.again = TRUE])
            /\ UNCHANGED file
       ELSE IF lock[c][u] /= None \/ (HeldFile(c, u, f) /\ ~(DiscardIgnoresReaders /\ r.why = "discard"))
       THEN /\ \E stop \in IF r.why = "discard" THEN {FALSE} ELSE BOOLEAN : Set(p, [r EXCEPT !.left = IF stop THEN {} ELSE @ \ {f}, !.refused = TRUE])
            /\ UNCHANGED file
       ELSE /\ Set(p, [r EXCEPT !.left = @ \ {f}])
            /\ file' = [file EXCEPT ![c][u][f] = "absent"]
    /\ UNCHANGED <<lock, published, reader, ghosts, budget>>

(* Cache::writer and stream_writer: another writer is WriterBusy; a resume  *)
(* may diagnose a damaged file, whose removal refuses while that file is   *)
(* held.                                                                   *)
Acquire(p) ==
    LET c == proc[p].ch  u == proc[p].cur  r == [proc[p] EXCEPT !.pc = "write"]
        bad == {f \in FileIds : file[c][u][f] = "damaged"} IN
    /\ proc[p].pc = "acquire"
    /\ IF lock[c][u] /= None
       THEN Set(p, [proc[p] EXCEPT !.pc = "settle", !.out = "busy"]) /\ UNCHANGED <<file, lock>>
       ELSE \/ Set(p, r) /\ lock' = [lock EXCEPT ![c][u] = p] /\ UNCHANGED file
            \/ /\ bad /= {}
               /\ IF \E f \in bad : HeldFile(c, u, f)
                  THEN Set(p, [proc[p] EXCEPT !.pc = "settle", !.out = "held"]) /\ UNCHANGED <<file, lock>>
                  ELSE /\ Set(p, r) /\ lock' = [lock EXCEPT ![c][u] = p]
                       /\ file' = [file EXCEPT ![c][u] = [f \in FileIds |-> IF f \in bad THEN "absent" ELSE @[f]]]
    /\ UNCHANGED <<published, reader, ghosts, budget>>

(* drive::run_lanes: absent files may be written whole, hours and days     *)
(* together; the unit goes to its check once the files it completes        *)
(* (Checked) are, or it ends (a stop, a failure, or its fold's fault,      *)
(* which ends every file of the unit at the same hour).                    *)
Write(p) ==
    LET c == proc[p].ch  u == proc[p].cur  r == proc[p] IN
    /\ r.pc = "write"
    /\ \E g \in [FileIds -> States] :
          /\ \A f \in FileIds : g[f] = file[c][u][f] \/ (file[c][u][f] = "absent" /\ g[f] = "whole")
          /\ file' = [file EXCEPT ![c][u] = g]
          /\ \/ /\ \A f \in Checked : g[f] /= "absent"
                /\ Set(p, [r EXCEPT !.pc = "verify"]) /\ UNCHANGED lock
             \/ Set(p, [r EXCEPT !.pc = "settle", !.out = "ended"]) /\ Unlock(p)
    /\ UNCHANGED <<published, reader, ghosts, budget>>

(* drive::finish and streams::finish: scan every file (VerifyFirstFileOnly: *)
(* the first alone); a failure removes the unit's files.                   *)
Verify(p) ==
    LET c == proc[p].ch  u == proc[p].cur  r == proc[p] IN
    /\ r.pc = "verify"
    /\ Unlock(p)
    /\ IF \A f \in Checked : file[c][u][f] = "whole"
       THEN /\ Set(p, [r EXCEPT !.pc = "settle", !.out = "baked"])
            /\ verified' = verified \cup {c} /\ flaw' = (flaw \/ ~Checks(c, u))
       ELSE Set(p, [r EXCEPT !.pc = "rm", !.left = FileIds, !.refused = FALSE, !.why = "check"])
            /\ UNCHANGED <<verified, flaw>>
    /\ UNCHANGED <<file, published, reader, safe, relit, scar, recovered, budget>>

(* Publication::settle, under its lock: held damage takes the chain back   *)
(* for the rest of the run; else the first baked unit that opens publishes.*)
(* FreshPublicationPerJob gives each job its own Publication.              *)
Settle(p) ==
    LET r0 == proc[p]  c == r0.ch
        r == IF FreshPublicationPerJob THEN [r0 EXCEPT !.written = FALSE, !.bad = FALSE] ELSE r0 IN
    /\ r.pc = "settle"
    /\ IF r.out = "held"
       THEN Set(p, [r EXCEPT !.pc = "tb", !.bad = TRUE, !.written = FALSE])
       ELSE IF ~r.bad /\ ~r.written /\ (r.out = "baked" \/ PublishBeforeVerify) /\ Opens(c, r.cur)
       THEN Set(p, [r EXCEPT !.pc = "pub"])
       ELSE Go(p, r)
    /\ UNCHANGED <<file, lock, published, reader, ghosts, budget>>

(* take_back_manifest: remove whatever sits at this chain's manifest path. *)
TakeBack(p) ==
    /\ proc[p].pc = "tb"
    /\ published' = published \ {proc[p].ch}
    /\ safe' = safe \ {proc[p].ch}
    /\ Go(p, [proc[p] EXCEPT !.tookBack = TRUE])
    /\ UNCHANGED <<file, lock, reader, verified, flaw, relit, scar, recovered, budget>>

(* write_manifest: this chain's file only. SharedManifest is the old       *)
(* design, one file per branch id that a publication of either chain       *)
(* replaces.                                                               *)
Publish(p) ==
    /\ proc[p].pc = "pub"
    /\ published' = IF SharedManifest THEN {proc[p].ch} ELSE published \cup {proc[p].ch}
    /\ relit' = (relit \/ proc[p].tookBack)
    /\ Go(p, [proc[p] EXCEPT !.written = TRUE])
    /\ UNCHANGED <<file, lock, reader, verified, flaw, safe, scar, recovered, budget>>

(* The end of a bake writes its report and changes no unit file or         *)
(* manifest; a clean bake (every unit baked) of a published chain is       *)
(* complete, for the ghost safe.                                           *)
Finish(p) ==
    LET r == proc[p]  c == r.ch  clean == r.written /\ ~r.bad /\ ~r.missed IN
    /\ r.pc = "finish"
    /\ safe' = IF clean /\ c \in published THEN safe \cup {c} ELSE safe
    /\ recovered' = (recovered \/ (clean /\ c \in published /\ scar))
    /\ Set(p, Idle)
    /\ UNCHANGED <<file, lock, published, reader, verified, flaw, relit, scar, budget>>

(* A kill between any two steps; the system frees its locks.              *)
Kill(p) ==
    /\ proc[p].pc /= "off" /\ kills < MaxKills
    /\ Set(p, Idle)
    /\ lock' = [c \in Chains |-> [u \in Units |-> IF lock[c][u] = p THEN None ELSE lock[c][u]]]
    /\ scar' = (scar \/ proc[p].pc \in {"verify", "pub", "rm"})
    /\ kills' = kills + 1
    /\ UNCHANGED <<file, published, reader, verified, flaw, safe, relit, recovered, runs, damages>>

Damage(c, u, f) ==
    /\ file[c][u][f] = "whole" /\ damages < MaxDamage
    /\ file' = [file EXCEPT ![c][u][f] = "damaged"] /\ damages' = damages + 1
    /\ UNCHANGED <<lock, published, proc, reader, ghosts, runs, kills>>

(* The reader: a new store per ask; files held until closed or re-asked.  *)
Ask(c) ==
    /\ \E m \in Handed(c) : rMan' = m
    /\ rChain' = c /\ rHeld' = {}
    /\ UNCHANGED <<file, lock, published, proc, ghosts, budget>>

Open(u, f) ==
    /\ rMan /= None /\ <<u, f>> \notin rHeld /\ file[rMan][u][f] /= "absent" /\ rHeld' = rHeld \cup {<<u, f>>}
    /\ UNCHANGED <<file, lock, published, proc, rChain, rMan, ghosts, budget>>

Close(u, f) ==
    /\ <<u, f>> \in rHeld /\ rHeld' = rHeld \ {<<u, f>>}
    /\ UNCHANGED <<file, lock, published, proc, rChain, rMan, ghosts, budget>>

Next ==
    \/ \E p \in Procs : \/ \E c \in Chains : Start(p, c)
                        \/ \E u \in Units : StartDiscard(p, u)
                        \/ Remove(p) \/ Plan(p) \/ Acquire(p) \/ Write(p) \/ Verify(p)
                        \/ Settle(p) \/ TakeBack(p) \/ Publish(p) \/ Finish(p) \/ Kill(p)
    \/ \E c \in Chains, u \in Units, f \in FileIds : Damage(c, u, f)
    \/ \E c \in Chains : Ask(c)
    \/ \E u \in Units, f \in FileIds : Open(u, f) \/ Close(u, f)

Spec == Init /\ [][Next]_vars

(* 2. A reader is handed only its chain's manifest and keys units by it   *)
(* (store.rs published; facts_tests a_bake_under_other_joins_...).         *)
ManifestSpeaksForItsChain == rMan \in {None, rChain}
(* 1. A manifest is on disk only after a run verified a unit of its chain *)
(* (lib.rs Publication::settle; review_tests completed_resume_verifies_...).*)
PublishedOnlyAfterVerify == published \subseteq verified
(* 1. A unit a run checks counts as baked only when every file is whole  *)
(* (drive.rs and streams.rs finish; review_tests completed_resume_...).    *)
VerifiedIsWhole == ~flaw
(* 3. A complete published bake stays published until a run takes it back *)
(* for damage: no bake of the other chain, no discard, and no other step   *)
(* removes it (review_tests a_finishing_bake_keeps_the_copy_...).          *)
EarlierCompleteKept == safe \subseteq published
(* 4. A held file is never removed (timeline remove_locked; streams.rs     *)
(* discard; present_tests a_held_discard_removes_what_it_can_...).         *)
HeldNotRemoved == \A uf \in rHeld : file[rMan][uf[1]][uf[2]] /= "absent"
(* 4. A run that took its chain back for held damage never publishes it   *)
(* again (lib.rs settle; review_tests damage_found_after_publication_...). *)
TakenBackStaysDown == ~relit

(* 5. Witness: after a kill mid-check, mid-publication or mid-removal a    *)
(* fresh bake bakes every unit and publishes, with no manual step.         *)
NoRecoveryAfterKill == ~recovered
=============================================================================
