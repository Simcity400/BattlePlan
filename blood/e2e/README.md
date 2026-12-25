# End-to-end tests

`blood/e2e` holds tables of commands (`*/asks/*.json`, run by `tools/blood/asks.py`), scripts of pictures (`*/*.json`, run by `tools/blood/e2e.py`), what a fresh profile holds (`defaults.json`), the recordings and stacks (`inputs.toml`), the made-up ones (`made.json`) and the list of all tests with their state (`tests.txt`, checked by `tools/check-e2e-list.py`). Each tool says at its head how it is used.

A table whose made-up recording nobody makes yet has the state `waits for made`. It is not counted as ready. The runner notes by itself when a table has passed.

## Made-up worlds with rows of their own

The maker is the Rust tests' program with the hooks of `blood/parity/T1-made/tests.patch`. `crates/app-shell/tests/integration/made_worlds.rs` in that patch puts the rows into every hour of `map-world`; what their installation has beside the map's own files lies as text in `blood/parity/T1-made/worlds/NAME`. `python tools/blood.py made NAME` makes one, with our writer, and `made --judge NAME` asks the Rust programs whether both files say the same.

All build on `map-world`: land provinces 1 and 2 in state 1, 3 in state 2, sea province 4, and Zedland (id 701, tag ZZA) as the country that looks.

| Name | What stands in it |
|---|---|
| `map-world-guns-theatres` | the railway gun Zed Cannon in province 2 and the faction theatre Zed Theatre over strategic region 1 |
| `map-world-icons` | rocket site, gun emplacement and facility in province 1, radar and naval headquarters in province 2, a strategic location in province 3, the result of a naval battle in province 4. Its shaders draw every icon as a plain magenta square on black ground, so a table can ask for a texel's colour |
| `clean-metrics` | a recording and no world: 25 hours in which each table is there, or is said not to be recorded, so `dev metrics` finds nothing wrong |

## Still without a maker: `map-world-strikes` (`map-modes/strikes-and-explosions`)

- The rows are easy: a row of `NuclearStrikes` (`nuke_type` 0, province 1, hour 1) and a `MapEvents` row with `CriticalShoreBombardment` in province 2 (sequence 1, hour 1, `next_sequence` 2 from then on).
- The models are not: `nuke_entity`, `missile_explosion_entity_small` and `missile_explosion_entity` need a state `attack` with an animation. Without one the app takes the effect away at once (`viewer-models/src/entity_animation.rs`, `played_animation`), so somebody has to write a skeleton and a `.anim` file by hand. `flat_roof` in `export_map.rs` writes a mesh without either. `DRAW_MAP_OBJECTS_CUTOFF` has to be above the camera's 120.
- The missile needs a wing with planes, a base, an equipment variant with its lexical token and launch entity, `definition_map_flags & (1 << 33)`, no `mission_mask & (1 << 17)`, province 3 in a strategic region of its own as the wing's, `NDefines.NAirGfx.RANDOM_SCENARIO_ANIMATION_MAX_DELAY = 0`, and a clock that goes on until the flight is over.
- The table compares whole pictures one after the other, so any other movement passes for the effect. With the world it becomes three runs of a script of pictures, whose clock stands still between commands, each with one effect switched off.

## Still without a maker: `reading-lost` (`export/save-partial`)

A video has to fail after some of its frames. None of the recordings does that: in `fixture8` political power can't be told at the first hours and is there afterwards, no view of `rich` is drawn at hour 0 and refused at hour 30, and the damaged ones refuse from their first hour on or not at all. `made.json` says what the recording has to hold. The steps of the table up to the failure were seen in the Rust app (25 December), those after it never.
