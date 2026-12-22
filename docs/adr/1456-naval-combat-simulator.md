# 1456. A naval combat simulator that fights with the game's own rules

## Context

Players want to know which fleet, designs, orders and doctrine win before they commit years of dockyard output. Outside calculators copy numbers by hand, leave out positioning, screening, engagement risk or carrier air, and go stale with each patch and mod. BattlePlan already reads the user's installation, the recorded mod stack and every ship in a recording.

## Decision

Naval Simulator is a third place beside the map and the dashboard. It works with no recording open.

1. **One engine.** `game-naval` reimplements the game's hour: spotting, engagement risk, arrivals, positioning, screening, target choice, guns, torpedoes, depth charges, carrier strikes, damaged parts, crews that learn as they fight, retreat and escape. It uses the game's fixed-point arithmetic, rounding and synced dice. Its authority is the decompiled code; recorded battles are the check. It holds no game number: every setting is read from the defines of the mod stack in use.
2. **One way in.** `naval-setup` holds a battle as plain data: sides of one or more countries, designs, task forces, research, doctrine, spirits, admiral, planes, conditions and edited values. The page, the command line, share codes, saved battles and the search all pass this value.
3. **Reading the game.** `naval-loadout` turns a setup into ships with the readers BattlePlan already uses for equipment, technologies, doctrines, spirits, advisors, admirals and terrain. A country spirit whose strength focuses change during play (`common/dynamic_modifiers`) is held with its values, taken from the start's history or the recording, and so is an advisor whose recorded strength has grown. A convoy has no unit in the game, only equipment, so it is built from the convoy equipment alone. A player can add their own bonus the same way. Doctrines, spirits and advisors that improve a kind of ship improve every design of it, including bonuses the game gives only to designs drawn up later. The improvements a focus or special project hands out as it completes are not listed; a player types them as the design's own stats. `naval-lab` adds the catalogue the page offers, the game's starting navies, the repeated battles and the search. `naval-record` fills a setup from a recording at an hour; for a battle it also takes the ships that joined later at the hour each one did, the weather as it changed, and the carrier each air wing flew from. With a recording open its mod stack decides; otherwise the installed game and its current mods do.
4. **Typed in, not simulated.** The page asks for fuel, supply, hours away, radar cover, air superiority, mines, naval dominance and codebreaking lead as end values. Their effect on spotting and combat follows the game. A force that is hours away from a battle already under way joins at exactly that hour. There is no sailing, supply network, air war over the region or build-up before a battle.
5. **The search uses real battles.** Find Best Fleet changes only what the player leaves open, within production, navy experience, research year, mastery and admiral level. It fights every candidate with the same dice and proves the leaders with more battles. It does not use a separate model.
6. **The page is BattlePlan's own.** It is one retained menu surface drawn on the page layer below the sidebar and popups. Game art appears as content: flags, ships, modules and portraits. `Shell::want_installed_art` loads that art when no recording is open.
7. **The battle is the game's own window.** The typical battle plays hour by hour in the game's `navalcombatview`, composed by `viewer-game-windows` from the installed or recorded interface files like the event and designer windows, and drawn between the page and its popups. It takes a plain description of the hour, not a recording. `naval_window` in `viewer-native-gui` holds the ship entry layout and sky pictures it shares with the map's battle window. Your side is on the left, and the balance bar fills blue from there.

## Consequences

- A mod that changes a naval define, module, doctrine or trait changes the simulator with no work here. A mechanic the game hard-codes and later changes needs the engine to follow; `simulator run --recording` and the recorded battles show it.
- Battles saved or shared as codes hold names, not numbers. Opening one without its mods is refused by naming what is missing.
- The engine crate is light, with no game reader beneath it, so it builds quickly and can be checked on its own.
