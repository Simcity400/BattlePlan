# 0906. Recording format evolution

How the row format, the version each spool record and the recording's records section carry, admits its rows, and how retired tables and fields keep their place. The published container has its own format number ([1418](1418-recording-cutover-and-form-cache.md)).

## Read only the current row format

The row format is 1. A reader accepts only its own row format and refuses any other number by name. There is no decoder for an earlier layout. Incompatible lengths, table sets and widths are malformed.

A later addition follows ADR 1418's raw-facts rule: it appends a recorded table or a trailing column, and a recording made before it reads the addition as not recorded ([1418](1418-recording-cutover-and-form-cache.md#3-raw-facts-evolution-rule-and-ci-enforcement)). A control record grows the same way under a new record tag: the reader keeps decoding every earlier tag as it was written, reads what that layout lacks as not recorded, and writes the record back under its own tag in this build's encoding of what it read, so a field the reader drops (a player's platform account name) is never written back; a record holding no dropped field is written back byte for byte. The player-command packet is tag 9 before spans carried game speed and clock actions, and tag 10 after.

[Format admission](../../crates/replay-data/src/format.rs) · [Retired tables and fields](../../crates/replay-data/src/rows/compatibility.rs)

## Keep proven packet hours and retired field positions

Hourly host rows prove the acquisition time of their nested packets. Frame carry applies to staggered tables, so a complete or truncated hourly host captures only the current hour's packets. An unread packet leaves an explicit refusal. A packet carries no hour of its own: writers omit it, allowing identical acquisitions to encode as unchanged and the decoder to establish freshness after a keyframe or seek.

The current layout keeps the position of every field that is no longer captured. Opaque and nested tombstones (`Retired`, `RetiredNested<T>`, `RetiredKept<T>`) read and write nothing. A fixed-width or list tombstone keeps its width and delta semantics, and current writers emit its zero, false, absent or empty value. The catalogue of retired fields names each of these positions.

Retired tables keep their identifiers and type framing reserved and are refused by name in every recording, for example "NavalMineLevels is retired and no longer recorded". This covers the reserved transport and nearest-base tables and `PowerSpendTotals`.

The table registry points to typed operations compiled by the table owners. Each row crate compiles the operations of its own tables, so no crate instantiates every table's operations. The dispatch is once per table and operation, with the row loop inside the typed function.

[Packet codec](../../crates/replay-data/src/kit/extended_rows/packet_hour.rs) · [Retired row fields](../../crates/replay-data/src/kit/rows/retired.rs) · [Reserved split rows](../../crates/replay-data/src/naval/reserved_split.rs) · [Table operations](../../crates/replay-data/src/kit/rows/ops.rs)
