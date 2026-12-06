# 0801. Playback measurement and benchmarks

The desktop's presented-playback performance log and the measurement boundaries of the playhead benchmarks.

## Measure presented playback from one time window

Opt-in desktop playback logging puts host and page records into a shared wall-time domain with separate viewer outputs. A writer thread keeps disk waits off page and service threads. Its queue bounds bytes and counts lost records. Lost records keep their reported time range so summary windows can account for overlap. A lost page loss-record still contributes the count it reported. Each run uses its own viewer output set and waits for the page and relevant viewer outputs to drain before summarizing. Exit uses the ordered flush when possible and writes a fallback summary if that path did not run.

The summary measures the last start-to-stop or start-to-end window. Play, pause, speed changes, and seeking divide time into playing intervals. A viewer contributes only when active, and its acknowledged frames must belong to the same seek and show progress since it became active. An unchanged acknowledged position leaves a stall open. Uncovered playing time contributes zero progress, and overlapping record losses or an unanswered final page flush identify incomplete evidence. Page-frame lateness counts whether the preceding frame had already been rendered within a refresh to distinguish loss after the main thread from a missed main-thread deadline.

[Desktop performance log](../../crates/dashboard/src/service/perf.rs)

## Separate playhead preparation and consumption measurements

The log lane bench prepares synthetic recordings in memory and measures selected append, forget, seek, held-state, and demand-row paths. It fetches each step's parts outside the timed walk. The fixtures include lone forgets, forgotten runs and quiet intervals to distinguish costs. One timing variant reads the same parts directly to separate cursor work from lane bookkeeping.

The recording benchmark can open a whole recording, one run, or a span with prerequisite restores. `check` compares lanes and mirrors against direct rebuilds and compares sampled seeks with steps. `check --passing` compares passing rows against an hourly reference. `time` isolates table stepping, while `seek` separates restore and replay work. `play` drives a consumer frame loop and measures preparation lag, stalls and rebuild swaps. The optional second reader tests changes in selected columns and tables during playing, paused, and sought states. `join` measures the latency for a second reader to receive its initial reset. The consumer moves retired mirrors to a dropper so freeing them is outside its measured apply path.

[Log lane benchmark](../../crates/playhead/src/bin/log-lane-bench.rs) · [Recording benchmark](../../crates/playhead/src/bin/playhead-bench.rs)
