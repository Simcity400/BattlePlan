# End-to-end test suite (`blood/e2e`)

`blood/e2e` holds the end-to-end tables (`*/asks/*.json`, run by `tools/blood/asks.py`), scripts of pictures (`*/*.json`, run by `tools/blood/e2e.py`), defaults (`defaults.json`), fixture manifest (`made.json`), and test inventory (`tests.txt`, checked by `tools/check-e2e-list.py`).

Tables whose required `made.json` fixtures have not yet been produced by `round:T1-made` are marked `waits for made` in `tests.txt` so they are not counted as ready. Once the maker builds a fixture and the table's assertions and baselines are verified against Rust (or Blood), `asks.py` promotes its state automatically.

## Fixtures still waiting on the maker (`round:T1-made`)

Add four maker cases to the T1-made reference patch (`blood/parity/T1-made/tests.patch`) using the existing `at("map-world…/", …)` convention for folders and normal recording output for `clean-metrics`. For each map world, extend `common::map::world_with` with a per-hour frame transformation before `records(...)`, update `metrics.table_ns` for every added table, write the corresponding synthetic installation under `DIR/game` and `DIR/user`, and pass every resulting `.battleplan` through the Blood writer and cell comparison (`notes/units/T1-made.md`).

All three map worlds build on `map-world`'s base geography: land provinces `1..=3` in strategic region `1`, sea province `4` in strategic region `2`, and viewing country `Zedland` (id `701`, tag `ZZA`, slot `7`).

### 1. `map-world-guns-theatres` (`cards-units/guns-and-theatres`)

Produces `DIR/map.battleplan`, `DIR/game`, and `DIR/user` with one visible railway gun and one visible faction theatre pin at hour `0`:

| Subject | Required recording rows & installation files | Rust source |
|---|---|---|
| Railway gun (`Zed Cannon (Zedland)`) | `TableId::RailwayGunCounterInputs` row named `Zed Cannon`, owner `701`, province `1`, valid subunit token in `TableId::LexicalTokens`, known intel; append the gun's ID to `TableId::ProvinceUnitOrder` (`ProvinceUnitOrder.mixed`) for province `1`; localisation `RAILWAY_GUN_HEADER_SINGLE` (`"$NAME$ ($COUNTRY$)"`) | `crates/app-shell/tests/integration/common/map.rs:417-425, 520-539`, `crates/viewer-counters-land/src/gun_members.rs:130-150`, `crates/viewer-counter-products/src/map/counter_tooltips/railway_gun.rs:34-68` |
| Faction theatre (`Zed Theatre`) | `TableId::FactionMembers` row assigning country `701` to a faction; `TableId::FactionTheatres` row named `Zed Theatre`, owner `701`, strategic regions `[1]`, member countries containing `701`, and a recorded absent commander; GUI window `faction_ping_map_icon` with `button`, `count`, `faction_icon` and a resolvable miniature emblem sprite; localisations `ZZ_REGION_LAND`, `FACTION_THEATER_TOOLTIP`, and its country, region, and no-commander keys | `crates/viewer-counters/src/counters/faction_pings.rs:113-142, 208-216, 256-270`, `crates/viewer-counter-products/src/map/faction_theatre_tooltips.rs:91-136, 153-199` |

### 2. `map-world-icons` (`cards-icons/made-up-icons`)

Produces `DIR/map.battleplan`, `DIR/game`, and `DIR/user` at hour `0` with distance cutoffs raised in `DIR/game/common/defines/00_defines.lua` (`AIRBASE_ICON_DISTANCE_CUTOFF = 1000`, `FACILITY_DISTANCE_CUTOFF = 1000`, `RADAR_ICON_DISTANCE_CUTOFF = 1000`; the base `map-world` sets them to `1` while the table views from camera height `120`):

