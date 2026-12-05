# 0701. Characters, advisors, aces and portraits

Character rosters, country character roles and advisors, ace rosters, and the portrait cache.

## Preserve character occurrences and bound reuse by the current capture

Walk the two serialized character rosters in their native historical then dynamic order. The name index is a lossy cache and rejects negative lexer tokens. Each occurrence retains its roster position and complete native identity. Aliases remain separate occurrences and the duplicate identity check still applies. The manager installs and restores its empty index sentinel on construction and clear. A character record can hold a zero country before recruitment. Preserve the raw country link even when an alias names the same country.

Keep the name token, unsaved name and separately saved name string distinct. The template pointer is ephemeral, zero when absent, and can certify reuse only for an identity previously read at that pointer. Its saved tag, runtime source file and line, and generated flag have different provenances. Parsing supplies the source file and line, generation sets the flag, and an unparsed template retains an empty file and a negative line. An absent template contributes default identity values. File bytes follow both strings in the caller's arena. A fixed destination that does not fit reports required capacity and omits the complete row. When acquisition stops before all rows, the reported capacity is a lower bound. The sizing walk uses headers only, without copying text into a recording.

Character roles are separate from roster identity. Country leader roles are keyed by ideology, advisor roles by string, and a scientist or direct unit leader can be absent. The direct unit leader wins over the operative reference. A full operative reference is absent only when both words are zero. Construction clears it and operative creation or loading supplies the full identity. The serializer writes a nonzero reference, a nonempty variable table, and positive-count flags. Pronouns use the feminine variant only for the observed feminine enum value.

A character view exposes only the fields it successfully copied in this callback. Its extent bounds address lookup and is independent of the native allocation size. A partially copied field stays unavailable without retry. Later independent fields can still be read once, and guarded reads remain available for foreign targets. Character identity checks preserve the full ID and type. Inline string payload can be reused from the validated header. The caller validates heap terminators before sizing or publishing. Portrait reads preserve the scalar country-before-header failure order even when guarded together.

Census pages stage exact field spans in bounded pointer chunks. A failed pointer chunk publishes no partial pointer, and an identity error is delivered after admitted predecessors have reported their own domain failures. Refilling must clear the old visible prefix and deferred error, even when the next pointer read fails. Borrow a complete portrait census only within the same callback and at matching scope. Check country readability before lending an authenticated occurrence. The census grows from the full observed roster off the acquisition path. A new census has its own stamp and compares exact occurrences with the preceding complete capture.

The portrait walk takes a contiguous share of the roster, including characters with empty portrait arrays, and the caller merges results by character. Validate roster occurrence, identity, country and array before descriptor use. Prefetch hints overlap admitted independent reads without returning values or following an unvalidated descriptor. Cache only descriptors proven current by a complete writer observation. If a writer overlaps capture, read the captured pre-change image when one is available and refuse a proposed cache hit whose observation changed. Losing the observation restores ordinary guarded acquisition. A short or failed walk can overwrite held arena spans, so invalidate cached ranges before reuse.

The [save comparison](../../crates/recorder-oracle-characters/src/characters.rs) can verify the saved name and template tag. Runtime-only strings, template source fields and native country aliases cannot be checked against the save.

[Character reader](../../crates/engine-native/src/ccharacter.rs) · [Character manager](../../crates/engine-native/src/ccharacter/manager.rs) · [Template reader](../../crates/engine-native/src/ccharacter/template.rs) · [Portrait reader](../../crates/engine-native-politics/src/character_portraits.rs)

## Keep country character records and advisor roles independently available

The country character owner keeps appointed advisors, available advisors, and active and retired character records. Authentication includes its country backlink. A persistent role is not an appointment. Appointed occurrences are ordered by idea hash and then idea text. Record the observed order, which the country's modifier walk and save preserve. Exact-name queries walk the separate available pool and need the character and idea, without acquiring the appointment slot.

Active records are ordered by name token, with null records ordered as zero. The retired array shares the layout and order. Retirement moves a record from active to the retired lower bound, and both arrays preserve all occurrences. The row needs the authenticated character identity or an observed null, without storing the adjacent status bytes. Batch bounded identity reads, then authenticate each occurrence in native order so the first fault is the same as with scalar reads. Active and retired outputs keep their own earliest failure before considering a later shared census failure.

