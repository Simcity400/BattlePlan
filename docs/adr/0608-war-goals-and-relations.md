# 0608. War relations and goals

Bilateral war relations as observed by the collector, owned war-goal rosters, and the names and definitions of war goals.

## Keep war acquisition bilateral and certify reuse

Save data and live records identify bilateral relations. The overview's ordered groups are temporary results for one viewpoint. The recording retains bilateral operands and goal occurrences, including repeats and retired occurrences. The app determines group continuity from observations. The war-overview contract describes viewpoint selection, representative relations and naming. [War overview operands](#war-overview-operands)

Gather work depends on the live census and original vector headers. Filtered rows cannot give the required bound or recreate native occurrence order. Both endpoints keep the full sequence of goal handles. An optional war-pointer buffer supports refreshing four signed 64-bit casualty counters without walking war membership again. A failed reservation shortens that auxiliary buffer alone. A failed counter gather leaves earlier complete batches in place. Carrying other fields requires that the relevant writers stayed quiet. Threat is signed fixed point and the instigator is a byte tied to stored endpoint order. [Relation acquisition](../../crates/engine-native/src/cwar_relation.rs)

The owned-membership cache counts occurrences on its first complete scan and uses a fresh exact header on later queries. Empty and singleton vectors use the direct scan at equivalent cost. Failed scans publish no partial snapshots. The indexed root table keeps its load factor at or below one half and reindexes roots when growth changes the mask. Capacity shortages keep the complete uncached path, and observed headers drive worker growth without a chosen roster bound. The scratch initially owns no storage, so swapping its vectors does not allocate. [Ownership scanner](../../crates/engine-native/src/cwar_relation.rs)

The reserved storage includes dense country authentication cells, per-root membership words and count slots, and status graphs validated by the last pass. Measurement distinguishes header attempts from consumed nonnull values because a batch can read an unused suffix. Original header counts feed worker sizing even without room to retain roots. Scratch capacities describe allocated or initialized storage, with inline bytes accounted by the containing frame. [Ownership scratch](../../crates/engine-native/src/cwar_relation.rs)

Reuse successful headers only within their owning walk and status graphs only after complete validation in its quiescent address space. The active fields, endpoints and owned-vector headers still authenticate independently. Inactive placeholders must pass their type, vtable and retired checks before they can be skipped. Resolve the target country before selecting the war pointer, including when a later field in a batch fails. Each relation must occur exactly once in both diplomacies. Saturation cannot turn a duplicate into a single occurrence. Both sides retain their native occurrences, and only the stored first endpoint owns the serialized relation. [Relation validation](../../crates/engine-native/src/cwar_relation.rs)

An unchanged discovery header does not establish current identity, so pointer types are checked again even on cache hits. The previous walk's rows and the current output use distinct buffers because a mid-country flush may run before all previous pages have been used. Independent scratch keeps the type gather's temporary stack storage apart from the walk. Most owner spans fit together in its first page. Larger modded vectors use continuation pages in source order. Reserve from the native goal counts before publishing their full ordered occurrences. The whole-walk fast path requires both the caller's writer certificate and a matching census. It can then publish the held ownership and goal rows while still reading the viewpoint and scores on this hour. An incomplete walk cannot become that cache. The collector's construction guard handles failed reservations before the vacant fallback can be used. [Overview acquisition](../../crates/engine-native/src/cwar_relation/overview.rs)

The authenticated country roots include owners with no war rows because another country's retained counterpart list can still name them. Major rows cover every owned country. Strength and subject acquisition visits the current viewpoint's counterparts and the owned counterparts of active seeds, including retired occurrences. Keep unknown strength distinct from observed zero. The installed naming-prefix length excludes its terminator. [Overview acquisition](../../crates/engine-native/src/cwar_relation/overview.rs)

Participation reads a ledger authenticated by the relation. Unchanged fields carry only while the caller has a valid writer and lifetime certificate. A scalar change refreshes only its selected score columns, and a failed score gather leaves them unchanged. A full seed or wholesale replacement reads the captured-province set. Other captured provinces arrive through their observed insertion, in native signed-key order. Delivery history comes from the existing pair container, with authenticated owner and canonical target, and zero histories require no storage. [Participation ledger](../../crates/engine-native/src/cwar_relation/participation.rs)

## Treat war goal rosters and naming operands as separate observations

