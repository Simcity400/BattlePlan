# 0306. Dashboard contract and checks

The generated TypeScript contract, its field documentation, and the reply checker and its timing.

## Share dashboard histories and generate one transport contract

The query service answers series and product requests from the recording. Indexes belong to the open recording and its runs so windows that overlap a run can reuse the same history. Opening builds independent run histories and timeline indexes in parallel. A first read can load a missed history, and the context can retain it past the original borrow. Some indexes keep only the preparation data their readers need, such as a division template from its first log witness and an ended casualty lifetime's final counters. Followed requests resolve a recording path rather than a lease.

The exporter combines shared transport declarations and every product's request and reply declarations into one deterministic TypeScript file. A shared type name is emitted once. Two different declarations with the same name refuse generation, because accepting either one would discard part of the frontend contract. The export feature is only needed for contract generation. The dashboard's contract test writes the file into the worktree it runs from when `BATTLEPLAN_WRITE_CONTRACT` is set, and otherwise fails on a stale one.

The producer may automatically retry named capacity and transport refusals, including a refusal with appended advice. Other failures remain visible until retry or a context change. Maintain the retry messages as part of the shared transport contract. Tests use the viewer's allocator. Test localisation reads use folder layers, and preparation test fixtures avoid durability work that they do not observe.

Offline content checks run in registry order with the product readers and the recorded content stack. They report products with no offline inputs and name any runtime-only limitation. A missing authored flag candidate continues the fallback search quietly. An authored file that refuses to decode is a diagnostic. Try the null-group candidate only if every group/set was absent, and report one visible fallback per tag.

The development bridge exposes the data service over stdio and has a separate folder-picker mode. The benchmark aligns its sampled step ends with storage block boundaries so a fixed number of steps can fill the selected preparation window. It caps the clock advance by the newest prepared hour to keep the independent clock from eliding a test step. Reply checking independently serialises service replies, compares supported requests with a reference transcript, assembles tiled responses as the UI does and accounts for index and catalogue setup separately. Transport preparation metadata is excluded from the data comparison.

[Request histories](../../crates/dashboard/src/answer.rs) · [Contract generator](../../crates/dashboard/src/contract.rs) · [Content checks](../../crates/dashboard/src/content_check.rs) · [Reply checker](../../crates/dashboard/src/bin/reply-check.rs)

## Preserve exported dashboard field documentation as metadata

The dashboard TypeScript contract includes field and variant documentation in the declarations produced by `ts-rs`. The export check compares the generated file byte for byte. Rust line documentation already expands to a `doc` attribute before the derive sees it. Keep the exact attribute values in source for verified export consumers so their generated descriptions and Rust documentation remain stable.

Each original line remains a separate `doc` attribute in the same order. The generator formats a single multiline value differently from a sequence of values. Decisions about why a field is timed, withheld, or encoded a particular way are recorded in the relevant subsystem ADRs.

[Dashboard type export](../../crates/dashboard/src/contract.rs) · [Generated contract](../../ui/src/generated/dashboard.ts) · [Export check](../../tools/smoke.ps1)

## Compare dashboard responses using recorded exchanges

Replay reference transcript requests against the candidate. The first line identifies the transcript format, family, revision, and branches. Subsequent lines contain the exchanges and any unordered result paths. Compare complete values, with absent properties distinct from null, ordered arrays compared positionally, and only explicitly unordered paths counted as multisets. Ignore paths by structural pattern, with a wildcard covering all array elements at that position. Exclude ignored members before counting an element in a multiset. Compare integers exactly, floats by their stored bits, and mixed numbers only where the float exactly represents the integer.

For a tiled chart, assemble the same view the UI draws, and charge the sum of its tile requests including serialization. UI assembly is outside service timing. Serve ranking charts that change membership by bin through their original request. Count tiles alongside timed exchanges and keep timing by report product and series family. Mark reference answers with null data as pending, apart from refusals and absent fields. Keep storage time, reply time, and index setup time distinct.

Time the live service only if a host installs its timing sink. Queue time ends at loader start. Compute time ends when the reply is ready and delivery lasts until the host receives its final fragment. Total time covers admission to the final outcome, including cancellation or error. Internal phase times are nanoseconds relative to admission and reports use milliseconds.

Time-series windows use a fixed grid of four recording blocks, independent of campaign duration. Request visible windows and the one ahead. Window endpoints are inclusive and intersected with the timeline. Focus replies keep completion hours as observed upper bounds and compress equal adjacent progress. Focus progress is exact signed fixed5 days of work, including the daily increment and any work banked on idle days.

[Reply checker](../../crates/dashboard/src/reply_check.rs) · [Request timing](../../crates/dashboard/src/service/perf.rs) · [Window grid](../../crates/dashboard-world/src/products/windows.rs) · [Focus reply types](../../crates/dashboard-politics/src/products/focus_dto.rs)
