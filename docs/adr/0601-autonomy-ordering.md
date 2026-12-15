# Order autonomy states only where the authored order is known

Order a subject state's name and color by its authored minimum freedom level, then by first declaration order for equal levels. Fixed5 conversion makes equivalent numeric spellings compare equal, and a later declaration replaces the level while leaving the first place intact. Recognize the identifiers from content so a mod can supply new states. Require a complete plain decimal before converting it and leave a missing or undecidable level unknown.

Replay variables through the database reader and consume fields according to their native readers. A definition whose tokens cannot be followed ends that file's coverage, with the verified prefix retained. The unread suffix might redefine an earlier level or insert a state earlier among equal ones. Mark those levels or places unknown until a later completed definition settles them, and keep unknown states in load order after the placed states. A caller looking up a particular ID sees the named coverage gap where it could still change, separately from an absent ID.

[Autonomy reader and tests](../../crates/content-reader-politics/src/autonomy.rs)

## Number a subject's level for its history in that order

`diplomacy.subjects` keeps the subject's autonomy level in each run's id, so a level change starts a new run. A level is numbered 1 plus its place in this order, read from the recording's own `common/autonomous_states`. A level the content does not define gets a high-bit hash of its id. `diplomacy.autonomy-tiers` names every defined level, plus any undefined level Autonomy holds at the hour, so a level the subject has since left still has its name. A subject the complete Autonomy holds no row for has no level, and an unread Autonomy marks its level not recorded. Neither is ever shown as a level.

[Autonomy levels by number](../../crates/native-diplomacy/src/autonomy_tiers.rs) · [Subjects](../../crates/native-diplomacy/src/subjects.rs)
