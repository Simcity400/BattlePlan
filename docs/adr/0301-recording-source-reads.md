# 0301. Recording source reads

Keep map-recording table selection alongside the native and shared authored readers that need it. Selection includes data used by both the deployed and career experience views, and the trigger and effect operands needed by hover text across map modes. The source census follows Rust’s module graph and checks named table reads and typed schemas in macro tokens. Comments and string literals do not count as reads. Viewer table IDs also declare selection, while helper catalogs can contain unrelated families and are checked through typed operand uses. This keeps future reader inputs from silently dropping out of map recording selection.

[Map table selection](../../crates/dashboard-base/src/map_tables.rs)
