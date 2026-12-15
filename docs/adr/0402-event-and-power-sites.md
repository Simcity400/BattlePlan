# 0402. Event, power and dispatch sites

Native site declarations that observe events, political and command power, nuclear dispatches and decision writers.

## Close observed dispatches at their native completion points

Launching a nuclear strike schedules it. The strike outcome begins with the delayed impact and closes before the authored notification so subsequent effects do not change attribution. The impact identifies the launcher and target independently, and war support belongs to the resolved state owner. A target without a state has no recipient or state-building damage. The impact's type determines its province coverage. Unit reads preserve native order, keep signed strength and manpower operands, and distinguish a supported division or railway gun from an unreadable or unsupported occupant. Divisions may name an expeditionary victim. Railway guns use the roster owner and have no organization operand.

An operation outcome enters the recording after successful native completion, before the manager can destroy the instance. Terminal calls that return failure supply no second outcome. Only copied description bytes and owned row data may leave the callback. Copying the stored string into the byte ring also works when its logical span crosses the physical boundary.

Power observation distinguishes current balance from applied changes. Writer observations are checked against same-hour conservation over every authenticated live country, while startup and loading establish baselines. Command-power acquisition authenticates the original country independently of its political status. A missing status on a different path cannot withhold that identity. Presizing from live roster and lexical data gives capacity hints. Scripted bursts and keys beyond the hint still count their demand. The daily view preserves each timed charge and active-ability upkeep occurrence, traverses all outgoing relations and assignment vectors in order, and reproduces the observed fixed-point intermediate conversion even on overflow.

Script event observations follow native admission and never reevaluate fire-once or option gates. An admitted pending instance differs from an optionless event, and a negative option ordinal selects the immediate option. The delayed pass observes cursor boundaries and admitted timer changes. A fired-set witness exists only when a node is removed or a completed insertion changes membership. Load-time references awaiting resolution are separate from the serialized fired set.

Decision taps can stage a witness before a store, with publication after the original writer completes. This preserves ordinary, timed, and targeted lifecycle changes without reimplementing their selection logic. Timer extensions enclose the scalar add and candidate finalization encloses its clears. Their older descriptors remain as definitions for readers and tests, while the installed observations use the completing boundaries. A return that bypasses a store has no change to publish.

[Nuclear strikes](../../crates/engine-events/src/nuclear_strike_sites.rs) · [Operation outcomes](../../crates/engine-events/src/operation_outcome_sites.rs) · [Power observations](../../crates/engine-events/src/politics_sites.rs) · [Script registry](../../crates/engine-events/src/script_event_registry.rs) · [Decision boundaries](../../crates/engine-events/src/script_event_sites/decisions.rs)

## Keep staged operands tied to the writer that commits them

Entry detours copy inputs while their objects are live. Interior taps identify a reached operation and may stage a witness for the enclosing writer. Publication follows that writer's committed store or verified return, preserving native result values and leaving rejected branches silent.

### Power and politics

