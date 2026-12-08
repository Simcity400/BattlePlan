# 0906. Row and nested value codecs

How recorded rows and nested values are encoded, framed and decoded, including changed-row masks, stepped numbers and partial reads.

## Encode changed masks without revalidating whole rows

A row field can be unrecorded separately from every native value, including empty and `None`. Constructors for current producers start with a recorded native default. An older layout fills absent fields with unrecorded and carries field presence alongside the decoder's row format. The snapshot's layout supplies presence. A restored whole opaque field recognizes its retired empty payload and can re-encode that payload byte-for-byte. Other nested values use their own structural framing within the parent's bounds.

Declare field position, field type and optional display step together in each typed codec. Wire visitors expose stepped values as step counts, and reading scales back to native units. Both sides of a stepped numeric delta are rounded first, making the delta a whole number of steps. Exact signed numeric differences use zigzag varints. A partial read leaves unselected members at their defaults and cannot assert whole-row validity. Some types need the full decoder and cannot patch a partial row in place. Const field names and masks keep callers aligned to declared positions. A shared error helper names the field without compiling a closure for every schema column.

The encoder walks ordered keys once. After validation, check equality before sizing any changed row's nested payloads. An unchanged table writes no change header or entries. Advisory reporting can collect edited positions and deleted keys without blocking encoding when that report cannot grow. Decoding can own the previous row to retain existing string and list allocations for unchanged fields. A typed application uses in-place edits when only a few keys change. With more insertions or deletions, it moves retained runs into a new table once. Order changes or absent claimed deletion keys use the merge path. If a key is both replaced and deleted, the replacement stands. A shared baseline clones only rows kept or changed, while a validated baseline revalidates the changed rows and their boundary order in acquisition order.

The application drivers for typed deltas, row changes and endpoint edits compile once rather than once per row type. They run over an object-safe set of row primitives implemented generically for every row type, and each typed entry point only builds the table and calls the shared driver. A primitive searches, moves, clones or scans a whole run itself, so a driver makes a constant number of dynamic calls per changed row and none per untouched row. Listing changes and replacing certified ranges stay generic, because their cost is the row comparison, clone and splice that every row type needs anyway.

List fields can reference native decoded values or checked wire bytes. Only constructing the owning row needs a list allocation. Older-layout and unrecorded-field fixtures exercise reader compatibility independently of current-assumption row constructors.

[Typed fields and masks](../../crates/replay-rows/src/rows.rs) · [Shared application drivers](../../crates/replay-rows/src/rows/edit.rs) · [Nested value codecs](../../crates/replay-rows/src/value.rs)

## Encode nested values independently of row framing

Nested values have their own wire field order and append catalog. Collections encode a 32-bit count, an option has a strict presence tag, and a fixed array encodes only its elements. Struct fields serialize in declaration order from `value_struct!`, independent of Rust's memory layout. The enclosing row or field owns any outer byte length and can reserve its bounded write before invoking the borrowed field adapter. If a field defines a display step, the signed fixed-point values encode in step units and decode in native units. A field without its own step still rounds its stepped children. Historical rows preserve their existing field framing.

Validate a declared count against the minimum encoding of one element before allocating the final owner. A vector of nonempty zero-width elements is refused because its count cannot be bounded by its payload. Empty vectors of such elements and fixed arrays of length zero can still represent their distinct field values. A partially decoded stack array drops the elements already initialized if a later decode fails. Scalar collections can copy their slices together, while structured clones check nested allocations and retain an immutable capture operand's shared `Arc`. Allocation accounting charges capacity and transitively held bytes separately from the inline owner's size.

### Replace independently certified ranges in key order

The writer emits changed rows paired with their old indices and deleted keys in ascending order. Applying ranges from the end keeps earlier ranges' source indices valid and leaves unchanged rows under their current owner. Moving suffixes belongs to the spool thread. Reserve for the highest intermediate length since a later-key insertion can happen before an earlier-key deletion releases space.

Legacy fixture types intentionally describe historical row-format side encodings. The pre-`LAND_MODIFIER_ROWS_FORMAT` fixture preserves the nested land combat division list as its writers emitted it. The format-101 side fixture retains the hover-only and oracle-only fields that were later retired. These live alongside registry tests because the private row codecs expand here.

[Nested values](../../crates/replay-rows/src/value.rs) · [Range replacement](../../crates/replay-rows/src/sliced/ranges.rs) · [Legacy fixtures](../../crates/replay-rows-land/src/test_support.rs) · [Registry fixtures](../../crates/replay-rows/src/rows/test_rows.rs)
