# 0901. Columnar container

How a `.battleplan` file commits revisions, recovers after a crash, and lays out extents, lanes, blocks and spans so a reader can validate and address each piece on its own.

## Publish revisions with a durable footer
A revision appends and syncs its extents, writes and syncs its resume slot, appends and syncs the root, then appends and syncs the footer. The footer commits the root. `commit_with` runs its preparation callback after the root is durable and before the footer, so an interrupted commit still recovers to one of the two revisions. An interrupted write leaves its tail beyond the committed footer. A revision that leaves owner state intact may carry an earlier resume slot. Finalization embeds per-family final state, commits a root with no resume slot, and removes the state sidecar.

Readers open the newest saved revision; writers may open the latest even while unsaved. An unsaved root names the prior saved revision by number, length through its footer and root digest, and the reader reports a broken reference. With no saved root there is nothing to open. Saving appends a root; discarding truncates to the saved length. Revision numbers increase, also across file replacement. Sections and resume slots are checked against their owning schema versions: a mismatch is reported by section name, and an unknown section kind makes the root unreadable.

[Container](../../crates/replay-columnar/src/container.rs)

## Keep resume state in a two-slot sidecar
Each of the sidecar's two headers seals slot sequence, offset, length and payload digest. A new payload is placed clear of the slot the previous root names; sync payload first, header second. With no slot to carry, a replacement takes the older slot. An incomplete sidecar with no slot is initialised afresh, and bytes after both payloads may be truncated. Listing verifies headers, newest first; a reader also checks the payload digest before a slot is visible.

Recovery scans footer candidates backward for the newest root whose slot matches and verifies, or a finished root with no slot, then truncates after that footer. Resume takes the slot sequence from that root, so the next write may overwrite an uncommitted slot but never the recovered one.

[Resume slots](../../crates/replay-columnar/src/container/state_file.rs)

## Bound the cost of recovery and decompression
The footer scan overlaps search blocks by the magic length minus one. All candidate root hashes share a budget of twice the file length, so a long tail of footer-shaped bytes stays cheap. A short read from a file changing underneath is an I/O error. Zstd frames declare their decoded size; decompression grows in 128 KiB steps up to that size. The root records the compression level only when every compressed extent agrees and the level is known; older roots without the field read it as absent, and resuming at another level clears the claim.

## Index sections with bounded frozen levels
Roots order sections by kind and id. World-log, records and facts are singletons with id zero: the world log holds one directory per run in run order, records hold opaque campaign controls, facts carry packs oldest first. Family answers and final states use the family id. Catalogues hold ordered id maps in chunks of first id, count and length-prefixed keys; the next chunk starts at the next unused id. A map restore point carries hour, ordinal and owner-chosen cadence in its extent tags, is stored with its owner's codec or one zstd frame, and its writer continues at the next ordinal on reopen.

Frozen section extents are appended once. Each level holds fewer than 32 entries; a full group becomes one index page on the level above, and lookup reads higher levels first. At most twelve levels bound a section to 2^60 extents, and reachable extents are bounded by committed bytes. An index verifies each entry's level, owner, monotone byte order and end within the committed length. Open extents follow the frozen ones and the next revision may replace them. The owning section assigns tags of opaque data. `put_from` copies through a bounded buffer, and an appended extent is unnamed until the writer adds it to a section.

[Catalogue](../../crates/replay-columnar/src/container/catalogue.rs) · [Restore points](../../crates/replay-columnar/src/container/restore_points.rs)

## Validate every extent before decoding it
An extent carries location and length, kind, scoped tags and the first 128 bits of the BLAKE3 digest of its stored bytes. Readers check the location lies within the committed file and the digest matches before decoding. The footer stores root offset, stored length, digest and magic.

Extent tags name the table for units, restores and summaries. The ordinal tag is the first ordinal for units, clocks, pages and summaries, and the last for restores. Extents without an ordinal range cover zero. Index extent streams name their tree level.

[Envelope](../../crates/replay-columnar/src/envelope.rs)

## Lay runs out as blocks, spans and lanes
Only a run's last block may hold fewer than 720 ordinals, and a span page indexes sixteen blocks. A block's clock writes per-ordinal flags before metrics. Table lanes hold independently addressable units, end-of-block restores and summaries. Span directories locate clocks and table rows; span indexes store those row bytes without outer compression.

Each block page names its clock, per-table parts and summaries, restores, status runs, strings and chain, each frame with its own location, length and digest. The block chain hashes the previous chain and this page's body, whose references bind the frame digests. Strings are read from independent chunks of about one MiB, cut between strings once the raw target is reached; each chunk stores its first id and length-prefixed strings. A span directory holds block heads and the span's terminal chain. A table row in the span index is readable alone and lists the table's blocks in order and its higher summary pieces by level. The run directory is rewritten each commit and names closed spans and the open span's block pages. The first restore comes from the first block. A finished partial span keeps its summary pieces one level above block summaries.

Clock, summary and unit leaves share one LEB128 encoding, with signed values zigzag encoded first.

[Leaf integer encoding](../../crates/replay-columnar/src/block.rs) · [Lane](../../crates/replay-columnar/src/lane.rs)

## Keep epoch reasons open
The recorder may add epoch reason codes without readers knowing the list; preserve unknown codes. Load starts a game branch, rewind changes the parent, a world rebuild may happen within a session, and continuation resumes the same campaign in a later session. Crash recovery starts the next hour-log generation; admission refusal and an earlier write failure have their own restart reasons.

## Seed chains from an immutable identity
The immutable identity seeds the extent chains and holds the table schema digest, campaign identity, recorded content and mod stack, and capture mode. The schema digest covers the ordered column kinds of each table. A prefix digest accepts only the same tables with no more columns than the full schema. Capture identity decodes without the final recording's version, because collector and recorder share the capture row format; a recording header requires a supported container version. Table units are per-column streams ordered entity by entity.
