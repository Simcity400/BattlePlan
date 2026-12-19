mod aircraft;
mod ships;
mod weapons;

pub(super) use weapons::counters::Counters;

use super::{
    Block, Game, Result, Rva, Snapshot, TableId, TableRows,
    commanders::{MODIFIER, NAVY_LEADER},
};
use crate::native::game::{
    COUNTRY,
    modifiers::{COUNTRY_MODIFIERS, FEATURE_FLAGS, Modifiers},
};
use engine_native::{
    cgame_state, cland_combat, cnaval_combat as combat, cnaval_combatant as side,
    cweather_manager::region_weather as weather, modifier_accumulator,
    modifier_definition as definition, naval_combat_summary_inputs as summary,
};
use engine_native_memory::modifier_cache::Value;
use engine_native_naval::naval_modifier_trees::{self as trees, Kind, Owner, SideSource};
use engine_native_parts::{cfex_group as group, naval_side_layout};
use engine_sites::linux::OCEAN_KEY;
use replay_data::rows::{
    ModifierBreakdownNode, NavalCombatDetailsRow, NavalCombatSideDetails, NavalCombatSummaryInputs,
    NavalCombatSummaryModifier, NavalDamageSource, NavalModifierKeyTree, NavalModifierTreeRow,
};
use std::collections::{BTreeMap, HashSet};

const PROGRESS: usize = 0xf8;
const ENGAGED: usize = 0xd2;
const COMMANDER: usize = 0x128;
const RETREATING: usize = 0x138;
const SCREENING: usize = 0x140;
const RECENT_JOIN: usize = 0x158;
const ESCORT: usize = 0x160;
const ORIGINAL_HEALTH: usize = 0x170;
const TOTAL_DAMAGE: usize = 0x178;
const DAMAGE_HISTORY: usize = 0x180;
const FIRST_DAMAGE: usize = 0x2b0;
const DAMAGE_COUNT: usize = 0x2b8;
const SIDE_PLANES: usize = 0xf8;
const GROUP_PLANES: [usize; 2] = [0x58, 0x88];
const FEX_MEMBER: Rva = Rva(0x4422a30);
const LEADER_MODIFIERS: usize = 0x3e8;
const STRATEGIC_REGION: usize = 0xe8;
const TEMPLATE: usize = 0x20;
const REGION_TEMPLATE: Rva = Rva(0x448a460);
const SEA_MODIFIERS: usize = 0x130;
const TERRAIN: usize = 0x128;
const TERRAIN_MODIFIER: usize = 0xa8;
const TERRAIN_TYPE: Rva = Rva(0x448b838);
const TERRAIN_DATABASE: Rva = Rva(0x448b9c8);
const TERRAIN_ROOT: Rva = Rva(0x454d920);
const TERRAIN_LIST: usize = 0x40;
const TERRAIN_VALID: usize = 0xc;
const TERRAIN_NAME: usize = 0x10;

struct Battle {
    id: u64,
    pointer: usize,
    province: u32,
    sides: [usize; 2],
    groups: [Vec<usize>; 2],
    weather: usize,
    terrain: usize,
    template: usize,
}

#[derive(Default)]
struct Trees(BTreeMap<Owner, usize>);

impl Trees {
    fn demand(&mut self, owner: Owner, address: usize) -> Result<()> {
        if self
            .0
            .insert(owner, address)
            .is_some_and(|other| other != address)
        {
            return Err("native naval modifier source has conflicting identities");
        }
        Ok(())
    }

    fn capture(self, game: &Game) -> Result<TableRows> {
        let mut rows = Vec::new();
        for ((kind, owner, sub), address) in self.0 {
            let raw = game.modifier_trees(address, trees::KEYS)?;
            let mut trees = Vec::new();
            for (key, nodes) in trees::KEYS.into_iter().zip(raw) {
                let nodes = visible_tree(nodes)?;
                if !nodes.is_empty() {
                    trees.push(NavalModifierKeyTree { key, nodes });
                }
            }
            if !trees.is_empty() || kind == Kind::SideWeather {
                rows.push(NavalModifierTreeRow {
                    kind: kind as u8,
                    owner,
                    sub,
                    trees,
                });
            }
        }
        Ok(TableRows::NavalModifierTrees(rows))
    }
}

