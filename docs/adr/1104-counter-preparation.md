# 1104. Counter preparation, reuse and diagnostics

How the map's counters are prepared once per hour, reused across frames and cameras, and reported. Admission and grouping are in [counter admission](1104-counter-admission.md).

## One immutable preparation per hour
Keep camera-independent data per branch, hour, viewing country and required family. The camera's layout reuses the immutable worker allocations. Equal values in a replacement frame cannot authorize borrowing another preparation's row positions: compare allocation identity. A refinement keeps its immutable recorded base and gets a distinct preparation identity. Rebuild only the marker products whose decisions depend on engagement history, from the same captured inputs and family order. Resource acquisition and window state stay in the presented view. Mutable access to a uniquely held base is for fixtures.

Build only families a view can draw. The keyed route path applies when the layers own both land counters and land markers: build reached values by key in the layout and let the worker fill the remaining route estimates after publication. Reuse whole-world inputs across hours per document. Regional air missions can be deferred to the first strategic air layout, built from the same hour's inputs. A reader may build its own copy instead of waiting on another worker, and the first finished value is retained; mission part lookups likewise never wait on another builder. Count made and kept keyed lookups separately. The single-region dominance query reads its own hour, independent of the overlay. Region hovers need dominance sources in every view; mission icons need their extra inputs only when that family can draw. Keep the derived mission part keyed by whether icons were made.

[Hour construction and presentation](../../crates/viewer-counters/src/counters.rs) · [Counter preparation](../../crates/viewer-counters/src/counters/preparation.rs)

## Reuse only while read inputs are provably unchanged
The hour's whole-world counter parts track the table views they actually read. A retained part is reused only when every read view has the same allocation, derived inputs name the same source table views and the extra key matches. Replay those recorded reads into an enclosing capture. A walk without stable view identities, or a failed build, cannot seed reuse. Build outside the lock so competing calls build independently; the last completed build is retained.

Counter geography keys keep the ordered province-state projection, including duplicates. A later positive state takes precedence and a zero does not erase an earlier nonzero value. A cached geographic result holds the immutable map allocations (so addresses cannot be reused, and a copy-on-write edit yields a new key) and the bits of its scalar thresholds. A refused core province read cannot reuse a previous hour's successful geometry. The memo keeps recent keys; an already returned hour can outlive its key.

[Dependency capture](../../crates/viewer-counters/src/counters/carry.rs) · [Geography memo](../../crates/viewer-counters/src/counters/geography.rs)

## Layer products survive layout swaps
The view retains each layer's last counter product while that layer composes a replacement or the frame tables still omit its operands. Drawing through both sources would double counters; releasing early would leave a hole. Layer producers can own specific counter kinds, and the legacy producer then leaves those routes or sources out. A base product stays pending while no base family's cutoff needs it, so an invisible change keeps the current layout and its identity. Kept base layouts hold offers and project against the current camera. Air missions join each product with current table hovers. Land column plans key their source allocation and evaluated rule outcomes, so a plan can survive camera movement. Railway guns are read from their whole product. [Counter offer and plan reuse](1190-camera-motion-candidate-reuse.md#reuse-counter-offers-and-plans-while-the-free-eye-moves)

Off-thread hour preparation can finish after the view received another layered product. Installing it adopts the view's current products and base cutoff state, including a still-pending base input. Cursor and camera projection, hit geometry and native window advancement stay on the frame path. A product on persistent shards copies only the changed shard, keeps a shard's allocation for an equal entry set, skips shared shards when diffing, and keeps keys in ordinal order across shards.

To compare two layouts, compare their layer product identities before paint output; a moved product is named rather than blamed on the layout.

[Persistent shards](../../crates/viewer-counter-kit/src/shards.rs) · [Layer handover](../../crates/viewer-counters/src/counters/layered.rs)

## Presentation from prepared values
Draw base, port and combat batches from their prepared values. Rebuild motion-dependent columns and screen positions for each playback fraction. Native resources and windows are separate from a memo of ordered semantic plans; resources and calls are consumed in the same order every time, and parallel branch reports are absorbed in serial drawing order even if one branch fails. Resolved flag ownership is preserved across the detached adapter while the frame mutably draws its own batches. Each frame applies the naval lifecycle once on its view's windows with the view's presentation clock. A quiet frame advances active family managers and the naval lifecycle from the last drawn columns, keeping submitted quads and reports; quiet families wait for the next drawn frame.

The pointer holds the pressed counter until release, otherwise it follows the hovered one. Each change has a presentation timestamp, and the departed plate's Up effect draws while it runs. Window ticks reset their own active flags while the land pointer state keeps its activity. A redraw on the same camera, tables and view can keep a drawn plate whose column plan is the same allocation; on a new hour in the same view and art, compare stack and style values instead.

## Reports and missing operands
The viewer window, the dashboard's map details, captures, exports and the dump use the same reports. Separate a withheld counter or part from a drawn value with limited provenance. Record combat causes by kind and affected handles, and keep a combat icon until its pass ends, the combat disappears or one side is known empty. A proven positive vision-share result is counted, not reported as unknown. Unknown grouping relations and withheld icon parts stay visible as named limitations. Task-force diagnostics use saved IDs.

Hits and hovers follow actually presented controls. Radar and naval base handlers index by their button's province. Naval progress controls can supply tooltips without a click handler. Some fog and asset counters measure all offered sites, including off-screen anchors. Report unavailable rail-gun census and type operands separately from unknown location inputs, and report moving rail guns and task forces left at their province separately from refused admission.

Missing operands stay local to their families. A fog-content failure leaves fog undecided while other map content stays available. Unknown type-icon relation withholds detailed type tint and leaves the plate neutral. Keep named causes for unknown bases, unsupported controls, unresolved facility sprites, retained naval window lifecycle and missing children. Accumulate one native grid refusal per applicable side, addition or large icon. Reuse retained report storage and compare refusal maps and sets before allocating.

## Parity tests
Differential tests compare retained and fresh preparation over independently advanced native histories. They compare report fields and float payloads by bits, including native bakes, rather than reusing the uploader's equality, and ignore clocks and time-dependent position bookkeeping that settled draws cannot read. Separate counters prove the retained path was taken. Changing one province's allocation makes only its column plan and plates new; a pan moves prepared geometry without regenerating a semantic plan. Clock advancement lets retained native effects settle, and an unsettled effect keeps its owner dirty. A recording-player history lookup takes precedence over a perspective without an answer.

The Map recording profile supplies every table its counters, markers and selections need. Land counters use the recorded model exercise predicate and distinguish a missing or refused value from an inactive one. Missing condition tables withhold the bars, and fog is unavailable without its inputs.

[Independent draw comparison](../../crates/viewer-counters/src/counters/tests/branches.rs) · [Retained and fresh preparation](../../crates/viewer-counters/src/counters/tests/retained.rs) · [Map capture profile](../../crates/viewer-counters/src/counters/tests/capture_scope.rs)
