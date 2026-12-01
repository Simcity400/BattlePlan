--------------------------- MODULE BakePublication ---------------------------
(***************************************************************************)
(* Models: crates/bake/src/lib.rs (plan_units, finish_unit, unsettled,     *)
(* Publication, publish_job, bake), drive.rs and streams.rs (run_lanes,    *)
(* finish, discard), the manifests and dataset::discard_unit of            *)
(* crates/dataset/src/store.rs (write_manifest, take_back_manifest,        *)
(* published) and the unit files of crates/timeline (Cache::writer, open,  *)
(* discard, discard_stream).                                               *)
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
(* together, so a file has no pass. Each file has its own writer lock, as  *)
(* the store's writers do: a bake takes them when its lanes acquire, and   *)
(* releases each as that file's lane finishes, the chain before the        *)
(* streams; a reader's presence lock on a file makes its removal refuse.   *)
(*                                                                         *)
(* Procs slots run a bake of either chain (every unit of it, a full run),  *)
(* or the app's discard of a unit its reader found damaged, interleaved    *)
(* freely: nothing keeps them apart beyond the per-file locks, so a        *)
(* discard may fall between any two actions of a bake. The bake is the one *)
(* writer of units; a discard only removes files. A kill may fall between  *)
(* any two steps; an I/O error there ends the run as a kill does. One      *)
(* reader, standing for all, asks for a chain's manifest, holds files of   *)
(* the units of the manifest it was handed, and starts a discard of a held *)
(* unit whose checksums fail.                                              *)
(*                                                                         *)
(* Abstracted, soundly: contents are tokens (the store's checksums turn    *)
(* damage into a refusal; its models check that); a unit's writing is one  *)
(* step to any later state of its files, which covers a kill between its   *)
(* commits; a job is one unit, and the code's joint settling of a job is   *)
(* one order the model explores; a process runs its units one at a time.   *)
(* A dataset withheld for its fold's fault ends its units unbaked, which   *)
(* is a unit that ends without being verified, already one of the model's *)
(* behaviours; no invariant here speaks of it. A partial run (a subset of  *)
(* instances, a limit) never publishes, so it is a run that can only take  *)
(* back, which the full run already does.                                  *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS Chains, Units, Procs, Files, MaxRuns, MaxKills, MaxDamage,
          ByBranchOnly, PublishBeforeVerify, SharedManifest, PresentWithoutManifest,
          DiscardIgnoresReaders, FreshPublicationPerJob, VerifyFirstFileOnly, NoSettleRead

FileIds == 1..Files
None == "none"
States == {"absent", "whole", "damaged"}
Checked == IF VerifyFirstFileOnly THEN {1} ELSE FileIds
Symmetry == {x @@ y @@ z : x \in Permutations(Chains), y \in Permutations(Units), z \in Permutations(Procs)}

VARIABLES
    file,       \* file[c][u][f]: the store's view of each unit file
    lock,       \* lock[c][u][f]: the process holding the file's writer lock, or None
    published,  \* the chains whose manifest file is on disk
    proc,       \* each process: program counter, unit, outcome, Publication state
    rChain, rMan, rHeld,   \* the reader: chain asked for, manifest handed, files held
    verified,   \* ghost: chains of which some run has verified a unit whole
    flaw,       \* ghost: a file passed its scan while it was not whole
    hollow,     \* ghost: a unit reported baked or present while a file of it was absent
    safe,       \* ghost: chains whose complete bake is published and not taken back
    relit,      \* ghost: a run published the chain it had taken back
    scar, recovered, runs, kills, damages

vars == <<file, lock, published, proc, rChain, rMan, rHeld,
          verified, flaw, hollow, safe, relit, scar, recovered, runs, kills, damages>>
reader == <<rChain, rMan, rHeld>>
budget == <<runs, kills, damages>>
ghosts == <<verified, flaw, hollow, safe, relit, scar, recovered>>

Idle == [pc |-> "off", kind |-> "bake", ch |-> None, cur |-> None, out |-> "none", todo |-> {},
         missed |-> FALSE, known |-> FALSE, plan |-> {}, pres |-> {}, scn |-> {}, again |-> FALSE, opened |-> FALSE,
         bad |-> FALSE, tookBack |-> FALSE, left |-> {}, refused |-> FALSE, why |-> "none", vf |-> 1]

TypeOK ==
    /\ file \in [Chains -> [Units -> [FileIds -> States]]]
    /\ lock \in [Chains -> [Units -> [FileIds -> Procs \cup {None}]]]
    /\ published \subseteq Chains
    /\ rChain \in Chains /\ rMan \in Chains \cup {None} /\ rHeld \subseteq (Units \X FileIds)

Init ==
    /\ file = [c \in Chains |-> [u \in Units |-> [f \in FileIds |-> "absent"]]]
    /\ lock = [c \in Chains |-> [u \in Units |-> [f \in FileIds |-> None]]]
    /\ published = {}
    /\ proc = [p \in Procs |-> Idle]
    /\ rChain \in Chains /\ rMan = None /\ rHeld = {}
    /\ verified = {} /\ flaw = FALSE /\ hollow = FALSE /\ safe = {} /\ relit = FALSE
    /\ scar = FALSE /\ recovered = FALSE /\ runs = 0 /\ kills = 0 /\ damages = 0

HeldFile(c, u, f) == rMan = c /\ <<u, f>> \in rHeld
Opens(c, u) == file[c][u][1] /= "absent"
Present(c, u) == \A f \in FileIds : file[c][u][f] /= "absent"
Locked(c, u) == \E f \in FileIds : lock[c][u][f] /= None
LockAll(p) == lock' = [lock EXCEPT ![proc[p].ch][proc[p].cur] = [f \in FileIds |-> p]]
UnlockAll(p) == lock' = [lock EXCEPT ![proc[p].ch][proc[p].cur] = [f \in FileIds |-> None]]
Set(p, r) == proc' = [proc EXCEPT ![p] = r]

(* After a unit settles: a stop or failure ends the run, else the bake     *)
(* takes any unit left; a Skipped unit is missed (Ended::Skipped). A unit  *)
(* the plan decided (present, or scanned whole with no manifest) goes to   *)
(* the settlement read, as a folded unit does after its lanes finish.      *)
Then(r) == LET m == r.missed \/ r.out \notin {"none", "baked", "present"} IN
           IF r.out = "ended" THEN {Idle}
           ELSE IF r.todo = {} THEN {[r EXCEPT !.pc = "finish", !.cur = None, !.out = "none", !.missed = m]}
           ELSE {[r EXCEPT !.pc = IF u \in r.pres \cup r.scn THEN "read" ELSE "acquire", !.cur = u, !.todo = @ \ {u},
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
(* whole only if its files check. PresentWithoutManifest skips that scan.  *)
(* Any other unit is folded.                                               *)
Checks(c, u) == \A f \in FileIds : file[c][u][f] = "whole"
Plan(p) ==
    LET r == proc[p]  c == r.ch IN
    /\ r.pc = "plan"
    /\ IF r.plan = {}
       THEN Go(p, [r EXCEPT !.known = FALSE]) /\ UNCHANGED <<verified, flaw>>
       ELSE \E u \in r.plan, complete \in BOOLEAN :
              LET scanned == complete /\ ~r.known /\ (PresentWithoutManifest \/ Checks(c, u)) IN
              /\ complete => \A f \in FileIds : file[c][u][f] /= "absent"
              /\ ~complete => \E f \in FileIds : file[c][u][f] /= "whole"
              /\ Set(p, [r EXCEPT !.plan = @ \ {u}, !.pres = IF complete /\ r.known THEN @ \cup {u} ELSE @,
                                  !.scn = IF scanned THEN @ \cup {u} ELSE @])
              /\ verified' = IF scanned /\ ~PresentWithoutManifest THEN verified \cup {c} ELSE verified
              /\ flaw' = (flaw \/ (scanned /\ ~Checks(c, u)))
    /\ UNCHANGED <<file, lock, published, reader, hollow, safe, relit, scar, recovered, budget>>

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
       ELSE IF lock[c][u][f] /= None \/ (HeldFile(c, u, f) /\ ~(DiscardIgnoresReaders /\ r.why = "discard"))
       THEN /\ \E stop \in IF r.why = "discard" THEN {FALSE} ELSE BOOLEAN : Set(p, [r EXCEPT !.left = IF stop THEN {} ELSE @ \ {f}, !.refused = TRUE])
            /\ UNCHANGED file
       ELSE /\ Set(p, [r EXCEPT !.left = @ \ {f}])
            /\ file' = [file EXCEPT ![c][u][f] = "absent"]
    /\ UNCHANGED <<lock, published, reader, ghosts, budget>>

(* Cache::writer and stream_writer: another writer on any file of the unit *)
(* is WriterBusy; a resume may diagnose a damaged file, whose removal      *)
(* refuses while that file is held.                                        *)
Acquire(p) ==
    LET c == proc[p].ch  u == proc[p].cur  r == [proc[p] EXCEPT !.pc = "write"]
        bad == {f \in FileIds : file[c][u][f] = "damaged"} IN
    /\ proc[p].pc = "acquire"
    /\ IF Locked(c, u)
       THEN Set(p, [proc[p] EXCEPT !.pc = "settle", !.out = "busy"]) /\ UNCHANGED <<file, lock>>
       ELSE \/ Set(p, r) /\ LockAll(p) /\ UNCHANGED file
            \/ /\ bad /= {}
               /\ IF \E f \in bad : HeldFile(c, u, f)
                  THEN Set(p, [proc[p] EXCEPT !.pc = "settle", !.out = "held"]) /\ UNCHANGED <<file, lock>>
                  ELSE /\ Set(p, r) /\ LockAll(p)
                       /\ file' = [file EXCEPT ![c][u] = [f \in FileIds |-> IF f \in bad THEN "absent" ELSE @[f]]]
    /\ UNCHANGED <<published, reader, ghosts, budget>>

(* drive::run_lanes: absent files may be written whole, hours and days     *)
(* together; the unit goes to its checks once every file is written, or it *)
(* ends (a stop, a failure, or its fold's fault, which ends every file of  *)
(* the unit at the same hour).                                             *)
Write(p) ==
    LET c == proc[p].ch  u == proc[p].cur  r == proc[p] IN
    /\ r.pc = "write"
    /\ \E g \in [FileIds -> States] :
          /\ \A f \in FileIds : g[f] = file[c][u][f] \/ (file[c][u][f] = "absent" /\ g[f] = "whole")
          /\ file' = [file EXCEPT ![c][u] = g]
          /\ \/ /\ \A f \in FileIds : g[f] /= "absent"
                /\ Set(p, [r EXCEPT !.pc = "verify", !.vf = 1]) /\ UNCHANGED lock
             \/ Set(p, [r EXCEPT !.pc = "settle", !.out = "ended"]) /\ UnlockAll(p)
    /\ UNCHANGED <<published, reader, ghosts, budget>>

(* drive::finish, then streams::finish: each file is scanned and its       *)
(* writer released in turn (VerifyFirstFileOnly: the first alone is        *)
(* scanned); a failed scan releases the rest and removes the unit's files. *)
Verify(p) ==
    LET c == proc[p].ch  u == proc[p].cur  r == proc[p]  f == r.vf
        next == IF f = Files THEN [r EXCEPT !.pc = "read"] ELSE [r EXCEPT !.vf = f + 1] IN
    /\ r.pc = "verify"
    /\ IF f \notin Checked \/ file[c][u][f] = "whole"
       THEN /\ Set(p, next)
            /\ lock' = [lock EXCEPT ![c][u][f] = None]
            /\ flaw' = (flaw \/ file[c][u][f] /= "whole")
       ELSE /\ Set(p, [r EXCEPT !.pc = "rm", !.left = FileIds, !.refused = FALSE, !.why = "check"])
            /\ UnlockAll(p) /\ UNCHANGED flaw
    /\ UNCHANGED <<file, published, reader, verified, hollow, safe, relit, scar, recovered, budget>>

(* bake::unsettled, at settlement, with every writer of the unit closed:  *)
(* one read of every file's frontier. The unit is baked, or stays present *)
(* or scanned-whole, only if every file is there at that read; a folded   *)
(* unit that is not is Skipped(Unsettled), and a decided one is folded.   *)
(* The read is of frontiers, not a scan: only a folded unit's scans, made  *)
(* as its writers closed, verify it. NoSettleRead decides from the        *)
(* earlier checks alone.                                                  *)
Read(p) ==
    LET c == proc[p].ch  u == proc[p].cur  r == proc[p] IN
    /\ r.pc = "read"
    /\ IF NoSettleRead \/ Present(c, u)
       THEN /\ Set(p, [r EXCEPT !.pc = "settle", !.out = IF r.out = "present" THEN "present" ELSE "baked"])
            /\ verified' = IF r.out = "none" THEN verified \cup {c} ELSE verified
            /\ hollow' = (hollow \/ ~Present(c, u))
       ELSE /\ Set(p, IF r.out \in {"present", "baked"} THEN [r EXCEPT !.pc = "acquire", !.out = "none"] ELSE [r EXCEPT !.pc = "settle", !.out = "unsettled"])
            /\ UNCHANGED <<verified, hollow>>
    /\ UNCHANGED <<file, lock, published, reader, flaw, safe, relit, scar, recovered, budget>>

(* Publication::settle, under its lock: held damage takes the chain back   *)
(* for the rest of the run; a baked or present unit that opens marks the   *)
(* run as having verified one. FreshPublicationPerJob gives each job its   *)
(* own Publication. PublishBeforeVerify writes the manifest as any unit    *)
(* that opens settles, before the run has verified anything.              *)
Settle(p) ==
    LET r0 == proc[p]  c == r0.ch
        r == IF FreshPublicationPerJob THEN [r0 EXCEPT !.opened = FALSE, !.bad = FALSE] ELSE r0 IN
    /\ r.pc = "settle"
    /\ IF r.out = "held"
       THEN Set(p, [r EXCEPT !.pc = "tb", !.bad = TRUE]) /\ UNCHANGED published
       ELSE /\ Go(p, [r EXCEPT !.opened = @ \/ (r.out \in {"baked", "present"} /\ Opens(c, r.cur))])
            /\ published' = IF PublishBeforeVerify /\ ~r.bad /\ Opens(c, r.cur) THEN published \cup {c} ELSE published
    /\ UNCHANGED <<file, lock, reader, ghosts, budget>>

(* take_back_manifest: remove whatever sits at this chain's manifest path. *)
TakeBack(p) ==
    /\ proc[p].pc = "tb"
    /\ published' = published \ {proc[p].ch}
    /\ safe' = safe \ {proc[p].ch}
    /\ Go(p, [proc[p] EXCEPT !.tookBack = TRUE])
    /\ UNCHANGED <<file, lock, reader, verified, flaw, hollow, relit, scar, recovered, budget>>

(* The end of a full run (Publication::finish, then the report): it        *)
(* publishes when it verified a unit and met no held damage. A run that    *)
(* stopped or failed never reaches it.                                     *)
Finish(p) ==
    LET r == proc[p] IN
    /\ r.pc = "finish"
    /\ IF r.opened /\ ~r.bad
       THEN Set(p, [r EXCEPT !.pc = "pub"]) /\ UNCHANGED <<safe, recovered>>
       ELSE Set(p, Idle) /\ UNCHANGED <<safe, recovered>>
    /\ UNCHANGED <<file, lock, published, reader, verified, flaw, hollow, relit, scar, budget>>

(* write_manifest: this chain's file only. SharedManifest is the old       *)
(* design, one file per branch id that a publication of either chain       *)
(* replaces. A clean run (every unit baked or present) of a published      *)
(* chain is complete, for the ghost safe.                                  *)
Publish(p) ==
    LET r == proc[p]  c == r.ch  clean == ~r.missed IN
    /\ r.pc = "pub"
    /\ published' = IF SharedManifest THEN {c} ELSE published \cup {c}
    /\ relit' = (relit \/ r.tookBack)
    /\ safe' = IF clean THEN safe \cup {c} ELSE safe
    /\ recovered' = (recovered \/ (clean /\ scar))
    /\ Set(p, Idle)
    /\ UNCHANGED <<file, lock, reader, verified, flaw, hollow, scar, budget>>

(* A kill between any two steps; the system frees its locks.              *)
Kill(p) ==
    /\ proc[p].pc /= "off" /\ kills < MaxKills
    /\ Set(p, Idle)
    /\ lock' = [c \in Chains |-> [u \in Units |-> [f \in FileIds |-> IF lock[c][u][f] = p THEN None ELSE lock[c][u][f]]]]
    /\ scar' = (scar \/ proc[p].pc \in {"verify", "read", "pub", "rm"})
    /\ kills' = kills + 1
    /\ UNCHANGED <<file, published, reader, verified, flaw, hollow, safe, relit, recovered, runs, damages>>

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
                        \/ Remove(p) \/ Plan(p) \/ Acquire(p) \/ Write(p) \/ Verify(p) \/ Read(p)
                        \/ Settle(p) \/ TakeBack(p) \/ Finish(p) \/ Publish(p) \/ Kill(p)
    \/ \E c \in Chains, u \in Units, f \in FileIds : Damage(c, u, f)
    \/ \E c \in Chains : Ask(c)
    \/ \E u \in Units, f \in FileIds : Open(u, f) \/ Close(u, f)

Spec == Init /\ [][Next]_vars

(* 2. A reader is handed only its chain's manifest and keys units by it   *)
(* (store.rs published; facts_tests a_bake_under_other_joins_...).         *)
ManifestSpeaksForItsChain == rMan \in {None, rChain}
(* 1. A manifest is on disk only after a run verified a unit of its chain *)
(* (lib.rs Publication; review_tests completed_resume_verifies_...).       *)
PublishedOnlyAfterVerify == published \subseteq verified
(* 1. A file passes its scan, at a lane's end or in the plan, only when it *)
(* is whole (drive.rs and streams.rs finish, lib.rs scanned; review_tests  *)
(* completed_resume_...).                                                  *)
VerifiedIsWhole == ~flaw
(* 1. A unit reported baked or present was whole at its settlement read   *)
(* (lib.rs finish_unit, unsettled and the decided units' re-read;          *)
(* review_tests discard_between_chain_and_stream_settlement_...).          *)
SettledWhole == ~hollow
(* 3. A complete published bake stays published until a run takes it back *)
(* for damage: no bake of the other chain, no discard, and no other step   *)
(* removes it (review_tests a_finishing_bake_keeps_the_copy_...).          *)
EarlierCompleteKept == safe \subseteq published
(* 4. A held file is never removed (timeline remove_locked; streams.rs     *)
(* discard; present_tests a_held_discard_removes_what_it_can_...).         *)
HeldNotRemoved == \A uf \in rHeld : file[rMan][uf[1]][uf[2]] /= "absent"
(* 4. A run that took its chain back for held damage never publishes it   *)
(* again (lib.rs Publication; review_tests damage_found_after_...).        *)
TakenBackStaysDown == ~relit

(* 5. Witness: after a kill mid-check, mid-publication or mid-removal a    *)
(* fresh bake bakes every unit and publishes, with no manual step.         *)
NoRecoveryAfterKill == ~recovered
=============================================================================
