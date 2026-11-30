# 1121. Read live rows visible at the head

Live combat and hover reads come from the active map side's mirrors. If a reader lacks a table or declared fewer columns than its leaf needs, discard that answer, widen or add the declaration, and wait for a view that contains the inputs. Preparing weather temperatures precedes building the province hover text. The map's current visible hour bounds the live hover even if newer mirror frames are already prepared. An open reader can re-evaluate when its worker's result arrives, without requiring a new mouse event. Closing a hover releases its view and worker. Capture keeps the reader until capture ends so the saved frame can show the completed input or its refusal.

The tests drive mirror steps and wait for named states using a deadline, independent of wall-clock sampling cadence. Tests that join a process-wide worker family serialize that join so each case observes its own workers. An undeclared table that is already mirrored can form the reader's view at the held hour on the next step.

[Combat reader tests](../../crates/viewer/src/playhead_host/views/tests/combat.rs) · [Hover reader tests](../../crates/viewer/src/playhead_host/views/tests/hover.rs)
