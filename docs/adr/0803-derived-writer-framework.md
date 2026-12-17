# 0803. Derived writer framework

How the recorder runs derived writers over recorded tables: when they run, what they watch, how they own tables and logs, what happens on error and resume, and which recorded definitions they may read.

## Writers run on witnessed input changes
Recorded tables are applied before writers run in dependency order. A writer sees the current inputs and the outputs of writers before it. It runs on the first hour, on return from unavailable inputs, and when a watched input changes. An hourly writer may also run to expire one-hour rows or advance a time window. A skipped eligible hour leaves cells and status unchanged. A writer missing a required table or definition is withheld with that input's user-facing reason, and reads whole inputs when it becomes eligible again. A definition change makes each declaring writer fresh on its next hour.

[Framework](../../crates/recorder-derive-framework/src/framework.rs) · [Registry tests](../../crates/recorder-derive/src/tests.rs)

## Watch kinds
- `Changed` watches row and selected column edits.
- `Deleted` keeps the cells present at deletion, not overwritten values.
- `Dropped` keeps both; the first prior value of a rewritten cell stands for the value before the hour.
- `EveryRead` sees a read stamp for the hour even when cells are identical. An unstamped section supplies no read.
- `Appended` is only for logs and is the only way to watch one. An incomplete log can supply the output's default status and reason unless the writer gives its own.

Separate readers keep an input's schema apart from the derivation that consumes it.

[Framework](../../crates/recorder-derive-framework/src/framework.rs)

## One owner per table
Each table has one owner and declares the state or log path its schema and store need. The framework lends state tables to the writer for its hour and applies each set at once. Equal values produce no operation. Changed state is emitted in canonical key order whatever the order of the writer's calls. A writer reads its own output through `Rows::table`, which sees the hour's updates; `Hour::table` is for inputs. Duplicate sets, the wrong table kind, or reading an owned table as an input are refused. An exact derived sum that does not fit its output value is withheld at the cell.

[Framework](../../crates/recorder-derive-framework/src/framework.rs) · [Shared writer operations](../../crates/recorder-derive-framework/src/forces.rs)

## Data errors roll back and withhold
A writer's data error rolls back its state changes and discards pending log operations and strings. Its tables are withheld for the rest of the run; other writers continue. A non-data error may propagate to the recorder. Allocation accounting charges the writer for its computation and the store for the rows and strings it keeps. Writer strings use their own ID region from bit 31 (`DERIVED_STRINGS`). Opaque and list values pass to the store when a cell takes them.

[Framework](../../crates/recorder-derive-framework/src/framework.rs) · [Framework tests](../../crates/recorder-derive-framework/src/framework/tests.rs)

## Resume matches the uninterrupted run
A run starts with fresh writers and empty derived tables. A resume restores each writer's version and withholding, strings, and any bounded state it needs. Missing or incompatible writer state withholds that writer by name. `prime` runs after `load` against the committed tables without emitting rows, so the next hour compares as in the uninterrupted run. Due-only and unconditional scheduling must produce byte-identical output.

[Framework](../../crates/recorder-derive-framework/src/framework.rs) · [Framework tests](../../crates/recorder-derive-framework/src/framework/tests.rs)

## Logs track append ordinals
On the first read of a run a log reader gets the listed rows as backlog; later it gets new appends and forgotten ordinal runs. An in-place replacement forgets the old ordinal and appends the same logical key; a consumer either updates keyed state or counts the append, per product. No source cells survive a forget, so a derivation that needs them copies the fields into its own table at append time. Restored log state is the count and the listed ordinals. `prime` receives no appends.

A writer stages appends and forgets for the hour and lands them on success: appends take ordinals in insertion order, then forgets apply as ordered ordinal runs. A writer may forget rows appended in the same hour. It may not forget an unavailable or already forgotten ordinal, write a log as state, or reuse a key within its declared lifetime.

[Framework](../../crates/recorder-derive-framework/src/framework.rs) · [Log parity tests](../../crates/recorder-derive-framework/src/framework/tests.rs)

## Log key lifetimes
Run-keyed logs keep keys in ranges and persist them across block resumes. Hour-keyed logs carry the write hour in their key, verify it on append, and keep keys only for that hour, so a product whose key space already separates hours does not grow a historical key set.

[Framework](../../crates/recorder-derive-framework/src/framework.rs)

## Writers read only declared recorded definitions
Writers read numeric facts and content definitions from the recording's game facts pack. A writer declares the kinds it uses and whether each is required; only declared kinds are read. Each kind has its own reader, and a failure or panic gives a named absence for that kind. A required absence stops its writer; an optional one is passed to the writer to apply to its output. A resume gives the writer the same definitions before it loads its saved state. A repeated identical definition does not reset a writer. Definitions are read through the session's verification, so a later session whose game proved a different set of layers rebinds them, and the dashboard forms its runs write, from the same pack before its first hour, and a content definition a layer the game did not prove could change is absent by name.

The pack is passed in memory when available or read in bounded ranges from the recording; installed game folders are never read. Province area is counted by streaming the province raster. Sub-unit requirements come from the pack's small fact, not the equipment database. Named defines are read in their declared form: integers as recorded, fixed5 as raw integers. A province's strategic region resolves only when exactly one distinct region claims it; a repeated claim by the same region is not ambiguous.

[Definitions and readers](../../crates/recorder-derive-framework/src/framework/definitions.rs) · [Writer admission](../../crates/recorder-derive-framework/src/framework.rs)
