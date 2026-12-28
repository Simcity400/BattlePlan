# 1418. Keep released facts readable

A player can send a recording to someone who has a different version of BattlePlan. A newer reader needs to know which questions the older recorder could answer. A missing column and a column full of zeroes give different answers.

## Decision

The header names the container format. Read format 1 and formats 6 through 8. Refuse development formats 2 through 5 by name. A newer format needs a newer reader. Opening a file never upgrades it.

Keep the meaning, wire number, shape and keys of a recorded table. Add tables at the end of the registry and columns at the end of a row. Leave a retired number taken. When a recording predates a table or column, report its absence. A different meaning for an existing number needs a different format.

Keep the [released schema](../../pkg/record/schema-v1.json) with the reader. The [schema check](../../tools/check-recording-schema.py) compares it with the base of the change. Check the writer and reader together on a recording from before the change.

An answer worked out from the recorded facts can change without changing those facts. It carries its own version. See [ADR 1459](1459-recording-finding-tables.md).

[Header](../../pkg/record/file/container.blood) · [Tables](../../pkg/record/tables/rows.blood)
