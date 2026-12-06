# 0804. Transient event evidence

Transient map and script events and equipment destruction, which the save does not hold as state, checked against the recording's own occurrence history and coverage.

## Separate transient event witnesses from saved state

Equipment balances incorporate production, replenishment, upgrades and transfers. A saved balance cannot certify how much a single destruction event removed. Use pre- and post-operation witnesses and live coverage checks for event amounts and ownership. The combat log only has a saved counter for its own active-damage scope. A matching complete preceding census proves an owner only where expeditionary status did not change, and no census allocates an aggregate loss to individual owners. A full saved unit handle can prove absence independently of its pool. Deployment, overrun and orphan cleanup can remove or introduce a unit between census barriers, so event checks preserve their explicit coverage limits. [Equipment destruction oracle](../../crates/recorder-oracle-equipment-destruction/src/equipment_destruction.rs)

Retained decisions compare at the save hour independently of census age. Each named owner is evaluated separately, so one unreadable owner's rows cannot hide another owner's differences. An unnamed owner is a group-level failure. Native event actor roles and actions are transient, so the save supplies no equality witness for those fields. The event group reports that coverage separately from retained-state results at the same hour. [Decision comparison](../../crates/recorder-oracle-event-feed/src/decisions.rs) · [Event comparison](../../crates/recorder-oracle-event-feed/src/event_feed.rs)

## Check occurrence history separately from saved event state

Text saves omit transient map events. The oracle checks the recording itself for adjacency, sequence, and lifetime. A gap starts a new epoch with coverage unknown. The interval must end at its frame hour. Events at the save hour must join that frame’s provinces, building types, and positive country references. Raw country reference zero is reserved and has no country link.

Script event checking compares save-certified retained state, including timers and decision registries, separately from unsaved occurrence and combat history. The comparison follows the save tree iteratively. Its finite size bounds the traversal even when the recorded graph shares nodes across branches. A missing target storage witness refuses that part of the scope while leaving other known operands comparable. Each named owner and retained domain can fail independently, so an uncertified owner cannot hide a certified sibling’s difference. A missing owner name or unreadable frame context prevents the entire comparison because neither side can then establish the owner joins.

A faction theatre’s saved list position is its captured ordinal because the writer walks the native theatre array in order. Raw country aliases are resolved to saved tags before comparing theatre members. [Map events](../../crates/recorder-oracle-event-feed/src/map_events.rs) · [Retained script events](../../crates/recorder-oracle-event-feed/src/script_events.rs) · [Faction theatre comparison](../../crates/recorder-oracle-faction-theatres/src/faction_theatres.rs)