// Preserve the root even when every printable leaf of an interior tree is pruned.
pub(super) fn visible_tree(
    nodes: Vec<ModifierBreakdownNode>,
) -> Result<Vec<ModifierBreakdownNode>> {
    let mut stack = Vec::<(usize, u32)>::new();
    let mut out = Vec::new();
    for (index, mut node) in nodes.into_iter().enumerate() {
        if index != 0 && stack.is_empty() {
            return Err("native naval modifier tree has multiple roots");
        }
        let children = node.children;
        if children != 0 {
            node.name.clear();
            node.children = 0;
            stack.push((out.len(), children));
            out.push(node);
            continue;
        }
        let mut kept = node.value != 0;
        if kept {
            out.push(node);
        }
        while let Some((parent, remaining)) = stack.last_mut() {
            out[*parent].children += u32::from(kept);
            *remaining -= 1;
            if *remaining != 0 {
                break;
            }
            let root = *parent;
            stack.pop();
            kept = out[root].children != 0;
            if !kept && root == 0 && out[root].value != 0 {
                out[root].children = 1;
                out.push(ModifierBreakdownNode::default());
            } else if !kept {
                out.truncate(root);
            }
        }
    }
    if !stack.is_empty() {
        return Err("native naval modifier tree truncated");
    }
    Ok(out)
}

impl Game {
    pub(in crate::native::game) fn naval_details(
        &self,
        state: usize,
        layout: &combat::Layout,
        rows: Result<&[combat::Row]>,
        snapshot: &mut Snapshot,
    ) {
        let battles = rows.and_then(|rows| self.detail_battles(state, layout, rows));
        let battles = battles.as_deref().map_err(|&reason| reason);
        let mut trees = Trees::default();
        let details = battles.and_then(|battles| {
            let mut rows = Vec::new();
            for battle in battles {
                rows.push(self.battle_details(state, layout, battle, &mut trees)?);
            }
            rows.sort_unstable_by_key(|row| row.combat);
            Ok(rows)
        });
        let mut carriers = ships::carriers(details.as_deref().unwrap_or_default());
        let ships = battles.and_then(|battles| {
            self.naval_ships(state, layout, battles, &mut carriers, &mut trees)
        });
        let bases = details
            .as_ref()
            .map_err(|&reason| reason)
            .and_then(|details| {
                self.naval_air_bases(details, ships.as_deref().map_err(|&reason| reason)?)
            });
        let complete = details
            .as_ref()
            .map(|_| ())
            .map_err(|&reason| reason)
            .and_then(|_| ships.as_ref().map(|_| ()).map_err(|&reason| reason))
            .and_then(|_| {
                if carriers.is_empty() {
                    Ok(())
                } else {
                    Err("native naval aircraft carrier battle slot absent")
                }
            });
        snapshot.record(
            TableId::NavalCombatDetails,
            details.map(TableRows::NavalCombatDetails),
        );
        snapshot.record(
            TableId::NavalCombatShips,
            ships.map(TableRows::NavalCombatShips),
        );
        snapshot.record(TableId::NavalCombatAirBaseWingHandles, bases);
        snapshot.record(
            TableId::NavalModifierTrees,
            complete.and_then(|_| trees.capture(self)),
        );
        // The comparison oracle alone asks for per-occurrence samples in development.
        snapshot
            .tables
            .push(TableRows::NavalModifierTreeSamples(Vec::new()));
    }

