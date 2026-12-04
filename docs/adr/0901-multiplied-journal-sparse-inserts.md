# 0901. Let only the multiplied journal insert past the end of a table

An insert that grows a table must name the slots right after its existing ones, in order. A gap is refused. The multiplied journal, which exists only for development measurements, permits sparse inserts past the end of a table: replay-journal's `multiplied` feature turns on replay-columnar's `sparse-inserts`, which lifts that refusal.

[Insert admission](../../crates/replay-columnar/src/section.rs) · [Multiplied journal](../../crates/replay-journal/src/multiplied.rs)
