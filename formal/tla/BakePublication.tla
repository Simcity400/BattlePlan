--------------------------- MODULE BakePublication ---------------------------
(***************************************************************************)
(* Models: crates/bake/src/lib.rs (Publication, publish_job, bake,          *)
(* rebake_unit), drive.rs and streams.rs (produce, finish, discard,        *)
(* rebuild_levels), the manifests of crates/dataset/src/store.rs           *)
(* (write_manifest, take_back_manifest, manifest_for) and the unit files   *)
(* of crates/timeline (Cache::writer, open, discard, discard_stream).      *)
(*                                                                         *)
(* One recording identity and branch id with two chains of segments (a     *)
(* changed join choice). A unit key holds the chain, and so does a         *)
(* manifest's file name: each chain has its own manifest, published by a   *)
(* temporary file and a rename, and taken back by removing it. A unit is   *)
(* Files files that are whole only together (a chain file; a chain file    *)
(* with an hour stream and its level files; or the streams alone); each is *)
(* absent, whole or damaged, as the store's models describe them (a commit *)
(* is atomic, a kill leaves the last one; a partial file is folded into    *)
(* absent: only a damaged file is ever removed). File 1 is the one a       *)
(* unit's "held" check opens (its chain file, or its hour stream). A       *)
(* writer holds the unit's writer lock; a reader's presence lock on a file *)
(* makes that file's removal refuse.                                       *)
(*                                                                         *)
(* Procs slots run a bake of either chain, or the app's rebake of a unit   *)
(* it found damaged, interleaved freely: nothing keeps them apart beyond   *)
(* the per-file locks. A kill may fall between any two steps; an I/O error *)
(* there ends the run as a kill does. One reader, standing for all, asks   *)
(* manifest_for for a chain, holds files of the units of the manifest it   *)
(* was handed, and starts a rebake of a held unit whose checksums fail.    *)
(*                                                                         *)
(* Abstracted, soundly: contents are tokens (the store's checksums turn    *)
(* damage into a refusal; its models check that); a unit's writing is one  *)
(* step to any later state of its files, which covers a kill between its   *)
(* commits; a job is one unit, and the code's joint settling of a job is   *)
(* one order the model explores; a process runs its units one at a time.   *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS Chains, Units, Procs, Files, MaxRuns, MaxKills, MaxDamage,
          ByBranchOnly, PublishBeforeVerify, SharedManifest, PresentWithoutManifest,
          RebakeIgnoresReaders, FreshPublicationPerJob, VerifyFirstFileOnly,
          SinglePassRuns, PresentByFinePass, RebakeRemovesWhole

FileIds == 1..Files
None == "none"
States == {"absent", "fine", "coarse", "whole", "damaged"}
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
    short,      \* ghost: a run that asked for days reported a unit baked or present without them
    lost,       \* ghost: a repair refused by a hold had removed a readable file
    scar, recovered, runs, kills, damages

vars == <<file, lock, published, proc, rChain, rMan, rHeld,
          verified, flaw, safe, relit, short, lost, scar, recovered, runs, kills, damages>>
reader == <<rChain, rMan, rHeld>>
budget == <<runs, kills, damages>>
ghosts == <<verified, flaw, safe, relit, short, lost, scar, recovered>>

Idle == [pc |-> "off", kind |-> "bake", ch |-> None, cur |-> None, out |-> "none", todo |-> {},
         missed |-> FALSE, wrote |-> FALSE, known |-> FALSE, plan |-> {}, pres |-> {}, scn |-> {}, again |-> FALSE, written |-> FALSE,
         bad |-> FALSE, tookBack |-> FALSE, left |-> {}, refused |-> FALSE, why |-> "none", lv |-> 0,
         hours |-> TRUE, days |-> TRUE, took |-> FALSE]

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
    /\ verified = {} /\ flaw = FALSE /\ safe = {} /\ relit = FALSE /\ short = FALSE /\ lost = FALSE
    /\ scar = FALSE /\ recovered = FALSE /\ runs = 0 /\ kills = 0 /\ damages = 0

HeldFile(c, u, f) == rMan = c /\ <<u, f>> \in rHeld
Held(c, u) == \E f \in FileIds : HeldFile(c, u, f)
Damaged(c, u) == \E f \in FileIds : file[c][u][f] = "damaged"
Whole(c, u) == \A f \in FileIds : file[c][u][f] = "whole"
Opens(c, u) == file[c][u][1] /= "absent"
Unlock(p) == lock' = [lock EXCEPT ![proc[p].ch][proc[p].cur] = None]
Set(p, r) == proc' = [proc EXCEPT ![p] = r]

(* After a unit settles: a stop or failure ends the run, a rebake ends,    *)
(* a bake takes any unit left; a Skipped unit is missed (Ended::Skipped).  *)
(* A unit the plan decided goes straight to settling: present (no file is  *)
(* touched) or, scanned with no manifest for its chain, baked.             *)
Then(r) == LET m == r.missed \/ r.out \notin {"none", "baked", "present"} IN
           IF r.kind = "rebake" \/ r.out = "ended" THEN {Idle}
           ELSE IF r.todo = {} THEN {[r EXCEPT !.pc = "finish", !.cur = None, !.out = "none", !.missed = m]}
           ELSE {[r EXCEPT !.pc = IF u \in r.pres \cup r.scn THEN "settle" ELSE "acquire", !.cur = u, !.todo = @ \ {u},
                           !.out = IF u \in r.pres THEN "present" ELSE IF u \in r.scn THEN "baked" ELSE "none",
                           !.pres = @ \ {u}, !.scn = @ \ {u}, !.missed = m, !.again = FALSE] : u \in r.todo}
Go(p, r) == \E n \in Then(r) : Set(p, n)

(* manifest_for opens the one file named for the chain. ByBranchOnly       *)
(* stands for a lookup by branch id alone, which may hand any chain's.     *)
Handed(c) == IF ByBranchOnly THEN (IF published = {} THEN {None} ELSE published)
             ELSE IF c \in published THEN {c} ELSE {None}

(* bake::bake: asks manifest_for once for its chain, then plans. With     *)
(* SinglePassRuns a run may ask for one pass (--hourly-only, --daily-only),*)
(* leaving a chain file (file 1) "fine" (hours whole, no days) or "coarse" *)
(* (days whole, no hours). The writer offers no day once a chain's hours   *)
(* are complete; hours can be added to a chain whose days are.             *)
Start(p, c) ==
    /\ proc[p].pc = "off" /\ runs < MaxRuns
    /\ \E passes \in IF SinglePassRuns THEN {<<TRUE, TRUE>>, <<TRUE, FALSE>>, <<FALSE, TRUE>>} ELSE {<<TRUE, TRUE>>} :
          Set(p, [Idle EXCEPT !.pc = "plan", !.ch = c, !.todo = Units, !.plan = Units, !.known = c \in published,
                              !.hours = passes[1], !.days = passes[2]])
    /\ runs' = runs + 1
    /\ UNCHANGED <<file, lock, published, reader, ghosts, kills, damages>>

(* bake::plan, one unit at a time, before any job: a unit whose files all  *)
(* open complete for every pass the run asks for (header reads, which a    *)
(* damaged payload passes and a damaged header fails) is present when the  *)
(* chain's manifest was found; with none it is scanned, and counts as      *)
(* baked only if its files check. PresentWithoutManifest skips that scan;  *)
(* PresentByFinePass is the old check of the hourly frontier alone. Any    *)
(* other unit is folded.                                                   *)
Missing(r, s) == (r.days /\ s = "fine") \/ (r.hours /\ s = "coarse")
Checks(c, u) == \A f \in FileIds : file[c][u][f] \in {"whole", "fine", "coarse"}
Plan(p) ==
    LET r == proc[p]  c == r.ch IN
    /\ r.pc = "plan"
    /\ IF r.plan = {}
       THEN Go(p, [r EXCEPT !.known = FALSE]) /\ UNCHANGED <<verified, short>>
       ELSE \E u \in r.plan, complete \in BOOLEAN :
              LET short1 == IF PresentByFinePass THEN r.hours /\ file[c][u][1] = "coarse" ELSE Missing(r, file[c][u][1])
                  scanned == complete /\ ~r.known /\ (PresentWithoutManifest \/ Checks(c, u)) IN
              /\ complete => (\A f \in FileIds : file[c][u][f] /= "absent") /\ ~short1
              /\ ~complete => \E f \in FileIds : file[c][u][f] /= "whole"
              /\ Set(p, [r EXCEPT !.plan = @ \ {u}, !.pres = IF complete /\ r.known THEN @ \cup {u} ELSE @,
                                  !.scn = IF scanned THEN @ \cup {u} ELSE @])
              /\ verified' = IF scanned /\ ~PresentWithoutManifest THEN verified \cup {c} ELSE verified
              /\ short' = (short \/ (complete /\ Missing(r, file[c][u][1])))
    /\ UNCHANGED <<file, lock, published, reader, flaw, safe, relit, lost, scar, recovered, budget>>

(* A read of a held file is refused by its checksums (Failure::Damaged)    *)
(* and the app runs bake::rebake_unit of that unit under its own joins.    *)
StartRebake(p, u) ==
    /\ proc[p].pc = "off" /\ runs < MaxRuns
    /\ \E f \in FileIds : <<u, f>> \in rHeld /\ rMan /= None /\ file[rMan][u][f] = "damaged"
    /\ Set(p, [Idle EXCEPT !.pc = "rebake", !.kind = "rebake", !.ch = rChain, !.cur = u, !.again = TRUE])
    /\ runs' = runs + 1
    /\ UNCHANGED <<file, lock, published, reader, ghosts, kills, damages>>

(* rebake_unit: a unit whose only damage is a level, with its hour file    *)
(* whole, rebuilds its levels (rebuild_levels); otherwise, or if that      *)
(* fails, it removes only its damaged files and folds again, resuming the  *)
(* rest. RebakeRemovesWhole is the old repair, which removed every file.   *)
Bad(c, u) == {f \in FileIds : file[c][u][f] = "damaged"}
Rebake(p) ==
    LET c == proc[p].ch  u == proc[p].cur IN
    /\ proc[p].pc = "rebake"
    /\ IF Files > 1 /\ file[c][u][1] = "whole" /\ Bad(c, u) /= {} /\ 1 \notin Bad(c, u)
       THEN Set(p, [proc[p] EXCEPT !.pc = "lvrm", !.lv = 2])
       ELSE Set(p, [proc[p] EXCEPT !.pc = "rm", !.left = IF RebakeRemovesWhole THEN FileIds ELSE Bad(c, u), !.refused = FALSE, !.why = "rebake"])
    /\ UNCHANGED <<file, lock, published, reader, ghosts, budget>>

(* rebuild_levels: each level removed and written again; a level refused   *)
(* by a writer or a reader ends the rebake as held, keeping the hour file. *)
LevelRemove(p) ==
    LET c == proc[p].ch  u == proc[p].cur  f == proc[p].lv IN
    /\ proc[p].pc = "lvrm"
    /\ IF lock[c][u] /= None \/ (HeldFile(c, u, f) /\ ~RebakeIgnoresReaders)
       THEN Set(p, [proc[p] EXCEPT !.pc = "settle", !.out = "held"]) /\ UNCHANGED file
       ELSE Set(p, [proc[p] EXCEPT !.pc = "lvw"]) /\ file' = [file EXCEPT ![c][u][f] = "absent"]
    /\ UNCHANGED <<lock, published, reader, ghosts, budget>>

LevelWrite(p) ==
    LET c == proc[p].ch  u == proc[p].cur  f == proc[p].lv IN
    /\ proc[p].pc = "lvw"
    /\ file' = [file EXCEPT ![c][u][f] = "whole"]
    /\ Set(p, [proc[p] EXCEPT !.pc = IF f = Files THEN "lvcheck" ELSE "lvrm", !.lv = f + 1])
    /\ UNCHANGED <<lock, published, reader, ghosts, budget>>

(* verify_unit over every file of the unit before it counts as baked.      *)
LevelCheck(p) ==
    LET c == proc[p].ch  u == proc[p].cur IN
    /\ proc[p].pc = "lvcheck"
    /\ IF Whole(c, u)
       THEN Set(p, [proc[p] EXCEPT !.pc = "settle", !.out = "baked"]) /\ verified' = verified \cup {c}
       ELSE Set(p, [proc[p] EXCEPT !.pc = "rm", !.left = IF RebakeRemovesWhole THEN FileIds ELSE Bad(c, u), !.refused = FALSE, !.why = "rebake"]) /\ UNCHANGED verified
    /\ UNCHANGED <<file, lock, published, reader, flaw, safe, relit, lost, short, scar, recovered, budget>>

(* Cache::discard and discard_stream, one file at a time in key order: a    *)
(* writer or a reader on a file refuses that file. The chain file's        *)
(* refusal ends the discard, a stream's does not, so either may follow. A  *)
(* refusal is Skipped(ReadersPresent); after a failed check a whole        *)
(* removal rebuilds once, then Skipped(Corrupt).                           *)
Remove(p) ==
    LET c == proc[p].ch  u == proc[p].cur  r == proc[p]  f == CHOOSE g \in r.left : \A h \in r.left : g <= h IN
    /\ r.pc = "rm"
    /\ IF r.left = {}
       THEN /\ Set(p, IF r.refused THEN [r EXCEPT !.pc = "settle", !.out = "held"]
                      ELSE IF r.why = "check" /\ r.again THEN [r EXCEPT !.pc = "settle", !.out = "corrupt"]
                      ELSE [r EXCEPT !.pc = "acquire", !.again = TRUE])
            /\ lost' = (lost \/ (r.refused /\ r.took))
            /\ UNCHANGED file
       ELSE IF lock[c][u] /= None \/ (HeldFile(c, u, f) /\ ~(RebakeIgnoresReaders /\ r.why = "rebake"))
       THEN /\ \E stop \in BOOLEAN : Set(p, [r EXCEPT !.left = IF stop THEN {} ELSE @ \ {f}, !.refused = TRUE])
            /\ UNCHANGED <<file, lost>>
       ELSE /\ Set(p, [r EXCEPT !.left = @ \ {f}, !.took = @ \/ (r.why = "rebake" /\ file[c][u][f] \in {"whole", "fine", "coarse"})])
            /\ file' = [file EXCEPT ![c][u][f] = "absent"] /\ UNCHANGED lost
    /\ UNCHANGED <<lock, published, reader, verified, flaw, safe, relit, short, scar, recovered, budget>>

(* Cache::writer and stream_writer: another writer is WriterBusy; a resume  *)
(* may diagnose a damaged file, whose removal refuses while that file is   *)
(* held. A lane that writes days and acquires a fine chain removes it (a   *)
(* skip, not damage, while a reader holds it) and writes both passes.      *)
Acquire(p) ==
    LET c == proc[p].ch  u == proc[p].cur  r == [proc[p] EXCEPT !.pc = "write", !.wrote = FALSE]
        bad == {f \in FileIds : file[c][u][f] = "damaged"} IN
    /\ proc[p].pc = "acquire"
    /\ IF lock[c][u] /= None \/ (proc[p].days /\ file[c][u][1] = "fine" /\ HeldFile(c, u, 1))
       THEN Set(p, [proc[p] EXCEPT !.pc = "settle", !.out = "busy"]) /\ UNCHANGED <<file, lock>>
       ELSE IF proc[p].days /\ file[c][u][1] = "fine"
       THEN Set(p, [r EXCEPT !.hours = TRUE]) /\ lock' = [lock EXCEPT ![c][u] = p] /\ file' = [file EXCEPT ![c][u][1] = "absent"]
       ELSE \/ Set(p, r) /\ lock' = [lock EXCEPT ![c][u] = p] /\ UNCHANGED file
            \/ /\ bad /= {}
               /\ IF \E f \in bad : HeldFile(c, u, f)
                  THEN Set(p, [proc[p] EXCEPT !.pc = "settle", !.out = "held"]) /\ UNCHANGED <<file, lock>>
                  ELSE /\ Set(p, r) /\ lock' = [lock EXCEPT ![c][u] = p]
                       /\ file' = [file EXCEPT ![c][u] = [f \in FileIds |-> IF f \in bad THEN "absent" ELSE @[f]]]
    /\ UNCHANGED <<published, reader, ghosts, budget>>

(* drive::produce: absent files may be written whole; the unit goes to its *)
(* check once the files it completes (Checked) are, or it ends.            *)
Write(p) ==
    LET c == proc[p].ch  u == proc[p].cur  r == proc[p] IN
    /\ r.pc = "write"
    /\ \E g \in [FileIds -> States] :
          /\ \A f \in FileIds : \/ g[f] = file[c][u][f]
                                \/ file[c][u][f] = "absent" /\ g[f] = (IF f = 1 /\ ~r.days THEN "fine" ELSE IF f = 1 /\ ~r.hours THEN "coarse" ELSE "whole")
                                \/ f = 1 /\ r.hours /\ file[c][u][f] = "coarse" /\ g[f] = "whole"
          /\ file' = [file EXCEPT ![c][u] = g]
          /\ \/ /\ \A f \in Checked : g[f] /= "absent"
                /\ ~Missing(r, g[1])
                /\ Set(p, [r EXCEPT !.pc = "verify", !.wrote = (r.wrote \/ g /= file[c][u])]) /\ UNCHANGED lock
             \/ Set(p, [r EXCEPT !.pc = "settle", !.out = "ended"]) /\ Unlock(p)
    /\ UNCHANGED <<published, reader, ghosts, budget>>

(* drive::finish and streams::finish: scan every file (VerifyFirstFileOnly: *)
(* the first alone); a failure removes the unit's files. A fine chain      *)
(* or coarse chain scans clean; a run that asked for the missing pass and  *)
(* reported it would be caught by PassesWhole.                             *)
Verify(p) ==
    LET c == proc[p].ch  u == proc[p].cur  r == proc[p] IN
    /\ r.pc = "verify"
    /\ Unlock(p)
    /\ IF \A f \in Checked : file[c][u][f] \in {"whole", "fine", "coarse"}
       THEN /\ Set(p, [r EXCEPT !.pc = "settle", !.out = "baked"])
            /\ verified' = verified \cup {c} /\ flaw' = (flaw \/ ~Checks(c, u))
            /\ short' = (short \/ Missing(r, file[c][u][1]))
       ELSE Set(p, [r EXCEPT !.pc = "rm", !.left = FileIds, !.refused = FALSE, !.why = "check"])
            /\ UNCHANGED <<verified, flaw, short>>
    /\ UNCHANGED <<file, published, reader, safe, relit, lost, scar, recovered, budget>>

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

(* take_back_manifest: remove this chain's manifest, nothing else.         *)
TakeBack(p) ==
    /\ proc[p].pc = "tb"
    /\ published' = published \ {proc[p].ch}
    /\ safe' = safe \ {proc[p].ch}
    /\ Go(p, [proc[p] EXCEPT !.tookBack = TRUE])
    /\ UNCHANGED <<file, lock, reader, verified, flaw, relit, lost, short, scar, recovered, budget>>

(* write_manifest: this chain's file only. SharedManifest is the old       *)
(* design, one file per branch id that a publication of either chain       *)
(* replaces.                                                               *)
Publish(p) ==
    /\ proc[p].pc = "pub"
    /\ published' = IF SharedManifest THEN {proc[p].ch} ELSE published \cup {proc[p].ch}
    /\ relit' = (relit \/ proc[p].tookBack)
    /\ Go(p, [proc[p] EXCEPT !.written = TRUE])
    /\ UNCHANGED <<file, lock, reader, verified, flaw, short, lost, safe, scar, recovered, budget>>

(* The end of a bake changes no file; a clean bake (every unit baked) of a *)
(* published chain is complete, for the ghost safe.                        *)
Finish(p) ==
    LET r == proc[p]  c == r.ch  clean == r.written /\ ~r.bad /\ ~r.missed IN
    /\ r.pc = "finish"
    /\ safe' = IF clean /\ c \in published THEN safe \cup {c} ELSE safe
    /\ recovered' = (recovered \/ (clean /\ c \in published /\ scar))
    /\ Set(p, Idle)
    /\ UNCHANGED <<file, lock, published, reader, verified, flaw, relit, lost, short, scar, budget>>

(* A kill between any two steps; the system frees its locks.              *)
Kill(p) ==
    /\ proc[p].pc /= "off" /\ kills < MaxKills
    /\ Set(p, Idle)
    /\ lock' = [c \in Chains |-> [u \in Units |-> IF lock[c][u] = p THEN None ELSE lock[c][u]]]
    /\ scar' = (scar \/ proc[p].pc \in {"verify", "pub", "rm", "lvw"})
    /\ kills' = kills + 1
    /\ UNCHANGED <<file, published, reader, verified, flaw, safe, relit, lost, short, recovered, runs, damages>>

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
                        \/ \E u \in Units : StartRebake(p, u)
                        \/ Rebake(p) \/ LevelRemove(p) \/ LevelWrite(p) \/ LevelCheck(p) \/ Remove(p)
                        \/ Plan(p) \/ Acquire(p) \/ Write(p) \/ Verify(p) \/ Settle(p) \/ TakeBack(p) \/ Publish(p)
                        \/ Finish(p) \/ Kill(p)
    \/ \E c \in Chains, u \in Units, f \in FileIds : Damage(c, u, f)
    \/ \E c \in Chains : Ask(c)
    \/ \E u \in Units, f \in FileIds : Open(u, f) \/ Close(u, f)

Spec == Init /\ [][Next]_vars

(* 2. A reader is handed only its chain's manifest and keys units by it   *)
(* (store.rs manifest_for; facts_tests a_bake_under_other_joins_...).      *)
ManifestSpeaksForItsChain == rMan \in {None, rChain}
(* 1. A manifest is on disk only after a run verified a unit of its chain *)
(* (lib.rs Publication::settle; review_tests completed_resume_verifies_...).*)
PublishedOnlyAfterVerify == published \subseteq verified
(* 1. A unit a run checks counts as baked only when every file is whole  *)
(* (drive.rs and streams.rs finish; review_tests completed_resume_...).    *)
VerifiedIsWhole == ~flaw
(* 3. A complete published bake stays published until a run takes it back *)
(* for damage: no bake of the other chain, and no other step, removes it   *)
(* (review_tests a_finishing_bake_keeps_the_copy_another_chain_made_...).  *)
EarlierCompleteKept == safe \subseteq published
(* 4. A held file is never removed (timeline remove_locked; streams.rs     *)
(* discard; review_tests held_damaged_unit_is_not_reported_rebuilt).       *)
HeldNotRemoved == \A uf \in rHeld : file[rMan][uf[1]][uf[2]] /= "absent"
(* 4. A run that took its chain back for held damage never publishes it   *)
(* again (lib.rs settle; review_tests damage_found_after_publication_...). *)
TakenBackStaysDown == ~relit
(* A run never reports a unit baked or present whose frontier is short in  *)
(* a pass it asked for (lib.rs plan_units, drive.rs produce; review_tests  *)
(* a_lane_never_reports_days_it_did_not_write).                            *)
PassesWhole == ~short

(* A repair refused by a hold has removed nothing readable (lib.rs        *)
(* rebake_unit; present_tests a_                                           *)
(* held_factories_level_preserves_its_chain_and_hour_file_during_repair).  *)
RepairKeepsReadable == ~lost

(* 5. Witness: after a kill mid-check, mid-publication or mid-removal a    *)
(* fresh bake bakes every unit and publishes, with no manual step.         *)
NoRecoveryAfterKill == ~recovered
=============================================================================