    fn detail_battles(
        &self,
        state: usize,
        layout: &combat::Layout,
        rows: &[combat::Row],
    ) -> Result<Vec<Battle>> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let registry = self.array(state, cgame_state::COMBATS + 8, 8)?;
        let regions = self.array(state, cgame_state::STRATEGIC_REGIONS, 8)?;
        let weather = self.weather_regions(state)?;
        let mut battles = Vec::new();
        let mut ocean = None;
        for row in rows {
            let slot = registry
                .element(row.registry_ordinal, 8)
                .ok_or("native naval combat registry ordinal out of bounds")?;
            let pointer = self.pointer(slot, 0)?;
            if Some(self.pointer(pointer, 0)?) != layout.naval
                || self.field::<u64>(pointer, combat::HANDLE)? != row.id
            {
                return Err("native naval combat changed during capture");
            }
            let sides = [
                self.pointer(pointer, combat::ATTACKER)?,
                self.pointer(pointer, combat::DEFENDER)?,
            ];
            let mut groups = [Vec::new(), Vec::new()];
            let mut seen = HashSet::new();
            for side in sides {
                if Some(self.pointer(side, 0)?) != layout.side.vtable
                    || self.pointer(side, side::COMBAT)? != pointer
                {
                    return Err("native naval combat side mismatch");
                }
            }
            for (index, roots) in [sides, [sides[1], sides[0]]].into_iter().enumerate() {
                for root in roots {
                    for direct in self.pointers(root, layout.side.groups)? {
                        for group in [direct, self.pointer(direct, group::OPPONENT_GROUP)?] {
                            if group == 0 || seen.contains(&group) {
                                continue;
                            }
                            let owner = self.pointer(group, group::SIDE)?;
                            if Some(self.pointer(group, 0)?) != layout.group
                                || !sides.contains(&owner)
                            {
                                return Err("native naval combat group identity mismatch");
                            }
                            if owner == sides[index] {
                                seen.insert(group);
                                groups[index].push(group);
                            }
                        }
                    }
                }
            }
            let province = self.pointer(pointer, combat::PROVINCE)?;
            let region = self.pointer(province, STRATEGIC_REGION)?;
            let id = self
                .mission_region(region, regions)?
                .ok_or("native naval battle outside strategic region")?;
            let template = self.pointer(region, TEMPLATE)?;
            self.check(
                template,
                REGION_TEMPLATE,
                "native naval strategic template type mismatch",
            )?;
            battles.push(Battle {
                id: row.id,
                pointer,
                province: row.province,
                sides,
                groups,
                weather: self.weather_modifiers(weather, id)?,
                terrain: self.sea_terrain(template, &mut ocean)?,
                template,
            });
        }
        Ok(battles)
    }

    fn sea_terrain(&self, template: usize, ocean: &mut Option<usize>) -> Result<usize> {
        let mut terrain = self.pointer(template, TERRAIN)?;
        if terrain == 0 || self.field::<u8>(terrain, TERRAIN_VALID)? == 0 {
            if let Some(pointer) = *ocean {
                return Ok(pointer);
            }
            let root = self.pointer(self.site(TERRAIN_ROOT)?, 0)?;
            self.check(
                root,
                TERRAIN_DATABASE,
                "native terrain registry type mismatch",
            )?;
            let key = self.field::<[u8; 5]>(self.site(OCEAN_KEY)?, 0)?;
            let mut selected = None;
            for pointer in self.pointers(root, TERRAIN_LIST)? {
                if self.field::<u8>(pointer, TERRAIN_VALID)? == 0 {
                    continue;
                }
                self.check(
                    pointer,
                    TERRAIN_TYPE,
                    "native sea terrain definition type mismatch",
                )?;
                if self.text(pointer + TERRAIN_NAME)? == key
                    && selected.replace(pointer).is_some()
                {
                    return Err("duplicate native ocean terrain definition");
                }
            }
            terrain = selected.ok_or("native ocean terrain missing")?;
            self.check(
                terrain + TERRAIN_MODIFIER,
                MODIFIER,
                "native naval terrain modifier type mismatch",
            )?;
            *ocean = Some(terrain);
            return Ok(terrain);
        }
        self.check(terrain, TERRAIN_TYPE, "native naval terrain type mismatch")?;
        self.check(
            terrain + TERRAIN_MODIFIER,
            MODIFIER,
            "native naval terrain modifier type mismatch",
        )?;
        Ok(terrain)
    }

    fn custom_sea(&self, battle: &Battle) -> Result<Vec<u8>> {
        let modifiers = self.array(battle.template, SEA_MODIFIERS, 8)?;
        if modifiers.count == 0 {
            return Ok(Vec::new());
        }
        let weather = battle.weather - weather::MODIFIERS;
        let sea = self.array(weather, weather::CUSTOM_SEA, 2)?;
        if sea.count != modifiers.count {
            return Err("native naval weather custom sea count mismatch");
        }
        let mut result = Vec::new();
        for i in 0..sea.count {
            result.extend_from_slice(&self.field::<[u8; 2]>(sea.data, i as usize * 2)?);
        }
        Ok(result)
    }

    fn battle_details(
        &self,
        state: usize,
        layout: &combat::Layout,
        battle: &Battle,
        trees: &mut Trees,
    ) -> Result<NavalCombatDetailsRow> {
        let mut commanders = [0; 2];
        for (commander, side) in commanders.iter_mut().zip(battle.sides) {
            let pointer = self.pointer(side, COMMANDER)?;
            if pointer != 0 {
                self.check(
                    pointer,
                    NAVY_LEADER,
                    "native naval combat owner type mismatch",
                )?;
                *commander = self.commander_handle(pointer)?;
                if engine_native::creference_registry::resolve_linux(self, &self.image, *commander)?
                    != Some(pointer)
                {
                    return Err("native naval battle commander reference mismatch");
                }
            }
        }
        let definitions = Modifiers::read(self)?;
        let mut sides = [
            NavalCombatSideDetails::default(),
            NavalCombatSideDetails::default(),
        ];
        for (index, row) in sides.iter_mut().enumerate() {
            let side = battle.sides[index];
            row.planes = self.naval_aircraft(state, battle, index, &definitions)?;
            row.commander = commanders[index];
            row.commander_inputs = self.naval_commander(row.commander)?;
            row.units = self
                .pointers(side, side::UNITS)?
                .into_iter()
                .map(|pointer| {
                    let (id, kind) = self.unit(pointer)?;
                    if kind != 1 {
                        return Err("native naval combat unit is not a task force");
                    }
                    Ok(id)
                })
                .collect::<Result<_>>()?;
            row.engaged = self.field(side, ENGAGED)?;
            row.retreating = self.field(side, RETREATING)?;
            row.capital_screening = self.field(side, SCREENING)?;
            row.carrier_screening = self.field(side, SCREENING + 8)?;
            row.positioning = self.field(side, layout.side.positioning)?;
            row.anti_air = self.field(side, layout.side.anti_air)?;
            row.original_health = self.field(side, ORIGINAL_HEALTH)?;
            row.total_damage = self.field(side, TOTAL_DAMAGE)?;
            let history = Block::<{ 36 * 8 }>::read(self, side + DAMAGE_HISTORY)?;
            for (i, value) in row.damage_history.iter_mut().flatten().enumerate() {
                *value = history.field(i * 8)?;
            }
            let mut damage = self.pointer(side, FIRST_DAMAGE)?;
            let mut seen = HashSet::new();
            for _ in 0..self.field::<u64>(side, DAMAGE_COUNT)? {
                if damage == 0 || !seen.insert(damage) {
                    return Err("invalid native naval damage source chain");
                }
                row.damage_by_type.push(NavalDamageSource {
                    token: self.field(damage, 8)?,
                    damage: self.field(damage, 16)?,
                });
                damage = self.pointer(damage, 0)?;
            }
            if damage != 0 {
                return Err("native naval damage source count mismatch");
            }
            row.summary = self.battle_summary(state, battle, index, &definitions)?;
            if let Some(&country) = row.summary.countries.first() {
                for source in SideSource::ALL {
                    if let Some(owner) = trees::side_owner(
                        source,
                        battle.id,
                        Some(country),
                        commanders[index],
                        commanders[1 - index],
                    ) {
                        trees.demand(
                            owner,
                            self.side_accumulator(state, battle, index, source, Some(country))?,
                        )?;
                    }
                }
            }
        }
        let custom = self.custom_sea(battle);
        Ok(NavalCombatDetailsRow {
            combat: battle.id,
            province: battle.province,
            day: self.field(battle.pointer, cland_combat::DAY)?,
            duration: self.field(battle.pointer, cland_combat::DURATION)?,
            progress: self.field(battle.pointer, PROGRESS)?,
            sides,
            custom_sea_error: u8::from(custom.is_err()),
            custom_sea: custom.ok(),
        })
    }

    fn naval_slot(&self, state: usize, raw: u32) -> Result<u32> {
        let links = self.array(state, cgame_state::COUNTRY_LINKS, 4)?;
        let slot = links
            .element(raw, 4)
            .ok_or("native naval combat country link absent")?;
        self.field(slot, 0)
    }

    pub(super) fn naval_country(&self, state: usize, raw: u32) -> Result<usize> {
        let slot = self.naval_slot(state, raw)?;
        let countries = self.array(state, cgame_state::COUNTRIES, 8)?;
        let pointer = self.pointer(
            countries
                .element(slot, 8)
                .ok_or("native naval combat country outside roster")?,
            0,
        )?;
        self.check(
            pointer,
            COUNTRY,
            "native naval combat country type mismatch",
        )?;
        Ok(pointer)
    }

    fn side_accumulator(
        &self,
        state: usize,
        battle: &Battle,
        index: usize,
        source: SideSource,
        first: Option<u32>,
    ) -> Result<usize> {
        match source {
            SideSource::Country => {
                let raw = first.ok_or("native naval combat country missing")?;
                Ok(self.naval_country(state, raw)? + COUNTRY_MODIFIERS)
            }
            SideSource::Terrain => Ok(battle.terrain + TERRAIN_MODIFIER + 0x10),
            SideSource::Weather => Ok(battle.weather),
            SideSource::Commander | SideSource::OpposingCommander => {
                let owner = if source == SideSource::Commander {
                    index
                } else {
                    1 - index
                };
                let leader = self.pointer(battle.sides[owner], COMMANDER)?;
                Ok(if leader == 0 {
                    0
                } else {
                    leader + LEADER_MODIFIERS
                })
            }
        }
    }

    fn battle_summary(
        &self,
        state: usize,
        battle: &Battle,
        index: usize,
        definitions: &Modifiers,
    ) -> Result<NavalCombatSummaryInputs> {
        let pointer = battle.sides[index];
        let slots = self.array(state, cgame_state::COUNTRIES, 8)?.count;
        let mut countries = Vec::new();
        let mut len = 0;
        summary::countries(self, pointer, slots, &mut countries, &mut len)?;
        let secondary = summary::SECONDARY_COUNTRIES;
        let count = self.field::<u32>(
            pointer,
            secondary + naval_side_layout::COUNTRY_COUNT - naval_side_layout::COUNTRIES,
        )?;
        if count > slots {
            return Err("native naval secondary country count exceeds roster");
        }
        let mut node = self.pointer(pointer, secondary)?;
        let mut secondary_countries = Vec::new();
        for _ in 0..count {
            if node == 0 {
                return Err("native naval secondary country list ended early");
            }
            secondary_countries.push(self.field(node, summary::NODE_TAG)?);
            node = self.pointer(node, summary::NODE_NEXT)?;
        }
        if node != 0 {
            return Err("native naval secondary country count mismatch");
        }
        let mut row = NavalCombatSummaryInputs {
            recent_join_penalty: self.field(pointer, RECENT_JOIN)?,
            escort_bonus: self.field(pointer, ESCORT)?,
            countries,
            secondary_countries,
            feature_flags: self.field(self.site(FEATURE_FLAGS)?, 0)?,
            eligibility_callback: definitions.eligibility,
            ..Default::default()
        };
        for (out, key) in row.modifier_metadata.iter_mut().zip(summary::MODIFIER_KEYS) {
            let (_, metadata) = definitions.row(self, key)?;
            *out = [
                metadata.field(definition::FLAGS)?,
                metadata.field(definition::FEATURE_SELECTOR)?,
            ];
        }
        let first = row.countries.first().copied();
        for source in SideSource::ALL {
            if first.is_none()
                && !matches!(
                    source,
                    SideSource::Commander | SideSource::OpposingCommander
                )
            {
                continue;
            }
            let accumulator = self.side_accumulator(state, battle, index, source, first)?;
            if accumulator == 0 {
                continue;
            }
            let mut values = [Value::default(); 5];
            modifier_accumulator::lookup_many_at(
                self,
                accumulator,
                &summary::MODIFIER_KEYS,
                &mut values,
            )?;
            row.modifiers[source as usize] = values.map(|value| NavalCombatSummaryModifier {
                raw: value.raw,
                present: u8::from(value.present),
            });
        }
        Ok(row)
    }
}
