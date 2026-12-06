# 0804. Recording test fixtures

Synthetic writer stores and recorder journals built through each table's schema and the recorder's real codecs, for tests.

## Reconstruct writer test stores from the schema and recorded state

Shared writer fixtures use each table's schema and support state rows and append-only logs. Writer observations list keys that were actually set or deleted. A recorder resume fixture reconstructs the stopped store as the recording would, including active table rows and the string dictionary. Tests can also reconstruct the tables while supplying only their held strings. A log is appended to or forgotten by ordinal. A state table is updated by key, and unprovided fields of a new row remain unrecorded. A fixture can set only selected fields without overwriting the existing row's other cells. Test projections follow the table's key or append order so comparisons are stable. [Writer fixtures](../../crates/recorder-derive-framework/src/testing.rs)

## Build synthetic journals through the recorder's real codecs

Offline recorder tools and tests share synthetic completed, interrupted and resumed captures through dev dependencies. The fixtures do not carry installed game data. They identify each load and publish an hourly clock witness before its frame, including when replacing a closing detach with an additional load. Each campaign segment uses its normal journal name and can omit the ending record to represent a failed collector. A map event interval begins at the prior hour so adjoining test frames remain continuous.

Recorded singleton tables get a row or a named retirement from the current registry. The synthetic collector refuses derived tables so their writer remains the recorder, which prevents an added singleton or derived table from invalidating existing fixtures. The synthetic envelope uses the same identity as comparison tools. The CLI's offline derived test still resolves movement content when no mover was recorded, matching the content requirement of the production command.

[Shared fixtures](../../crates/recorder-test-support/src/test_support.rs) · [Recorder derivation CLI tests](../../crates/recorder/src/derived_command_tests.rs)
