# 0701. Guarded native memory reads

Guarded foreign copies, scalar and array reads, lexer witnesses, certified reads and the native helpers that compile the guarded copy layer on Windows and Linux.

## Compile and retry guarded native reads

`pkg/sys/native/windows/reads.c` provides the guarded copy helper on Windows, compiled with structured exception handling so an unreadable game page returns a fault status rather than crashing the game process. On native Linux, `pkg/sys/native/linux/reads.c` provides the guarded read surface (using a fault handler scoped to the closed capture gate in the live collector rather than per-read system calls).

Native readers copy bounded groups to reduce the number of guarded reads. If a grouped copy fails, each reader may retry that group once in its original serial order. A persistent fault therefore reaches the same outcome as the serial reader. A transient fault can recover without dropping any member. Naval order-of-battle is an exception because its read can continue past a bad span.

Read-ahead records a census slot and one link for use at that slot's normal turn. Prefetching can hint a reachable nonnull link without committing it. An unread link uses the original read path, and a failed speculative read gets one counted retry when consumed. Keeping the ahead state keyed to the requested slot prevents prefetched data from replacing another slot's observation.

[Windows guarded reads](../../pkg/sys/native/windows/reads.c) · [Linux guarded reads](../../pkg/sys/native/linux/reads.c)

## Keep Blood ownership separate from guarded foreign reads

Scalar and struct reads copy bytes into caller-owned storage rather than borrowing foreign game memory directly. A native read can contain a foreign source fault without establishing that the source is immutable. The source address must pass null, overflow and host canonical-range checks (x86-64 sign extension of bit 47). A range crossing the gap between the two canonical halves is refused. On Windows, a noncanonical fault can report an unknown address that the source-range exception filter cannot attribute to the requested span. A partial failure exposes no scalar or initialized destination.

Batch descriptors and source selectors are immutable and outlive the call. Scattered copies send only the initialized metadata prefix. Prepared copies carry checked descriptor, comparison and destination bounds. Record gathers require matching `@repr(C)` layouts covering every destination. The source preflight admits only the field prefix that passed address arithmetic and canonicality, including the fields of a partial final row. The native reader still decides source readability within that prefix and stops at the first fault. Thus an earlier inaccessible field takes precedence over the later address failure without evaluating invalid or later metadata.

Optional lookahead hints use already selected addresses. They make no memory observation and cannot consume a Windows guard. The processor hint treats an arbitrary integer address as advisory, including a noncanonical or unmapped one.

[Memory reader](../../pkg/engine/memory/memory.blood)

## Preserve native read order while borrowing and batching

Readers can gather independent fields after their addresses are selected. A guarded copy reports its complete fields in original order, may partly write the first failed field, and leaves everything later untouched. Empty fields complete without a source observation. A scalar result is returned only after its exact bytes are present. Owned bytes and optional caches must produce the same observations. Recording adapters keep their own observation and accounting before using an optimization.

Building a record layout checks destination geometry up front. Source address errors are checked in field order, so an earlier read failure still takes precedence. Packed layouts require ascending, nonoverlapping spans and map only contiguous acquired bytes of complete records. When rows are independent, a failed record does not prevent later records from being gathered. A payload prefix is never treated as a completed row.

The per-field batch remembers its first failed field and never retries that field. Fields after it resume as independent scalar reads only on first use. A speculative field outside the selected path cannot withhold a result. No allocation is needed from the acquisition thread.

Strings use an inline union or heap storage selected by capacity (MSVC `std::string` layout on Windows; libstdc++ layout on native Linux). The length excludes the terminator. Read bytes exactly, including embedded bytes, without conversion or truncating text to a chosen limit. Validate the header and terminator in the reader's original order. A late address or range failure still leaves the earlier control observation available. An unreadable or malformed string publishes no length.

Ordered set and map walks use native links and the native count (MSVC sentinel-node layout on Windows; libstdc++ header-node layout on native Linux). Left links lead to the first node and parent links help find successors. The count bounds the successor walk and does not itself authorize allocation. Walk the map with a stack-only cursor and preserve named structural failures.

[Record rows](../../pkg/engine/memory/rows.blood) · [String reader](../../pkg/engine/memory/text.blood) · [Tree traversal](../../pkg/engine/memory/tree.blood)

## Preserve ordered array failures and require stable lexer witnesses

An array's native header (`CPdxArray`) has independent capacity and live count. An exact header copy can be decoded without another read. Validate the requested slice and extent, including an empty slice at the array end. A complete copy demands exactly the live count. A prefix caller must request its truncation explicitly. Pointer batch consumers receive the copied prefix in original ordinal order, including null entries. A later failed field cannot displace a consumer's earlier refusal. Counts read from game memory are checked against bounds before allocating output buffers so torn reads cannot request gigabytes of memory.

Copy the reverse lexer dictionary between two matching writer-free witnesses inside the hourly update. Dynamic insertion changes the count before writing reverse names, and lookup rebuild may also change the extent. Witnesses capture those facts and independently prove that the members of the batched header occupy the expected live layout. Publish the native ordinal and exact copied bytes, including an empty or reserved entry, with no resident native pointer. The static long-fixed token is emitted as fixed15 numeric text in the game's serialization. Check each string header's terminating byte separately. A stable capacity shortage may retain a complete prefix. A changing mutation witness invalidates the prefix and its growth demand. A declared string length is not allocation evidence. A fixed-scratch probe certifies only an immediately readable bounded growth step, discarding those bytes and stopping at the first refusal.

[Native arrays](../../pkg/engine/memory/list.blood) · [Known layouts](../../pkg/engine/memory/known.blood)

## Publish reusable reads only after their writer certificate closes

A reusable observation needs a writer certificate that includes the input identity. The certificate provider owns that guarantee. A matching current certificate allows the cached value to carry because it excludes both relevant writes and identity changes.

A fresh read starts with a pending certificate. The reader first revokes the previous proof, then admits a replacement proof only when the read succeeds and the certificate remains unchanged. Abandoned reads, failed partial writes, or missing certificates require the next caller to read again. This lets the worker reuse its storage without mistaking the remaining bytes for a certified observation.

[Certified reads](../../pkg/engine/memory/kept.blood)