| Symbol | Operand and commit contract |
|---|---|
| `ADD_POLITICAL_POWER`, `ADD_POLITICAL_POWER_NO_DEFICIT` | Take status and signed fixed5 in RCX and RDX. The ordinary signal follows clamping. The no-deficit entry applies its native floor. |
| `SET_POLITICAL_POWER`, `SET_POLITICAL_POWER_EFFECT` | The effect enters with effect and scope pointers in RCX and RDX. Its interior tap stages status in RSI and evaluated target in RCX. The evaluated store and conditional zero floor both precede the enclosing return. |
| `CLEAR_POLITICS`, `RESET_COUNTRY` | Clear takes status in RCX and retains the old government before party destruction. Reset takes country in RCX and observes command-power reset separately from nested clear and setup. |
| `ADD_COMMAND_POWER` | Takes country and pointer to signed fixed5 and returns void. |
| `SPEND_COMMAND_POWER`, `ALLOCATE_COMMAND_POWER` | Spend takes country and a charge pointer. Allocate takes country, allocator and an R8B charge byte. Both use AL for success and preserve full RAX. |
| `RELEASE_COMMAND_POWER` | Takes country and allocator. The nested refund uses its own cap. |
| `ACTIVATE_ABILITY` | Takes country, definition, scope and charge byte. Upfront subtraction precedes nested allocation. |
| `ABILITY_UPKEEP` | One paid anniversary uses country in R13, balance in RCX, charge in RDX and the sum of R15 and RBX to name the record. |
| `GROUND_CREW` | The four register arguments name country, region, allocator and adjustment. The fifth stack slot supplies the charge byte. |
| `SET_RULING_PARTY`, `FORCE_RULING_PARTY`, `SETUP_POLITICS` | Commit pairs are RBX and RAX, RBP and RSI, or RBP and RCX for status and new party respectively. Set and force reach their commits before refresh and on-actions, and setup also handles country reuse. |
| `FALLBACK_RULING_PARTY` | R14 is status, and its stored party is authoritative at the loop exit. The zero flag distinguishes exhaustion or an empty roster from the branch reusing an existing party. Intermediate maxima are silent. |
| `DAILY_POLITICAL_RATE` | R13 is status, RDI gross, stack reduction, RAX net and R15 blockade count. Observe before tooltip adjustment. |
| `DAILY_PP_MODIFIER` | Reads reduction after the cost call from the unchanged caller, R13 status and stack cost. Its seven-byte span contains no relative operand, return point or interior entry. |
| `PP_SIGNAL` | Observes after the signal's assertions. Its five-byte span restores stack and register state and admits no relative operand or interior entry. The flush reads thread-local state and leaves the signal in RCX unused. |

`CHARGING_CALLERS` identifies return routes independently of item identity or table differences. `SCOPES` preserves up to five integer or pointer arguments and the original RAX result.

### Script events and lifecycle sites

| Symbol | Operand and commit contract |
|---|---|
| `ACCEPTED` | Runs after world and fire-once admission. The definition and recipient are in RSI and R13. Actor and bound scope are in the home slot and fifth argument slot. |
| `EXISTING_INSTANCE`, `OPTION` | The pending instance or its absence is in EDI while the definition and frame are live. `OPTION` runs after both ordinal gates with event in RBX, scope in RSI and admitted ordinal in EDI. |
| `REGISTER` | Preserves all six original integer or pointer arguments. The native instance occupies the low word of RAX. |
| `DELAYED_FIRE_BOUNDARY` | Runs after a decrement reaches fire evaluation. RSI is ordinal, RBX timer and RDI owner. Quiet timers bypass it. |
| `ERASE_FIRED` | Runs when replacement unlinks a fired node. RSI names the world and RDI names the live old definition. A no-match route bypasses the count store. The witness is published by `REPLACE_EVENT_RETIREMENT_CALL`. |
| `MISSION_APPENDED`, `MISSION_REACTIVATED` | Append is observed after the original return, with RBP status, RSI definition and R12D days. Reactivation would stage a witness for `AUTO_MISSION_ACTIVATION` before duration and active-state stores, but the game never reaches it (below). |
| `TARGETED_MISSION_REENABLED`, `TARGETED_DECISION_REENABLED` | Timed cooldown expiry supplies RBX instance and RBP status before reenable. Ordinary expiry has RSI status, RBX instance and zero in R12D. Its store and terminal jump form one admitted span. |
| `MISSION_COMPLETED` | RSI status and RBX timed instance supply the stored result before effects, which may reactivate the mission. |
| `DECISION_COOLDOWN_FINISHED`, `REFRESH_COOLDOWN_FINISHED` | The selected cooldown in R8 is still live immediately after membership removal. RBP names ordinary status and R14 names refresh status. |
| `TAKEN_DECISION_REMOVED` | RDI definition and RSI status survive membership removal before optional effects. |
| `MISSION_REMOVED`, `MISSION_CANCELLED` | RSI status and RBX instance survive the post-effect reactivation check for removal or the already stored duration for cancellation. |
| `TARGETED_DECISION_REMOVED`, `TARGETED_MISSION_REMOVED` | RBX names the instance after state and duration stores. The ordinary targeted status is in RSI, and the timed status is in RBP. |
| `TARGETED_MISSION_CANCELLED` | RBX instance and RBP status are live for the duration store and terminal jump after the state store. |
| `TARGETED_MISSION_COMPLETED`, `TARGETED_MISSION_TIMED_OUT` | RBX instance and RBP status remain live before effects. ECX supplies the admitted completed or timed-out state. |
| `EXTEND_MISSION_TIMEOUT`, `EXTEND_DECISION_REMOVAL` | The retired pre-add descriptors held mission, scope and signed days in RDI, R15 and EAX, or removal timer, scope and effect in RAX, RSI and RBX. The enclosing call descriptors now supply publication. |