Each selected available pool is independently authenticated and yields the same rows as in a whole walk. The pool's identity and header must still validate on a carry. When the caller proves a previous complete read remains current, reuse its character and idea rows and their text offsets without rereading the payload. An unselected country reads no pool. The sizing walk counts exact headers and certifies idea text before growing storage. A readable terminator alone does not prove a heap string's declared length is readable.

Country-leader roles are persistent entries reached through a character's role map, independently of which leader currently rules. Match the exact role object. A current ideology change does not rekey the signed map. Retain role pointer order while reading and leave sorting and validation to the caller. The constructed null ideology is a known definition with a stored token. A null pointer is an ordinary absence, while an unreadable definition is a refusal. Record role trait tokens in occurrence order, since traits with the same name can be distinct definitions and trait conditions compare exact objects. A role id with the observed absent sentinel is omitted by native serialization.

[Country character state](../../crates/engine-native-politics/src/ccountry_characters.rs) · [Country leader roles](../../crates/engine-native-politics/src/ccountry_leader.rs) · [Save comparison](../../crates/recorder-oracle-politics/src/politics.rs)

## Retain roster rows independently of presentation inputs

### Ace rosters

Walk each canonical country's ace roster in source order. Preserve the raw owner link, including aliases, the complete native reference pairs and the aircraft mask. The roster records the raw kill type, including unknown values, and validates handled and alive independently. Read killer identifiers only for a dead ace, bracketing them with the alive observation. Preserve raw reference sentinels. Nothing resolves a country or takes an assigned-wing reference as a pointer in this row.

Keep exact name, surname and callsign bytes, even when empty or invalid UTF-8. Account for full strings during sizing and omit whole rows on capacity shortage. The table encoder sorts and checks replay keys off the callback. Optional presentation failure does not erase a valid roster row. A selected aircraft definition supplies its literal name, and a readable null definition is distinct from a failed name read.

Portrait selection uses the canonical country slot and the game's recorded gender and signed pool index. A retained country pool takes precedence over a culture pool and never refreshes from it while nonempty. The signed index uses division remainder. Global fallback is consulted only after the culture choice is exhausted, so its failure cannot invalidate a usable culture choice. A nonempty retained country pool must work even when the culture bytes are unavailable.

### Advisor roles

The character's role map supplies advisor occurrences, including idea and slot strings and ordered traits. Appointment comes from the separate appointed list. Validate the role's parent character. Preserve map order, including unsigned hashes and locale-sensitive comparison on a hash collision. Raw object addresses live only for the stopped callback. The role-map reader validates the count before consulting the sentinel, even when a batched caller supplied the sentinel observation. A cache hit and a miss both use those captured controls.

Observe cached numeric modifiers and occupied tooltip keys independently of role definitions. Role rebuilds combine cleared trait-derived entries with independent blocks. Only the character's role-writer certificate permits carry-forward between hours. Sizing uses observed headers and never claims payload without reading it. A slot with its occupied byte clear contributes no tooltip key even if it retains stale text. Append tooltip keys only after the complete role and numeric-cache prefix fits, keeping accepted rows on optional extension failure.

[Ace roster](../../crates/engine-native-air/src/cace.rs) · [Advisor role and cache readers](../../crates/engine-native/src/cadvisor.rs)

## Keep portrait arrays at the start of the capture

Portrait holder writes can overlap acquisition. The first writer logs the holder's pre-write array. The reader takes the live array bytes and then consults the log. A writer not visible in that lookup could not have begun writing before the live reads. If a writer did change the array, the reader uses the logged preimage. An absent or incomplete witness leaves the affected source unavailable. A per-thread override applies only to the selected array during that read. [Portrait cache](../../crates/engine-native-politics/src/portrait_cache.rs)

Unchanged descriptors are reused only under a quiet revision covering their holder's writers. Unwatched reads need the revision that includes writes to all holders so they can detect concurrent changes. Every occurrence still checks current owner and array dependencies. Preserve aliases and occurrence order when comparing the census. Cache metadata refers to bytes owned by the acquisition's existing arena, and a changed arena offset misses. Off-thread growth appends unused entries without changing valid offsets. Shrinking the census invalidates slots that were not refreshed because their bytes may have been reused. [Portrait cache](../../crates/engine-native-politics/src/portrait_cache.rs)

The capture retains each entry's role, size, set flag and kind prefix and its identity bytes. The store uses the first installed provider. A fully held walk requires a revision for every key because an unwatched holder still needs live reads. [Portrait cache](../../crates/engine-native-politics/src/portrait_cache.rs)