The owned roster keeps native creation, removal, consumption, reset, load and daily expiry semantics. The reader observes the retained roster without expiring goals or deciding eligibility. It authenticates the country and diplomacy state, sizes against native headers, and withholds incomplete inventory. A timed goal can retain a null claimed-state member. A count probe reads its header without following the members.

The worker's complete inventory keeps serializable goals, unused handle occurrences and justification activities separately. Claimed state, liberation country, puppet, unused handle and justification selection lists retain their source ordering and repeats. Justification positions are positions in the full timed-activity roster, including other activity types. The reader follows only the justification types for payload. A certificate permits skipping unchanged domains, and failure withholds the inventory and its certificate. Known writers revoke only the owning country's witness. Loading and an unknown receiver revoke all of them. The shared daily update forwards the expiry observation. Deletion and validity pruning may change both the objects and their activity ordinals.

The relation view uses the first state and first country of their ordered naming arrays. It retains zero when a handle is null or stale and refuses the table on failed reads. The type's authored naming override comes from its war name, separate from a general war label or the declared type token.

[Owned roster](../../crates/engine-native/src/cwar_relation/goals.rs) · [Inventory](../../crates/engine-native/src/cwar_relation/goals/inventory.rs) · [Writer coverage](../../crates/engine-native/src/cwar_relation/goals/mutations.rs) · [Relation naming](../../crates/engine-native/src/cwar_relation/goals/relation.rs)

## Project war-goal names from the same reads as their definitions

Read direct war-goal definition files in filename order through the recorded mod stack. A type lookup uses the first matching interned token and keeps its first declared spelling for localisation. A recording can name the token without identifying which same-token definition supplied its operands. The names projection withholds conflicting definitions instead of assuming that the first definition identifies their recorded goal.

Even when a caller needs only a name or war-name prefix, the trigger, effect and scalar readers still determine where the next declaration starts. Reached instant rewards use the same effect consumption as the full identity read. A scalar reader consumes its one token, including on a failed conversion, so a later declaration can remain visible. The game reapplies its conversion to the held cost factor when a replacement value cannot be read. Preserve that behavior, and keep the definition operands independent of the action and peace-term eligibility checks. The index shared by the limits and factor arrays is take states, liberate, puppet and force government.

[War-goal reader](../../crates/content-reader-wargoals/src/wargoals.rs)

## War overview operands

The [overview reader](../../crates/engine-native/src/cwar_relation/overview.rs) records ordered bilateral relation occurrences,
country comparison inputs and goal references. The [goal reader]
and [relation-goal reader] retain the goal operands used
for naming. The [wars product]
consumes recorded operands and content resolved from the recording's content stack.
This engine reader does not construct the temporary overview groups.

### Viewpoint and identity

An overview uses the playing country when one is selected, otherwise the observer's
selected country. An unavailable viewpoint is not an observer selection. Different
viewpoints can produce different, overlapping groups from the same bilateral relations.

Each temporary group has an ordered side for its seed country and an ordered side
for its counterpart. These sides have no intrinsic attacker/defender labels. The
representative bilateral relation supplies the instigator used for naming; orienting
the whole group around that instigator is a product convention.

The game stores bilateral relations, not persistent grouped war identities. The
temporary arrays have no stored group name, start/end hours or participant join/leave
dates. Recordings can describe observation runs and continuity, but those are app
rules. A shared relation alone cannot prove continuity when simultaneous groups overlap.

### Recorded relation and country operands

| Operand | Meaning and availability |
|---|---|
| Active bilateral relation | Stored endpoints, dates, cancel state, instigator and four signed casualty values. Active relations are emitted once from the first endpoint after reciprocal ownership validation. |
| Owned war occurrence | Owner, original position in the complete diplomacy vector, endpoints, raw retired byte and both goal-list lengths. Retired occurrences and repeated occurrences remain present. |
| Matrix war predicate | Uses the selected relation pointer and retired byte. Dates do not substitute for that predicate. |
| Country comparison inputs | Raw major byte, signed division-roster count and signed controlled-core/offsite factory score. A captured division census does not replace the stored roster count. |
| Viewpoint subject predicate | Cached subject relation toward the recorded viewpoint. Its type and endpoints matter; dates and retired state are deliberately unread. The active subject roster does not supply an equivalent absence test. |
| Faction membership and country aliases | Resolve through the same hour's country links and faction observations. Raw-reference equality alone does not establish country equality. |
| Local viewpoint | Recorded playing or observer-selected country for this hour, with its own availability. |

