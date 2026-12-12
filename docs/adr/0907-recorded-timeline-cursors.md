# 0907. Separate stored segments from playback timelines

The recording keeps physical segments so loading a save never rewrites their hours. Playback builds timelines from them. At the save's hour, linking compares the recorded clocks' save counters to the first clock seen after load. A decrease contradicts a candidate, with modular arithmetic for the random-draw counter. Counter evidence is conclusive only when it excludes every competing history, including gap-only segments. A gap in the same running session can also establish the preceding segment as its parent when there was no intervening load. If the evidence falls short, the latest possible history is followed provisionally and a viewer choice can replace it. Play beyond the parent's end extends that timeline. A load into the parent's past forks it. The newest recorded play owns the main timeline.

[Join evidence](../../crates/replay/src/campaign/live/tests/joins.rs)
