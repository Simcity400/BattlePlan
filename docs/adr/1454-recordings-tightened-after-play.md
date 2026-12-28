# 1454. Pack settled sections together

Two runs of the same campaign often have much the same keys, text and starting state. Compressing each on its own pays twice for much of what they share. Compressing the whole file together would make a jump to one hour read the hours before it.

## Decision

A settled section may use an earlier section as its compression dictionary. Store where that base lies and check it before use. Keep the base small enough to read in one step. Put columns read together close together. An extra snapshot can shorten a seek, but it has to earn its space alongside the [findings](1459-recording-finding-tables.md).

Keep the recording's identity and the evidence for every join across a change of layout. A repack writes to a separate file. It refuses a damaged latest revision, since packing the last readable one in its place would throw away the player's latest hours. Keep the original until the replacement has been checked.

[Packing](../../pkg/record/write/tighten.blood) · [Layout](../../pkg/record/write/treat.blood)