Country rows retain an explicit availability flag for strength and subject operands.
A zero flag means those fields were not read; their stored zeroes do not assert a
zero score or false predicate. Major bytes are retained independently.

Ordered owned occurrences differ from the active bilateral relation table and from
the serializable relation roster. Neither filtered row order can reconstruct the
complete owned order. Group dependencies include owned order, active matrix pairs,
country aliases and faction membership; a relation-only change detector is insufficient.

The factory score counts qualifying buildings in controlled core-state occurrences
and the terminal offsite pass. A null core-state occurrence also selects the offsite
pass. It uses signed production-category sums and wrapping accumulation, including
rocket production. The cached factory groups and a ship census are different operands.

### Goal and naming operands

Both endpoint goal lists retain complete handles in stored order, including repeats.
Each resolved goal records its type token, actor, recipient, state-list length and
first state, and country-list length and first country. Later members are not naming
operands and are not captured by this reader. Null or stale handles remain explicit;
a failed read refuses the affected table instead of producing an empty list.

Naming selects a representative bilateral relation from the ordered groups. Equal
start hours preserve occurrence order; major status and signed strength comparisons
can change the selected relation. The instigator's first goal can supply a content
override, while the default naming prefix is read from the supported installation.
No built-in war-name catalogue is included.

The selected endpoints supply raw tags, current names and adjectives. The first
goal can supply its first state's display name and its first country's name and
adjective. Missing goals, empty lists and unavailable operands stay distinct.
The viewpoint's alliance and cached-subject tests can select additional naming
variants; their endpoint ordering is preserved. There is no stored ordinal counter
to capture or infer from history.

Naming uses plain localisation with substitution, including state display text;
it does not evaluate bracketed scripted text. Resolve overrides, templates and
country/state text through the recorded content stack and the shared `content-reader-*`
resolvers. Preserve explicit refusals and the recording language of stored custom text.

### Acquisition and comparison

Worker storage grows from original acquired headers. Header fingerprints reuse
discovery only: pointer pages, retired bytes, goal lists and score operands are
checked freshly. The type-pointer gather keeps its bounded batch scratch in its
own frame, separate from the walker's owned pointer pages and type bytes.
Full refreshes and failures invalidate retained discovery. Native pointers stay
within the acquisition; they never become replay identities.

The [war oracle](../../crates/recorder-oracle-wars/src/wars.rs) compares ordered references,
joins serialized goal objects and checks saved naming operands. It preserves list
order, repeats and the distinction between an authenticated empty list and a failed
list. Saves serialize the boolean projection of major status; noncanonical raw
major bytes have a separate limitation.

Save comparison cannot establish every overview operand:

- Retired relation bytes and diplomacy-owned occurrence order are not serialized.
- Division-roster count, controlled-core/offsite factory score and the cached subject
  predicate have no exact save counterpart established by these readers.
- Temporary groups, representative selection and displayed names are not serialized.
- Group identities and participant join/leave dates do not exist as stored fields.
- Stored custom country/state text is exact in the recording client's language.
- The default naming prefix is installed executable data.

These availability limits are separate from actual save differences. Table IDs,
cadence and encoding are defined in replay code; the engine documents the acquired
meaning and the independent failure boundaries.

## Read expiry and completion by the game's sentinels

The game's daily diplomacy pass removes a war goal only when its expiry is set (`expires` − 43,800,000 above 0x446F) and past, so a goal without one, as a focus grants, never expires and reads so. A justification uses its end date only when the end is not the game's end-of-time date (hour 919,791,264, 2 Jan 99999); otherwise it completes when its remaining cost at its daily cost does, and with neither the game sets no completion.

[Justification rows](../../crates/replay-rows-wars/src/wargoals.rs) · [War goals](../../crates/native-diplomacy/src/war_goals.rs)

## Log a removed goal only where both hours were read

`diplomacy.war-goal-removals` logs a goal (by its handle) that a country held at one hour and no longer holds at the next. It keeps the names diplomacy.war-goals gave the goal the last hour it was held. A goal that disappears across an hour whose goals were not read in full, or across a recording gap, is not logged, since the hour it went is not known. The War Goals card then gives its Removed count as a lower bound. The game records no reason for a removal, so the card gives none. The recorder writes the log as a form, and hands over the goals last held so a resumed session still sees the next removal.

[War goals](../../crates/native-diplomacy/src/war_goals.rs) · [War goals card](../../crates/native-diplomacy/src/war_goals_view.rs)
