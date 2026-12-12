# 0404. Script stores and saved targets

Certification of persisted script flags, variables and mission registrations, identity of flag and variable scopes, and the saved global target registry.

## Certify persisted script stores and mission registrations separately

Script flags preserve the native row fields and order for global, country, state and character managers. Certificate coverage includes scoped set and duration operations, playthrough flags, load, expiry and both targeted and full clearing. Row-array assignment reaches the embedded array and is mapped back to its manager. Allocation, release and destruction can replace storage, and a lifetime change must invalidate the old certificate. Expiry decrements positive remaining durations before removing expired rows. The writer observes the manager after a complete operation rather than trying to read a partially written row.

Script variable retention covers the same persisted scopes, their key and value rows, and the store's seed. Scope-aware mutable access can insert a row or change an existing value before returning. Array and scalar removals reach the erase path. A release names the embedded hash table and must be mapped back to the owning store. Country, state and runtime resets invalidate the relevant persisted stores. Save loading and world epoch changes cover lifetime replacement. The thread-local temporary store has independent writers and does not enter the recording. A context end can change a persisted seed only when active, enabled for a seed change, and backed by a store. One cannot infer a persisted write from the temporary path.

Air registration invalidates the owning country air object at registration and unregistration. Registration appends the mission to the selected regional list and the all-active list and inserts its active-region key in sorted order. Unregistration removes matching occurrences, shifts their ordinals, and drops an emptied regional key. Mission region changes reach these writers through the wing and its pool owner. A same-region change reaches neither. Capture retains the resulting native order and resolves a mission's wing using the hourly wing census. A load invalidates the relevant epoch rather than certifying retained mission pointers.

[Flag writers](../../crates/engine-mutations/src/script_flag_mutations.rs) · [Variable writers](../../crates/engine-mutations/src/script_variable_mutations.rs) · [Air mission writers](../../crates/engine-mutations/src/regional_mission_mutations.rs)

## Preserve scripted-store identity and validation order

### Flag scopes

Country, state and global flag scopes use the same dense manager. A row's replay key combines the caller-supplied scope and owner with the native token. The reader copies the latest-set raw hour, signed value and expiry days. Positive remaining days decrement in the daily pass and remove the row at zero. The write witness conservatively answers that a write is possible when it cannot read a header or live row. Capacity beyond the live count is irrelevant to expiry.

Authenticate and decode the manager header and the token, date and value spans of each row, including both date interfaces. A scope reader may copy the manager header alongside its scope identity and pass the result through, including a failed header copy. Batch the same three spans the single-row reader uses. A gather can reach bytes beyond an invalid row, but the verdict stays in row order. The report preserves the first failure and reason and the exact omitted count of a truncated prefix. Sort successful output by token and reject duplicate identities in the prefix. These reads need neither allocation nor retry. The row-at-a-time fixture is an oracle for sparse faults and capacity boundaries.

### Variable scopes

Global, country and state scopes follow store pointers. Character stores are embedded and authenticated per roster occurrence. Persistent script writes complete synchronously. Daily politics and peace settlement complete before the hourly return, and a load joins its worker before it returns. Keep the recorded scope identity independent from the native seed word, which starts at one and is hashed as context changes. Seeds can be unavailable even when entries can be copied.

Authenticate a store's vtable and copy its storage header before consulting a carry plan. The header contains the storage pointer, declared entry count, bucket mask and probe tail. The probe tail describes the additional slots used to accommodate maximum probe distance. Copy the vtable, header and seed in that order so a later fault cannot obscure an earlier verdict. A carried scope still reads its identity, vtable, header and seed. A successful carry uses held entries and exact key bytes, with name starts relative to the supplied byte slice. A fresh read reports its outcome and, if complete, its entries in native slot order.

Allocate no arenas in the scope walk. Measure the full entry and key-byte demand, including omitted rows, in caller-owned storage. If a whole scope does not fit, report its demand without planning carry or emitting a partial scope. Retain authenticated empty scopes as complete rows. Physical hash order is independent of replay identity. Replay assembly sorts exact keys and checks for duplicates off the capture thread. Determine occupancy from the native probe-distance field, including when an unoccupied slot contains plausible stale bytes.

Read fixed blocks of nodes including empty slots. A heap name's terminator and the rest of its row can share one scattered read when there is room in the name arena. If the arena needs to grow, check the terminator first to preserve the original failure verdict.

[Flag manager](../../crates/engine-scripts/src/cflag_manager.rs) · [Flag row](../../crates/engine-scripts/src/cscript_flag.rs) · [Variable scopes](../../crates/engine-scripts/src/cvariables.rs)

## Preserve saved global target identities and order

Capture the saved global target registry independently of transient event-chain or description targets. Loading appends records, erasure shifts them, and reset clears the array. A change of player or ownership leaves the retained selectors intact. A retired character can still resolve while it exists. Destruction can leave a reference present in a target after the referenced object stops resolving.

Capture retains the array order, the selector stored in each record, all nine reference-liveness flags, the region and combatant presence flags, and whether the saved name was omitted. Observe every reference even if a context, variable, or earlier reference wins selection. The unit reference resolves its whole object. A secondary base without an object is null. The leader uses the direct leader when set and otherwise a fallback reference that the ordinary leader table does not capture. A null leader identity withholds the leader consumer for that row. Off-thread sizing uses observed headers and string lengths without a country multiplier.

Names are interned case-sensitively. ID zero can still refer to a string in the live registry, while a save omits its name. Once a nonempty registry contains aliases caused by wrapping 16-bit IDs, the reverse name vector cannot identify which alias a stored record meant. Withhold that registry by name. An empty registry remains available. Variable storage is a separate Robin Hood table with one-based probe distances for occupied nodes and zero for empty nodes. It preserves signed 64-bit values.

[Saved target capture](../../crates/engine-scripts/src/saved_event_targets.rs) · [Variable node layout](../../crates/engine-scripts/src/variable_hash_node.rs)