### Which script reaches each timed lifecycle route

Several timed routes need script that vanilla seldom has, so a campaign without it records no calls there. That is the game's behaviour, not a lost observation.

- A timed or targeted timed entry reaches its post-completion countdown by completing with `is_good = no` or timing out with `is_good = yes`. In that countdown the game checks `cancel_trigger` only for a definition that is not a mission. The decision parser marks a definition both as timed and as a mission for `days_mission_timeout`, and only as timed for `days_decision_timeout`. So `DecisionTimedCancelCut` and `DecisionTargetedTimedCancelCut` belong to timed decisions declared with `days_decision_timeout`. A mission's cancel trigger stops applying once it completes.
- `DecisionTimedRemoveCut` and `DecisionTargetedTimedRemoveCut` run when `remove_trigger` turns true during that post-completion countdown. `TargetedMissionRemoved` is the shared exit of the targeted timed countdown, cancel and removal.
- These passes run once a day for each country, at an hour set by its canonical slot, and again during a decision refresh.
- `DecisionRefreshReenableBegin` opens every decision refresh outside the hourly update. The game runs one for each country that leaves a faction or whose faction is dismantled, except while loading. That refresh also takes one day off each of the country's re-enable timers, which the recording keeps.
- `MissionReactivated` cannot run. Automatic activation looks for the mission in the timed list, and if the mission is absent it evaluates the activation trigger and timeout, then scans the same list with the same getter before appending. Nothing between the two scans writes the list, so the second scan never finds a match. The tap stays published, because removing a key changes every build's relocation evidence.

Game 1.20.2 (build `1ca0`) has the same structure for all of these. A probe mod drove the six reachable routes under the recorder CLI. After the two cancel cuts, a save matched all 439 recorded decision registries. The earlier removal and refresh checkpoints matched the probing country's containers.

### Enclosing decision writers

`decisions::call_span_len` stops a selected call's span at the boundary of the adjacent patch where applicable.

| Symbol | Operand and commit contract |
|---|---|
| `AUTO_MISSION_ACTIVATION` | RCX is status. It skips or appends each retained mission, with reached duration and active-state stores complete before returning. Its reactivation branch is unreachable. |
| `TIMED_SELECTION` | Takes status and definition. It stores the selected timed instance's active state and days before returning the zero-extended result in RAX. |
| `TARGETED_IGNORE_COMMAND`, `IGNORE_ALL_COMMAND` | RCX names the command. The original completes the selected or admitted ignore stores before returning. |
| `TARGETED_REMOVAL_REQUEST` | RCX effect and RDX scope select either lookup. Both lead to the same committed removal-request store. |
| `CANDIDATE_FINALIZATION` | RCX names status. Every one of the four candidate headers is cleared before the original returns. |
| `EXTEND_MISSION_TIMEOUT_CALL`, `EXTEND_DECISION_REMOVAL_CALL` | RCX names the instance or timer and EDX the signed day delta. Scope is in R15 for mission timeout and RSI for decision removal. The call completes the scalar add before returning. |
| `REPLACE_EVENT_RETIREMENT_CALL` | RCX world and RDX old definition identify the replacement. A fired match unlinks a node and decrements the count before the return. A miss supplies no retirement. |

[Power and politics](../../crates/engine-events/src/politics_sites.rs) · [Script event sites](../../crates/engine-events/src/script_event_sites.rs) · [Decision writers](../../crates/engine-events/src/script_event_sites/decisions.rs)

