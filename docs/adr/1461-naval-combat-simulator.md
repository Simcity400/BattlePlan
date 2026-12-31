# 1461. A naval battle can be fought again

A player can bring in a task force from a replay, change a design, then ask a search to try thousands of fleets against it. Reading the replay and looking up a module for every shot would make the search pay for the same work thousands of times.

## Decision

The desktop app offers the Naval Battle Simulator as an experiment in Settings → Labs. It starts off. Turning it off stops the current battle and keeps saved setups. The experimental `battleplan-cli simulator` commands work independently of this setting.

Keep the battle setup as data. A saved battle, a share code, the page and the command line describe the same two sides and the sea between them. Resolve ships and rules against the selected game files before fighting. A bad definition stops that trial with a reason.

Give each trial its own damage, decisions and dice. The seed and the order of the rolls determine the battle. A search can divide trials between processors without letting the order in which they finish choose the rolls. Keep the setup apart from the outcome so a player can change one ship and fight again.

## Replaying an earlier simulation

Three rules from the game affect previously saved battles. Count [crew](../../pkg/simulator/loadout/design.blood) in whole people and scale the count once when computing damage. In a [volley](../../pkg/simulator/battle/guns.blood), recalculate the ship's strength after a critical part breaks, before applying the hit that broke it. Stop the volley when the ship sinks and roll for rescue once. Repeating a setup from an earlier simulator can therefore change the losses and the next roll, even with the same seed.

[Setup](../../pkg/naval/setup/setup.blood) · [Dice](../../pkg/simulator/battle/dice.blood) · [Battle](../../pkg/simulator/battle/battle.blood)
