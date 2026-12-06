# 0307. Faction state and measures

Faction structure, goals, resources and theatres, and the faction measures summed over recorded membership.

## Separate faction structure from its live values

Faction details bind a recorded decimal id, with zero reserved for the faction system's own pool. Read faction-owned rows by their faction and ordinal range. A held panel sends changed structure, including goals, pooled resources, manpower occurrences, research sharing and doctrine folders. Projection, goal progress, resource amounts, manpower and the research scientist base are live cells. Goal progress is stored in thousandths of a percent and uses the goal's ordinal as its live row key. A goal appearing in several lists is defined once. Refuse a list whose status or contiguous ordinals are missing. An engine empty resource slot contributes nothing. Keep each manpower occurrence, including repeats of the same country. Raw country zero has its own reserved name, and an unresolved reference stays unnamed and reported.

Cache faction artwork against its catalogue, which makes repeated draws and default-icon lookup cheaper than resolving them per reply. Draw the faction template's sprite or the content default when there is no template. A goal icon comes from its group. Goal names, descriptions, term labels and progress bands come from recorded content, with goal term names keyed by uppercase native token. Scripted names expand in the chosen country's scope, or the recording client's player or observer when the view has no selection. Build that context once for an hour. Read the scripted-name operand tables only when a displayed goal or doctrine requires them. Without content, keep the recorded token and say what could not be resolved.

Goal completion descriptions are a separate tooltip product. The `complete_effect` may query any scope, so the operand tables must be read whole. Resolve the faction leader at the requested hour from the member at ordinal zero, using its canonical country slot for the description. Missing leaders and definitions are named refusals. An absent authored completion effect supplies no prose.

Read history at the cost of changes to recorded rows. Join adjacent equal selections only within continuous coverage, starting a segment after an unread interval, history break or restarted recording run. Name each selection at the first hour of its run. Shared programs use their active project at that hour. Upgrade identity is the account, holder and group, and the account contributes only while explicitly a member. Minimum upgrades have one lane per group. Keep separate manpower lanes for repeated occurrences of a country, resolving its slot at each occurrence's start. The per-run lexical dictionary only grows, so its last hour can supply spellings. Cache a naming frame per hour and whether it needs scripted or program operands.

[Faction state](../../crates/dashboard-wars/src/products/faction_state.rs) · [Details](../../crates/dashboard-wars/src/products/faction_state/details.rs) · [Goal names](../../crates/dashboard-wars/src/products/faction_state/goals.rs) · [Goal rewards](../../crates/dashboard-land/src/products/doctrine_mastery/rewards.rs) · [History](../../crates/dashboard-wars/src/products/faction_state/history.rs)

## Sum faction measures over recorded membership

The followed roster panel carries structure, and the UI sums its followed member values when painting. Resolve member slots under the identity rule at the requested hour, and preserve whether each recorded roster is incomplete. An unknown roster or member value makes the affected faction total unknown.

For history, the default membership policy sums each country only during its recorded membership. The end and ever policies use the membership at the final hour or any membership during the window, respectively, and sum those countries across the full window. A custom group contributes each listed country over its clipped spans, or the whole window if the member has no spans. A bin that intersects missing evidence cannot supply a total. Missing membership matters across each policy's selection period.

The recorder's own per-hour faction rows give exact bin extrema for the default membership policy. Other policies read each member's chart once. Their member extrema sum to bounds for a multi-hour bin, since the members' peaks or lows may occur at different times.

[Faction rosters and history](../../crates/dashboard-wars/src/products/factions.rs)

## Keep native faction theatre identity and ordering for playback

The political map uses the first strategic region for the theatre's pin and averages all listed regions for its anchor. A faction member can see the pin unless its tag is hidden. The count is the theatre's stored country count, while the tooltip names the theatre, owner, commander and countries. Preserve native list order and signed region id bits. The commander reference stores its type before its id, and a zero pair represents absence. The name keeps its original bytes.

Authenticate the embedded manager against its faction before trusting the theatre array. Size all arenas from the original live headers before copying. The shared faction icon is acquired and counted once for a faction with theatres. Demand includes rows omitted for space so insufficient capacity cannot reduce the recorded requirement. A faction with zero theatres needs no icon copy.

Walk the theatre's native stride and keep hidden tags sorted by canonical slot. Inspect every header during sizing, and check list contents when copying that row. Test fixtures cover inline and heap names including unreadable heap terminators, an empty theatre list, an empty set of regions or countries and a split commander reference whose id word alone is zero.

[Faction theatre reader](../../crates/engine-land-inputs/src/cfaction_theater_manager.rs)