## Admit native event observations at verified boundaries

The event readers copy operands before the original game operation can invalidate them. Each observation uses the calling convention and commit point of its own site. The source declarations and the collector's sentinel checks hold the build-specific patch material.

### Equipment destruction

| Symbol | Operand and publication contract |
|---|---|
| `LAND` | The entry takes the army in RCX and returns void. The caller-address wrapper preserves all eight integer slots, including the four stack slots. |
| `ATTRITION` | Replaces one five-byte call after the inactive-consumption, template and loss-roll gates. RCX is the division pool, RDX is the variant and R8 is the positive fixed5 removal. The call returns void and retains aligned stack and home space. Admission rules exclude branch targets and extra PC-relative operands inside the span. Dispatch calls the verified target directly. |
| `AIR` | The void entry takes the wing in RCX, the signed requested count in EDX and the source country in R8D. |
| `GARRISON` | The void entry takes the occupation entry, fixed-point damage and source in RCX, RDX and R8. |
| `DELETE` | Takes game state, unit and reserve-return request in RCX, RDX and R8B. Preserve the complete fourth slot even though the entry leaves it unused. |
| `RETURN` | Replaces a single five-byte reserve-return call with no interior branch targets. The void target receives the reserve manager and division pool. The native route requires a requested return outside naval transfer and a home-area or supply-port connection. |
| `DIVISION_FREE`, `QUEUE` | The destructor takes the primary division in RCX and flags in EDX, returns the original pointer, and releases the pool. Its secondary-base forwarders retain caller identity. `QUEUE` only records cause from its game state and unit operands, so the destructor copies the residual after intervening writers. |
| `PARADROP` | The division, source country, and equipment, manpower and organization divisors occupy five integer slots. The last divisor is on the stack. Division and flooring precede logging. |
| `VOLUNTEER_TRANSFER`, `EXILE_TRANSFER` | The roster-removal call takes the roster country and primary division and preserves the original integer result. The held handle and pool survive removal and remain separately serialized, including for load-restored exile transfers. |
| `SET_EXILED` | The virtual void entry receives the primary division and a boolean. Capture observes scaling and rounding together. The entry changes movement and abilities while keeping active combat. Known division and railway updates do not exhaust the possible load and reset routes. |
| `SCALE_TARGET` | Replace one five-byte call to the void pool and fixed5 factor target. The target performs the scale without nested pool writes. |
| `MERGE`, `HQ_RETURN` | The merge receiver names the survivor followed by its candidate array. It clears signed pools and saturates retained allocations. The five-byte HQ return call precedes queueing the same full division handle. |

`DELETION_CAUSES` classifies the original caller, including the return retained through virtual dispatch, parser tail calls and combat cleanup. `AIR_CAUSES` distinguishes nuclear damage across all wings, accidents associated with the country loss roll and wing accumulator, and strategic bombing or the strategic hourly wing pass. The mission anti-air rows cover rail defenses, mission-dependent losses, configured chance and damage, and the mission's attributed loss flush. Land anti-air is a separate route using night-attack and anti-air operands. Scripted raid-unit damage and the naval exchange channel have their own routes.

### Event feed and experience

`event_feed_sites::WAR` observes the second linkage call. RCX is the status, and the candidate in RDX also survives in RDI while the continuation initializes the war fields. `WarFrame` captures the stack pointer immediately before that call. The entry stack pointer is one return slot lower, and the Rust callback uses its own frame. The dispatch site `event_feed_sites::ANNEX` uses R8 for the primary scope frame slot and a zero R9D.

The `provenance::Caller` keys are returns from complete direct callers of the observed operation. A listed call spans five bytes. `provenance::Entry` detours preserve the native result and up to four register and four stack arguments. Diplomacy dispatch and civil-war callers come from the politics family, and territory forwards state-owner assignment callers. A route outside the admitted lists fails by name. Readers authenticate only the objects they need and copy owned integers.

