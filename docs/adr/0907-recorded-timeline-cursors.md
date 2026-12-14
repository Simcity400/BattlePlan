# 0907. Separate stored segments from playback timelines

The recording keeps physical segments so loading a save never rewrites their hours. Playback builds timelines from them. At the save's hour, linking compares the recorded clocks' save counters to the first clock seen after load. A decrease contradicts a candidate, with modular arithmetic for the random-draw counter. Counter evidence is conclusive only when it excludes every competing history, including gap-only segments. A gap in the same running session can also establish the preceding segment as its parent when there was no intervening load. If the evidence falls short, the latest possible history is followed provisionally and a viewer choice can replace it. Play beyond the parent's end extends that timeline. A load into the parent's past forks it. The newest recorded play owns the main timeline.

## A join hour read on both sides belongs to the parent

A session can begin at the hour its parent read last. The game was saved at that hour, and the next session read the save before playing on, so both sessions hold the hour. The parent read it at the hourly update, together with the events that led into it. The session read only the save, after the fact. The collector cannot tell what happened before it attached, so it refuses the session's first interval of events as partial.

The timeline gives that hour to the parent and starts the session's stretch the hour after. Every table, raw or derived, takes the parent's copy, read as the hour happened, and each event is counted once. The session's copy is no fuller: its state is the same save read later, and its events are refused. The session's own reading of the hour is still its baseline: a table the session read there was last read there, and rows the session logged there belong to its stretch.

The timeline takes the parent's copy only when the recorded facts show that the save holds the parent's reading (`recording::links::rereads`). The session must begin at the join hour, the parent must have read no later hour, and the session must have witnessed no load of another hour. None of the save counters the link compares may be behind the parent's reading of that hour. Otherwise the hour stays the session's, refusals included. A session that witnessed a load of an earlier hour joins the hour after it, so the parent's copy of the join hour belongs to a history the load abandoned.

Joins are worked out when a recording is read, so recordings made before this rule take the parent's copy too, and their stored facts are not rewritten. Derived forms that carry state across the join use the same rule to take up the parent's reading of the hour ([0904](0904-loss-ledgers-and-coverage.md)).

[Join evidence](../../crates/replay/src/campaign/live/tests/joins.rs) · [Timeline stitching](../../crates/recording/src/line.rs) · [The rule](../../crates/recording/src/links.rs)
