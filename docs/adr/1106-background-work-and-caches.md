# 1106. Background work and caches

Ordering of viewer background builds, the cache of declared layer inputs, and on-demand loading of icon artwork.

## Admit viewer work in dependency order

An hour part can wait for the preceding hour’s corresponding part. A bounded FIFO builder queue ensures the predecessor has already been dequeued when the dependent part starts. Jobs carry the submitting thread’s recording context. Parallel batches may offer work to spare builders, but completion cannot wait for turns still queued behind occupied builders.

An admission failure returns the original job and distinguishes capacity from disconnection. A nonblocking producer registers before trying admission, acknowledges its coalesced wake to sample the generation, then compares the generation after a full queue. A dequeue between the try and the comparison requires another try. A stable generation allows the producer to wait for the next wake. Dropping a listener prevents later lookups from finding it, while a callback already in flight can still run.

Workers release receiver and listener locks before calling subscribers or executing jobs. Dequeue skips the generation update, registry lock and allocation with no listeners. A callback panic re-arms that listener and leaves the accepted job available to run. A job panic leaves the worker available for other jobs. Queue and wake tests synchronize through explicit events, including a competing producer.

[Builder queue](../../crates/viewer-runtime/src/builder_pool.rs) · [Capacity listeners](../../crates/viewer-runtime/src/builder_pool/capacity.rs) · [Scheduling tests](../../crates/viewer-runtime/src/builder_pool/tests.rs)

## Cache only declared layer inputs

A decoded hour shares a table allocation with the previous hour when the table is unchanged. Use those allocations as cache keys for layers depending on a fixed set of tables. Keep the allocations alive while the key exists. Equal rows in a new allocation can cause a harmless cache miss. A layer that also reads metadata includes it in its own extra key because projection preserves the branch and hour independently of the table identities.

Build from a projected frame that exposes only declared table inputs. An undeclared read stays unavailable instead of creating a cache entry that may survive a later table change. When discovering an undeclared input on a held frame, leave its result out of the cache so the next request can rebuild with that input.

Build outside the shared lock. Callers needing the same key normally share one build. The path that cannot wait can build an independent copy without publishing over the first. Errors and unwinds settle the entry and let future callers retry rather than stranding waiters. Take the entry-list lock before the per-cell lock when both are required. Keep the latest value and other values only while callers hold them.

Some row fields change every hour even though the layer ignores them. For those layers, settle a new build on an equal existing value so downstream identity caches still hit. Two equal builds for distinct keys can complete concurrently before either can see the other's value. The extra identities cause at most a miss for the downstream use.

[Layer caches](../../crates/viewer-runtime/src/memo.rs) · [Cache contracts in tests](../../crates/viewer-runtime/src/memo/tests.rs)

## Load icon artwork on demand

A recording can reference thousands of countries and portraits, and predecoding all indexed art can retain hundreds of megabytes that are never drawn. Ordinary window layout asks for its texture on demand. A bounded pool decodes the request and wakes the map when the decision changes. A headless render settles on its own thread so atlas cells land in a deterministic order. Keep a running worker responsible for requests arriving just before it clears its running flag. A failed dispatch leaves requests available to the next schedule or settle.

Use the recorded country's tag and ruling group to try flag keys in order. The index folds folder names to find candidates, but the actual read follows the source's case rules and archives require exact spelling. A failing art overlay can fall back to the recorded art and is reported by name. Apply any cloth overlay or mask before packing the decoded flag. An ordinary layout can briefly use an already loaded second candidate. Counter publication warms its flag files, and the drawing path synchronously resolves an unwarmed candidate when necessary. This avoids showing a stand-in for a counter. Warming preserves request-time atlas packing and UV rounding.

Both a load and a refusal bump the texture version because either can change which candidate a retained window uses. Memoize rejected files. Use separate dynamic IDs above the static atlas pages, and avoid reusing them so an evicted portrait can never turn into another portrait on an older quad. Keep portraits used or drawn over several recent frames, including those placed by a cached layout. Each view using the same content contributes to that clock.

Inline GUI flags apply the three-byte minimum after a first-NUL cut and use the small atlas. Resolve an unknown tag through the first database slot and an index beyond a signed count through record zero. Refuse an invalid negative index that would point before the atlas. A missing atlas page leaves the flag undrawn, while a shield's overlay draws independently. A missing required recording operand refuses the draw by name instead of selecting a different country.

[Lazy textures and atlas pages](../../crates/viewer-native-gui/src/lazy_icons.rs) · [Flag record resolution](../../crates/viewer-native-gui/src/native_flags.rs)
