# Live packing budgets

Live packing owns its workers and caps playing work at four active CPU credits and 32 MiB/s of logical I/O. Catch-up leaves Windows background mode while keeping the playing limits. Final promotion releases them, with workers refreshing their state at work boundaries and inside long operations when the coordinator cannot sample progress. Packing waits out the game's hourly tick at those boundaries. Progress on long reads and compression checks the gate each 64 KiB before calling anything that may lock. I/O is charged once for the actual bytes transferred, including short operations. Limiter waits are the sum across threads, while phase metrics are coordinator wall time exclusively within phases entered after Stop.

Offline helper work consumes available credits while retaining one for the calling thread. Credits are returned even if work ends early. A failed helper spawn leaves work for the remaining lanes. Workers complete their batches without waiting for the coordinator to feed or accept entries. Errors, panics and ordinary results are observed in item order. Closing a lane always wakes its workers to stop.

[Packing budget](../../crates/replay-settings/src/packing.rs) · [Progress gate](../../crates/replay-settings/src/progress.rs) · [Recompression](../../crates/replay-files/src/recompress.rs) · [Recompression tests](../../crates/replay-files/src/recompress/tests.rs)

