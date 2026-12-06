# 0308. National focus history

Current, completed and dated national focus state, read from the country root and folded for the dashboard.

## Read current and completed focus from one authenticated country root

The current focus and completed roster use the same authenticated progress object. The reader retains the complete signed fixed-point progress even while the country has no active focus. It carries the native pause byte and preserves the completed-focus vector's order. The game's daily update publishes these values before the hourly callback returns, so acquisition reads the existing state and requires no completion hook.

Summary and completed-definition reads can fail independently after root authentication. Where available, advisory worker storage lets the reader batch exact fields. A failed speculative batch permits one pass through the serial reader. The caller authenticates and enumerates countries and owns each output buffer. A token is stored in full or omitted, and the first omitted token contributes to the byte demand so the worker can grow the arena without reading the missing suffix.

Synthetic governance fixtures preserve a separate layout for country selection fields and their pointed-to data. Guarded-call counters use thread-local baselines. One field-only gather counts as one guarded entry for all its operands. One-shot faults target the speculative gathers without affecting the serial oracle. The focus oracle keeps the frozen serial implementation and checks a failed summary definition and a failed completed definition separately.

[Focus acquisition](../../crates/engine-focus/src/cnational_focus_progress.rs) · [Batch tests](../../crates/engine-focus/src/cnational_focus_progress/batch_tests.rs) · [Governance fixtures](../../crates/engine-governance-tests/src/kit.rs)

## Date focus completions by continuity of the recorded list

The focus products share one fold of the `Focus` and `CompletedFocuses` histories per tag holder and branch stretch. They read the hours where rows change, with an opaque cell fetched at its write hour. Reading native focus lists respects their 512-byte token limit. Dated completions require an observed hour immediately before an append to the same holder's list and tree. A reset, holder change or missing hour can hide a completion, so newly seen entries after those transitions stay undated. Existing completion dates survive a missing hour when their earlier evidence still applies. Progress and its previous day's rise require matching holder and active focus evidence.

Whole history, hourly state and order pages read the same fold. An order-page request must present the hourly page counts it received, so it cannot browse a different order under stale counts. The four focus inputs are checked individually for refusal or partial rows. Dated focus presentation reconstructs an exact hour and refuses a run that witnessed a different campaign, even if a later read leaves the identity unknown. Reconstruction misses share one serialized pass, while cached hours remain available without waiting for it. Already verified preparation frames use the same presentation boundary.

National and continuous focus databases may name different focuses with the same token. Completed and current focuses use the national database. Continuous focuses use the continuous database, with its own missing content and cache. Static content provides authored duration and country-independent text. Visible titles that require country scope keep their dated reads and explicit refusals. The artwork reply measures escaped JSON before retaining lazy items to enforce its actual size limit.

[Focus history](../../crates/dashboard-politics/src/products/focus.rs) · [Focus presentation](../../crates/dashboard-politics/src/products/focus_artwork.rs) · [National focus product](../../crates/dashboard-politics/src/products/national_focus.rs)