| Icon family | Required recording rows & installation files | Rust source |
|---|---|---|
| Naval headquarters | `SimulationFeatures.dlc_mask` includes `0x8000`, linked building token, positive owned `ProvinceBuildings` row on a land province | `crates/viewer-counters-naval/src/bases.rs:780-799`, `base_windows.rs:224-230` |
| Special project facility | Positive owned `ProvinceBuildings` row and nonzero `FacilityMapFlags` on its land province | `crates/viewer-counters-naval/src/bases.rs:882-909` |
| Rocket site & gun emplacement | State building + site placement, `AirBases` records with `kind = 1` (rocket site) and `kind = 2` (gun emplacement), controlled sites, and matching icon sprites | `crates/viewer-counters-naval/src/bases.rs:967-1027`, `base_windows.rs:579-626` |
| Radar station | Friendly `RadarCoverage` row with matching state/controller relationships | `crates/viewer-counters-naval/src/bases.rs:1097-1117` |
| Strategic location | `StateCores` province/state location lists and resolvable location tokens | `crates/viewer-counters-naval/src/bases.rs:1482-1503` |
| Naval combat result | `TableId::NavalResults` + `TableId::NavalResultCountries` on sea province `4` containing viewer `701` in list `2` and list `0` or `1`, plus a result flag or a member with nonzero `presence_value` | `crates/viewer-counters-naval/src/naval_markers.rs:1350-1357, 1432-1444`, `naval_windows.rs:3111-3136` |
| Naval mission button (optional) | Active `TableId::NavalMissionLedger` + `TableId::TaskForces` entry for viewer `701` on strategic region `2`, because no saved `19f46a0997` picture of `long8` shows a clickable `strategic_navy` mission button | `crates/viewer-counters-naval/src/naval_mission_inputs/hover.rs:175-245` |

Supply matching GUI windows and sprites for each family in `DIR/game` (`crates/viewer-layer-core/src/scene_content.rs:38-54`). Once built, tighten `cards-icons/asks/made-up-icons.json` with exact icon-region crops, gun/rocket card checks, radar highlight check, and a naval-result click.

### 3. `map-world-strikes` (`map-modes/strikes-and-explosions`)

Produces `DIR/map.battleplan` (hours `0..=2`), `DIR/game`, and `DIR/user` with `DRAW_MAP_OBJECTS_CUTOFF = 1000` in `00_defines.lua` and visible 3D entity models with working `attack` animations for `nuke_entity`, `missile_explosion_entity_small`, and `missile_explosion_entity`:

| Effect | Required recording rows & installation files | Rust source |
|---|---|---|
| Nuclear strike (province `1`, hour `1`) | `TableId::NuclearStrikes` row with a distinct ID, `nuke_type = 0`, `province = 1` at hour `1` | `crates/viewer-models/src/strike_effects.rs:9-15, 273-321` |
| Critical shore bombardment (province `2`, hour `1`) | `TableId::MapEvents` row with `sequence = 1`, `hour = 1`, `MapEventPayload::CriticalShoreBombardment(MapEventCriticalBombardment { province: 2 })`, and `next_sequence = 2` carried consistently in later intervals | `crates/viewer-map-text/src/animated_map_text/events.rs:469-493` |
| Missile explosion (province `3`, hour `1`) | `Effect::MissileExplosion` is derived by the viewer from a simulated missile launch: supply a wing, planes, base, equipment variant, lexical token, launch entity, and mission region; for the definition-based launch path set `definition_map_flags & (1 << 33)` and clear `mission_mask & (1 << 17)`, with target region and launch timing that lands on province `3` | `crates/viewer-aircraft/src/aircraft/scenarios.rs:20-21, 163-184`, `crates/viewer-aircraft/src/aircraft.rs:1864-1876, 1938-1980, 3498-3514, 3653-3675` |

**Verification note:** `--step 1` issues a seek and does not guarantee a missile flight has finished or hold animation clocks identical across toggles. Once `map-world-strikes` is built, tighten `map-modes/asks/strikes-and-explosions.json` (or pair it with an `e2e.py` picture script under a controlled clock, `tools/blood/e2e.py:29-33`) to compare localized impact regions around provinces `1`, `2`, and `3` against a matched control at the same elapsed time.

### 4. `clean-metrics` (`commands/dev-metrics-clean`)

Produces `clean-metrics.battleplan`: 25 made-up hours (`0..=24`) on branch `1` via `dashboard_base::test_fixtures::records` (with valid `SessionStart` and `BranchStart`, no gaps, not partial, no recovery notes), where every unpopulated table is set to `TableView::NotRecorded { reason: None }` instead of `TableView::Unavailable { reason: "outside country fixture" }`.

`dev metrics` (`crates/recorder-metrics/src/metrics.rs:116-127`) skips `Complete` and `NotRecorded` tables and exits `0` with `failures == {}` only when no capture-counted table is `Unavailable` or `Truncated`. Every existing synthetic fixture in `made.json` (and `navy.battleplan`) sets unpopulated tables to `Unavailable("outside country fixture")`, every real reference recording (`fixture6`, `fixture8`, `long8`, `uk8`) records `EquipmentAvailability` as `Unavailable("country convoy pool owner mismatch")` (collector bug #23), and the bare columnar `made-*` files have zero sessions (`crates/replay/src/campaign/recorded.rs:307`).
