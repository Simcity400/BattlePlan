# 1404. Land combat edges and division kills

The land-event hooks that record each land combat's opening roster and each division's exit, and the enemy-killed count derived from a division's share of the damage it dealt.

## Land combat openings and division exits

### Context

The land battle course came from hourly reads and the final result. A battle that started and ended between two reads had no roster, the closing roster was the last hourly read rather than the game's, and no division's losses in a battle were known: the hourly casualties counter mixes every battle a division fought and every other cause.

The game builds a land combat's whole opening roster in its combat-start routine: it creates the combat and both sides, adds the attacking units, the defender and the other units already in the province, and returns the combat. Units that join later go through the combat's own join, which the hourly reads see. The game realises a division's land-combat losses only when that division leaves a combat: its combat-exit routine turns the damage pending against the division into an applied loss and adds the men lost to the division's lifetime casualties counter. This runs for a division that withdraws, retreats or is routed mid-battle and, at the battle's end, for every division still in it. Damage pending in the combat is not applied before that.

### Decision

- **Two hooks**, installed with the land-event family: the combat-start routine, read after it returns, and the division combat-exit routine, read before and after it runs. Both are their own group: if either fails to locate or construct, both are withheld by name (collector status `land_combat_edges_withheld`), `LandCombatEdges` is unavailable with that reason, and the rest of the family stays installed.
- **Opening.** For a land or border-war combat the game registered, one row per member: side, division, manpower and lifetime casualties at the opening. Naval combats and combats the game never registered (interface previews) have no edge.
- **Exit.** One row per division exit: the side it was on, its casualties before and after the loss flush, and its manpower after. After minus before is exactly that division's realised losses in that combat, including a division that left early. The exits at a battle's end hour are its closing roster.
- **Never guessed.** Anything unreadable is withheld by name in the row (`withheld`): the combat, the division, the side or the hour. A division the exit no longer identifies after the flush keeps its before-count and has no after-count. A record never fails the land-event drain, because one decode failure would withhold the hour's battle results and destroyed divisions as well.
- **Storage.** `LandCombatEdges` is a new event table keyed by combat and journal position, so a battle's edges are one key-range read. Where the table is not recorded, the course says its openings and exits were not recorded.
- **Not covered.** Border wars start outside the combat-start routine, so their openings are not recorded; their exits are. A battle already running when a stretch of recording began has no opening.

## Division damage and Enemy killed

### Context

The game keeps no count of the enemy a division has killed. A division's only casualty counter is its own losses ("Casualties taken"). In land combat each attack lowers the target's strength and adds the same damage to a pool of strength damage pending on the target; the pool does not note the attacker. When the target leaves the combat, its loss fraction is the pool over its maximum strength, capped at one and scaled by a define, and every manpower pool of the division loses that fraction, rounded to whole men. Close air support and other damage add to the same pool without an attacking division. A division can be in more than one land combat at once; it still has one pool, and leaving any of its combats flushes all of it.

At the moment an attack is resolved the game has the attacking division, the target and the strength the target lost, and hands them to the per-army combat-log writer. Border-war combats are resolved by the same routine.

### Decision

- **One hook**, a call-site hook on the attack resolver's call to the per-army activity writer, installed with the land-event family after the combat-edge hooks and withheld by name if it fails to locate or construct, or if the edge hooks are withheld. It copies the combat, the attacking division, the target, the attacker's army (none when it is in no army) and the strength lost, and nothing else.
- **Folded at the boundary, published at the exit.** The serialized land-event boundary sums each hour's hits per target, combat, attacker and army, and publishes all of a target's sums as `LandDivisionDamage` rows when any exit of that target is drained, whichever combat the exit is from: that exit flushed the whole pool. Each row keeps the combat its hits came from, and its id names the exit that closed it. The target's destruction drops what is left open; any incomplete hour, or a hit or exit that could not be read, drops everything open and withholds that hour's table. Hourly rows would repeat every attacker and target pair for each hour of a battle, and no reader needs them: a share is only known once the target's losses are realised at its exit.
- **The pool is read at the exit.** `LandCombatEdges` exits carry the strength damage pending on the division before the flush clears it (`pending_strength_raw`), so a share is taken against the whole pool, and losses caused by air support or other damage go to no division.
- **Enemy killed is derived by the recorder.** The `DivisionKills` writer, at each hour both tables are complete, gives each attacker `losses × its damage ÷ pending pool` of each exited target's realised losses (the target's own casualty counter across the exit that closed its rows), and keeps the running total per division, fixed-point with five decimals. The recorded damage can be more than the pool: a hit's strength loss as the attack resolver hands it over can exceed what the pool took from it. In one recorded multiplayer campaign 61 exits, every input read, held 0.01% to 50% more damage than their pool. All the realised losses then came from recorded hits, so they are shared against the damage dealt instead of the pool. A share that cannot be worked out (losses or pool not read) marks the division's count incomplete from that hour. The table is complete from the first hour both inputs are recorded in a branch until either is not; after that it is unavailable for the rest of the branch, because every later count would be short.
- **Meaning.** The figure counts the battles the recording holds. Men lost when a division is destroyed are not in any casualty counter, so they are credited to no one, as in Casualties taken. The shares are exact up to the game's own rounding of each manpower pool to whole men; when the pool exceeds the target's maximum strength the capped losses are still shared in proportion.

## Battles seen only by their result

### Context

A land battle that starts and ends between two hourly reads reaches the battles log only through its combat result, which carries no roster and no division counts. Its combat's opening and exits are in `LandCombatEdges`, drained at the same hour as the result. Divisions that join after the opening go through the combat's own join, which no edge records.

### Decision

- **Sides from the edges.** The land battles log and the land battle details fold each hour's edges per combat and, at the hour a result arrives, name each side from its opening members and every division that exits on that side. A division is named for its owner in `Divisions` at the hour its edge is read: the country that sent it when it is lent. A division with no owner read leaves the side partial.
- **Divisions.** The column means the most divisions present at once. When every division that left the battle was in its opening, the opening is that number. Otherwise a division joined after the start, at a time no edge records, so the log shows the opening count and says it was taken at the battle's start, neither a bound nor missing. The battle details' peak stays unset in that case. A battle with exits but no opening has its sides and no division count.
- **Only what was read whole.** A dark hour, a gap or a new branch forgets every combat's edges held so far, and so does an hour holding an edge whose combat could not be read. A result whose combat opened again in the same hour after divisions had left it takes no edges. Such a battle keeps "not recorded", saying it began and ended between two readings.
