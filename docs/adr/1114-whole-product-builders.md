# 1114. Whole product builders

Whole-layer playback products (battle plans, orders, scripted raid offers and music chances) built on workers off the frame thread and delivered to a settle.

## Build whole playback products off the frame thread

The battle plan depends on earlier orders' overlap counters and label positions in drawing order. This makes the whole plan the worker's unit of work. Ordinary plans declare the memo tables. Invasion, active order and labelled paradrop triggers can reach additional recorded tables during calculation. Those tables are learned under the recording's executable tables, and a build that needs new declarations waits for their data. A recording that lacks an input supplies a named refusal. The proof compares label positions and keys with upload generations excluded.

Workers read the map side's committed mirrors. They finish an in-flight build and use the newest available rows for the next build. Reusing the same table allocations can advance how far a plan stands without recomputing its geometry. Work done for an earlier compose cannot count toward the new picture. The battle plan may still draw its prior product during a seek until the replacement is ready. A switch to another viewing country withholds that earlier plan immediately. An ordinary frame may keep an older plan or accept newer rows within its settling policy. A driven whole settle requires the requested hour's rows and returns a named refusal when it cannot obtain them.

Whole layer builders compare both the table identities and any other inputs they read, including time for hourly builders. Reusing a product at a new hour requires the builder to confirm equivalence. Clock is declared explicitly when the builder uses it. A discovery pass may supply a missing table temporarily empty to learn additional dependencies through the same pass. Its output is withheld until the real tables arrive. A build panic is a named refusal and the worker can continue. A stopped worker publishes its refusal in place of an old product. Workers also retire superseded products so freeing large plans and frames stays off the frame thread.

Exact layers such as stock-mode fills represent the hour's own picture. Once a first product exists, each publication waits on the side's thread. A product that stays behind reports the hour it represents. After a wait runs out the side can keep receiving products without repeatedly stalling. Other whole layers report lag without holding the window's drawn hour. A compose starts a new generation, even at the same hour on another branch. A seek to the hour shown that changes none of a layer's rows composes nothing, so its product stands. It owes the scene a reset install. Taking several worker products before the scene receives one must not consume that reset. A closed layer releases the reader and the held product. The fallback full builder can draw until the new view receives its first product where the layer's view policy permits it.

[Orders worker](../../crates/viewer-layers-forces/src/orders.rs) · [Whole layers](../../crates/viewer-layer-core/src/rebuilt.rs) · [Order tests](../../crates/viewer-layers-forces/src/orders/tests.rs) · [Whole layer tests](../../crates/viewer-layer-core/src/rebuilt/tests.rs)

## Evaluate scripted map products off the frame thread

The viewer evaluates raid offers and the viewing country's music chances against decoded rows at the playhead. Its worker reads the recorded trigger inputs and executable metadata. The frame offers the newest eligible rows during apply and joins the result during settle. It passes replaced row and product references to the worker to drop, since releasing the last reference can free megabytes of rows. Closing the reader may join the view store worker, so that also happens off the frame thread.

Raid icons need publication-rate evaluation. The decoded rows are produced by the same step that requests them, which normally puts the icons one publication behind. That interval counts as current for the step. Greater lateness reports the actual hour. The cycle carries work across evaluations and restarts on seek, perspective change, content replacement or time reversal. A whole settle runs the offer cycle to completion and requires music evaluated at its hour if music is enabled. A batch that advances nothing ends the round, including a mod configured with zero batch size. The layer can wait for evaluation of available rows, but waits for a subsequent step to deliver rows still being built. It reports a whole settle timeout with the missing hour.

Music has no corresponding drawing and tracks are chosen minutes apart. Ordinary playback evaluates chances at most four times a second, memoized by identity. Tests step a separate clock. Jobs and results are stamped with a seek and perspective epoch. A panic abandons the failed seek and its cycle, leaving later seeks able to start afresh.

Scripts can read tables outside the declared trigger core. Undeclared reads accumulate table and field masks and suppress that evaluation's product until those inputs are ready. Learned inputs survive closure. Tools that hold the playhead still prime inputs upfront because newly learned lanes only join after the held head. The proof compares the complete product with the direct evaluation of the same hour, records when tables are still arriving, and measures icon age in hours and step costs with and without the scripts layer.

Timing reports accumulate histogram buckets and event counts so diagnostics do not retain a sample for every hour played.

[Scripted layer](../../crates/viewer-layers-political/src/scripts.rs) · [Tests](../../crates/viewer-layers-political/src/scripts/tests.rs)
