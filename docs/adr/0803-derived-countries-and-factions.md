# 0803. Derived country identity, groups and factions

How derived writers name countries, store tag, appearance and group changes as spans, and attribute faction accounts and totals.

## Country identity is a slot and a linked raw ID
A country identity is its canonical slot and raw country ID, witnessed by a Countries row and a link resolving to its own slot. A raw alias names the unique identity at the slot it resolves to. Null or unlinked references, and slots with several resolving holders, have no unique identity. A tag holder is the first resolving country in raw ID order; an unresolved holder is kept when the tag exists without a resolving country. Incomplete country or link tables close the live tags and open a span naming the missing evidence.

[Identity](../../crates/recorder-derive-world/src/identity.rs) · [Tag holders](../../crates/recorder-derive-framework/src/holders.rs)

## Tag, appearance and group changes are spans
Tag holder, appearance and group rows are intervals keyed with an epoch, so removing and later restoring a fact makes a new span. Tag epochs are numbered in tag order so insertion order and resumes cannot change persisted keys. Each appearance span refers to a stable encoded fact for the holder's map colour, name operands, reachable overlord operands and flag inputs. Playback localises names from recorded content and picks flag artwork from the flag operands. Missing required appearance inputs can withhold the whole history, with an unknown span until they return.

[Appearance spans](../../crates/recorder-derive-world/src/looks.rs) · [Tag holders](../../crates/recorder-derive-framework/src/holders.rs)

## Group spans: players, factions and wars
Group spans hold human players, factions and wars. Faction names carry the literal and token operands and the recorded spelling when present. Order zero is the faction leader. A missing roster or unresolved country leaves the relevant history unobserved; positively identified members keep their spans. A war continues until its witnessed end falls due, even when no relevant row changes that hour. War starts and capitulations use their recorded event dates and enter the log once. On resume, watched inputs are rebuilt from the held tables before spans update.

[Group spans](../../crates/recorder-derive-world/src/groups.rs)

## Faction account ownership
`FactionAccountOwners` assigns a faction account while the raw account country resolves to exactly one country holding its canonical slot, using explicit membership when it names a single faction. A former member keeps its last faction only while the same holder still owns the account, hours are continuous and membership indexes stay reliable. Ambiguous membership or a changed holder removes the inferred owner. An unresolved member allows only explicit memberships to publish. An incomplete input breaks continuity. Resume primes owners and holder tags from the commit.

[Account ownership](../../crates/recorder-derive-politics/src/faction_accounts.rs)

## Faction totals withhold on missing members
`FactionTotals` uses current membership; a faction without a member has no row. Territory columns use each member's territory total by canonical slot; factory measures use the live raw country's factory row with the game's counting rule. The human-player group is excluded. A missing member operand or incomplete roster withholds the affected totals rather than giving smaller numbers. A roster or identity change recomputes all faction sums; a factory or territory change re-evaluates only its factions. Rosters and sums are rebuilt from tables on resume.

[Faction totals](../../crates/recorder-derive-politics/src/faction_totals.rs)
