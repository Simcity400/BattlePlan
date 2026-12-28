# 0906. Recording format evolution

How the row format, the version each spool record and the recording's records section carry, admits its rows, and how retired tables and fields keep their place. The published container has its own format number ([1418](1418-recording-cutover-and-form-cache.md)).

## Read only the current row format

The row format is 1. A reader accepts only its own row format and refuses any other number by name. There is no decoder for an earlier layout. Incompatible lengths, table sets and widths are malformed.

A later addition follows ADR 1418's raw-facts rule: it appends a recorded table or a trailing column, and a recording made before it reads the addition as not recorded ([1418](1418-recording-cutover-and-form-cache.md)). A control record grows the same way under a new record tag: the reader keeps decoding every earlier tag as it was written, reads what that layout lacks as not recorded, and writes the record back under its own tag in this build's encoding of what it read, so a field the reader drops (a player's platform account name) is never written back; a record holding no dropped field is written back byte for byte. The player-command packet is tag 9 before spans carried game speed and clock actions, and tag 10 after.

[Table format](../../pkg/record/tables/table.blood) · [Row definitions](../../pkg/record/tables/rows.blood)

## Keep proven packet hours and retired field positions

Hourly host rows prove the acquisition time of their nested packets. Frame carry applies to staggered tables, so a complete or truncated hourly host captures only the current hour's packets. An unread packet leaves an explicit refusal. A packet carries no hour of its own: writers omit it, allowing identical acquisitions to encode as unchanged and the decoder to establish freshness after a keyframe or seek.

A retired column keeps its position and its encoding. The reader can still take an old value. New rows leave it blank. [Retired text](../../pkg/record/rows/recorded.blood) is always written empty.

[Retired tables](../../pkg/record/tables/schedule.blood) keep their identifiers. A request for one gets its name and the reason it is missing. This covers the reserved transport and nearest-base tables and `PowerSpendTotals`.

Choose the row type once per table. The loop over rows can then use that type for every cell.

[Packet codec](../../pkg/record/codec/reader.blood) · [Row flags](../../pkg/record/rows/flagged.blood) · [Table registry](../../pkg/record/rows/tables.blood)