| Provenance entry | Operand and publication contract |
|---|---|
| `JOIN_WAR` | Takes diplomacy, ally and enemy pointers, a reason and an expansion flag, and returns the war. Expansion follows every enemy of the ally's side. Otherwise it follows the named enemy. |
| `END_WAR` | Takes the linked war and a truce flag before changing both statuses, clearing the link and rebuilding its endpoints. |
| `CREATE_CONFERENCE`, `START_CONFERENCE` | Creation takes manager, loser and winner, a signed factor, two unsigned words, a flag and a message pointer. It stores loser then winner, queues the conference and may start it before returning. The start can immediately end wars and annex losers. |
| `APPLY_CONFERENCE` | Takes a conference pointer and a flag. It can end wars and annex losers left without states. The queue, turn processing and conference-processing tail call share this route. |
| `ANNEX` | Takes the taker, target reference, output pointer, troop-transfer flag and an additional byte. It moves states and ends wars before the separately observed authored dispatch. |
| `RELEASE`, `RELEASE_COMMAND` | Both pass releaser and target pointers and traverse core states. The direct operation takes two byte arguments, and the command takes one and returns a byte result. |

`experience_gain_sites::SITES` uses RBX for status and RDI for adjusted amount, with RSI holding the amount on the air path. The seven-byte prefix ends at the bank addition. Entry branches reach its start, and none land inside or return within it. Preserve integer registers, flags and vector registers. The daily floor store belongs to the continuation.

The incoming diplomacy reader expects the native array header in data, capacity and count order. The wrapper's identity copy spans its vtable, complete handle, status byte and body pointer together so a partial identity cannot slip through.

### Map notifications and operation outcomes

| Symbol | Operands and validity |
|---|---|
| `MAP_MODE_SINGLETON_RVA`, `INTEL_STRIDE` | The selected mode is the singleton's first word. A unit intel entry contains a canonical country ordinal and a signed `INTEL_LEVEL`. |
| `FAKE_REVEAL_VISIBILITY_CALL_RVA` | The local intel query receives the fake division in RCX after the queued-deletion gate. |
| `RAILWAY_OVERRUN_RVA` | Receives the gun, its province and the destination province in RCX, RDX and R8. Text belongs at the destination. |
| `CRITICAL_BOMBARDMENT_TAP_RVA` | R13 retains the bombarded province just after the critical branch's draw and before the building list is used. |
| `GENERAL_CAPTURE_CALL_RVA` | Receives the leader, captor reference and province in RCX, RDX and R8. A null province supplies no text. |
| `PARADROP_LANDING_CALL_RVA` | Receives province, owner reference and the landing-loss byte in RCX, RDX and R8B. |
| `RESISTANCE_ACTIVITY_RVA` | RCX names the state's resistance object and RDX names the activity definition. |
| `BUILDING_NOTIFICATION_RVA` | Receives building, change source, level and previous health in RCX, RDX, R8W and R9. The source starts with the reason word. The next byte operands admit the client branch and the text. |
| `operation_outcome_sites::COMPLETION_RVA` | The five-byte stack-spill span admits no relative operand, return point or interior target. Further bytes verify the entry without extending the patch. |

The strike entries `nuclear_strike_sites::{IMPACT, NOTIFY, UNIT_DAMAGE}` take strike and province in RCX and RDX. Impact's five-byte span preserves its second argument in the home slot. Notification is entered only by the impact's tail call, retains operands in RSI and RDI, and saves RBX in its five-byte span. Unit damage preserves the original 64-bit return and the nonvolatile registers covered by its five-byte span. Both province-damage branches visit occupants in native order. The unit walker skips the excluded class and uses the reach's loaded strength and organization bounds for the immediate-damage operands.

[Equipment](../../crates/engine-events/src/equipment_destruction.rs) · [Event feed](../../crates/engine-events/src/event_feed_sites.rs) · [Provenance](../../crates/engine-events/src/event_feed_sites/provenance.rs) · [Experience](../../crates/engine-events/src/experience_gain_sites.rs) · [Map events](../../crates/engine-events/src/map_event_sites.rs) · [Strike](../../crates/engine-events/src/nuclear_strike_sites.rs)
