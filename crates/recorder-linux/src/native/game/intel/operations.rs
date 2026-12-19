mod trade;

use super::super::{
    COUNTRY, IDLER, IN_GAME_IDLER, LOCAL_PLAYER, PROVINCE, STATE,
    cores::words,
    equipment::{EQUIPMENT_POOL, EQUIPMENT_TYPE, entries},
    modifiers::{COUNTRY_MODIFIERS, Modifiers},
};
use super::{
    AGENCY, Array, Block, COUNTRY_AGENCY, Country, Game, OPERATION, OPERATIVE, Recorded, Result,
    Rva, Snapshot, TableId, TableRows,
    agencies::Agency,
    country_slot,
    operatives::{ASSIGNMENT, COOLDOWN_END, COOLDOWN_KIND, COOLDOWN_START},
    visibility::STATE_ID,
};
use engine_intelligence::{
    agency_operation_buffers as buffers, ccountry_operation_token_manager as tokens,
    operation_token_target_entry as entry,
};
use engine_native::{
    allocation_equipment_row as allocation, ccountry, cequipment_type, cequipment_variant::pool,
    cgame_state, coperation, coperation_instance as instance, creference_registry, cstate,
    equipment_entry, operation_assigned_operative as assigned, operative_action as action,
};
use engine_native_intelligence::{
    cintelligence_agency as agency, coperative_leader as leader,
    operative_action_implementation as mission, operative_missions,
};
use engine_native_parts::{cideology_group, cstatic_modifier};
use replay_data::rows::{
    AgencyBufferedOffer, AgencyBufferedOperation, AgencyOperationBuffersRow,
    OperationAssignmentRow, OperationEquipment, OperationEquipmentTotal, OperationRequirement,
    OperationRow, OperationTokensRow, OperativeEffect, OperativeEffectModifier,
    OperativeMissionRow,
};
use std::{collections::HashSet, sync::Arc};

const OPERATION_MANAGER: Rva = Rva(0x447dfe0);
const OPERATION_DEFINITION: Rva = Rva(0x447dd48);
const OPERATION_PHASE: Rva = Rva(0x447e308);
const OPERATION_RESOURCES: Rva = Rva(0x447e380);
pub(super) const TOKEN_MANAGER: Rva = Rva(0x447e4e8);
const EMPTY_TOKENS: Rva = Rva(0x454f750);
const OPERATION_BUFFERS: Rva = Rva(0x459f618);
const IDEOLOGY_GROUP: Rva = Rva(0x43acc50);
const COUNTRY_OPERATIONS: usize = 0x1548;
pub(super) const COUNTRY_TOKENS: usize = 0x1550;
const OPERATIONS: usize = 0x10;
const PREPARATION_REQUIRED: usize = 0x38;
const FLAG_40: usize = 0x40;
const AUTO_REPEAT: usize = 0x41;
const RESOURCES: usize = 0x150;
const SELECTION: usize = 0x08;
const VARIANT_DEFINITION: usize = 0x3f8;
const CAPITAL: usize = 0xff0;
const PROVINCE_STATE: usize = 0xe0;
const PENDING: usize = 0xe78;
const PENDING_PRESENT: usize = 0xe98;
const PENDING_MISSION: Rva = Rva(0x43aa2e0);
const BOOST_IDEOLOGY: usize = 0x50;
const NATIONALITIES: usize = 0xe58;
const NATIONALITY_MODIFIER: usize = 0x130;
const STATIC_MODIFIERS: Rva = Rva(0x45b76b0);
const STATIC_MODIFIER: Rva = Rva(0x4479ff8);
const NETWORK_GAIN_CHEAT: Rva = Rva(0x45a1784);
const RESISTANCE: Rva = Rva(0x4485bb8);
const ROOT_OUT_EFFECTIVENESS: u32 = 0x200;
const OPERATIVE_MODIFIERS: usize = 0x3e8;
const OPERATIVE_CONTROLLER: usize = 0xa40;
const WARNING_HANDLES: usize = 0x1b8;
const MAP_SELECTED: usize = 0xf84;
const COMPLETED: Rva = Rva(0x447df68);
const COMPLETION_HISTORY: usize = 0x28;
const HISTORY_MAP: usize = 8;
const TARGET_MAP: usize = 0x10;
const OPERATION_DAYS: usize = 0x138;
const TIME_MULTIPLIER: usize = 0x4f0;
const HAS_TIME_MULTIPLIER: usize = 0x4f8;
const SCALE_WITH_ALL_TARGETS: usize = 0x7b9;
const DEFAULT_TIME_MULTIPLIER: Rva = Rva(0x45a8e20);
const DEFENSE_COST_FACTOR: Rva = Rva(0x45a8db0);
const OPERATION_SPEED: u32 = 0x28f;

struct Operation {
    id: u64,
    owner: u32,
    pointer: usize,
    assignments: Array,
}

struct MissionContext {
    state: usize,
    countries: Array,
    links: Array,
    states: Array,
}

impl MissionContext {
    fn country(&self, game: &Game, id: u32) -> Result<usize> {
        let slot = country_slot(game, self.links, id)?;
        let entry = self
            .countries
            .element(slot, 8)
            .ok_or("native operative country outside roster")?;
        let pointer = game.pointer(entry, 0)?;
        game.check(
            pointer,
            COUNTRY,
            "native operative country identity mismatch",
        )?;
        Ok(pointer)
    }

    fn nationality(&self, game: &Game, operative: usize, target: u32) -> Result<bool> {
        let canonical = |id| {
            if id == 0 {
                Ok(0)
            } else {
                country_slot(game, self.links, id)
            }
        };
        let target = canonical(target)?;
        for id in words(game, game.array(operative, NATIONALITIES, 4)?)? {
            if canonical(id)? == target {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn network_scale(&self, game: &Game, owner: usize) -> Result<i32> {
        if game.field::<u8>(game.site(NETWORK_GAIN_CHEAT)?, 0)? == 0 {
            return Ok(1);
        }
        let local = game.field::<u32>(self.state, LOCAL_PLAYER)?;
        let player = if local as i32 > 0 {
            local
        } else {
            game.field(self.state, LOCAL_PLAYER + 4)?
        };
        Ok(if player != 0 && self.country(game, player)? == owner {
            100
        } else {
            1
        })
    }

    fn resistance_country(&self, game: &Game, id: i32, fallback: u32) -> Result<u32> {
        let slot = self
            .states
            .element(id as u32, 8)
            .ok_or("native operative resistance state outside roster")?;
        let state = game.pointer(slot, 0)?;
        if game.operation_state(self.states, state)? != id as u32 {
            return Err("native operative resistance state mismatch");
        }
        let resistance = state + cstate::RESISTANCE;
        game.check(
            resistance,
            RESISTANCE,
            "native operative resistance type mismatch",
        )?;
        let country = game.field::<u32>(resistance, operative_missions::RESISTANCE_COUNTRY)?;
        let active = game.field::<u8>(resistance, operative_missions::RESISTANCE_ACTIVE)?;
        Ok(if active != 0 && country as i32 > 0 {
            country
        } else {
            fallback
        })
    }

    fn effect(
        &self,
        game: &Game,
        operative: usize,
        row: &mut OperativeMissionRow,
        pending: bool,
    ) -> Result<Option<Arc<OperativeEffect>>> {
        let (variant, target, state) = if pending {
            (row.pending_variant, row.pending_country, row.pending_state)
        } else {
            (row.variant, row.target_country, row.target_state)
        };
        let Some(variant) = variant else {
            return Ok(None);
        };
        let keys: &[(u32, &[u8])] = match variant {
            action::BUILD_NETWORK => &[
                (0x212, b"MODIFIER_INTEL_NETWORK_GAIN"),
                (0x213, b"MODIFIER_INTEL_NETWORK_GAIN_FACTOR"),
            ],
            action::QUIET_NETWORK => return Ok(None),
            action::COUNTER_INTELLIGENCE => &[(0x1ff, b"MODIFIER_INTELLIGENCE_AGENCY_DEFENSE")],
            action::ROOT_OUT_RESISTANCE => &[(
                ROOT_OUT_EFFECTIVENESS,
                b"MODIFIER_ROOT_OUT_RESISTANCE_EFFECTIVENESS_FACTOR",
            )],
            action::BOOST_IDEOLOGY => &[(0x20e, b"MODIFIER_BOOST_IDEOLOGY_MISSION_FACTOR")],
            action::CONTROL_TRADE => &[(0x20b, b"MODIFIER_CONTROL_TRADE_MISSION_FACTOR")],
            action::DIPLOMATIC_PRESSURE => {
                &[(0x20c, b"MODIFIER_DIPLOMATIC_PRESSURE_MISSION_FACTOR")]
            }
            action::PROPAGANDA => &[(0x20d, b"MODIFIER_PROPAGANDA_MISSION_FACTOR")],
            _ => return Err("unsupported native operative mission effect"),
        };
        let target = target.ok_or("missing native operative mission target")?;
        let context = match (variant, state) {
            (action::ROOT_OUT_RESISTANCE, Some(id)) if id > 0 => {
                self.resistance_country(game, id, target)?
            }
            _ => target,
        };
        let nationality = self.nationality(game, operative, context)?;
        let owner = self.country(game, row.owner_country)?;
        let mut roots = [0, operative + OPERATIVE_MODIFIERS, 0];
        if variant != action::COUNTER_INTELLIGENCE {
            roots[0] = owner + COUNTRY_MODIFIERS;
        }
        if nationality {
            roots[2] = game.operative_nationality_modifier()?.unwrap_or(0);
        }
        let registry = Modifiers::read(game)?;
        let mut modifiers = Vec::new();
        for &(key, expected) in keys {
            registry.operands(game, key, expected)?;
            let mut values = [0_i64; 3];
            let mut sources = std::array::from_fn(|_| Arc::new(Vec::new()));
            for (index, root) in roots.into_iter().enumerate() {
                if root != 0 {
                    let [tree] = game.modifier_trees(root, [key])?;
                    values[index] = tree
                        .first()
                        .ok_or("native operative modifier tree empty")?
                        .value;
                    sources[index] = Arc::new(tree);
                }
            }
            if !pending && variant == action::ROOT_OUT_RESISTANCE {
                row.root_out_country_factor = Some(values[0]);
                row.root_out_operative_factor = Some(values[1]);
                row.root_out_nationality = Some(u8::from(nationality));
            }
            modifiers.push(OperativeEffectModifier {
                key,
                value: values.into_iter().fold(0, i64::wrapping_add),
                sources: Some(sources),
            });
        }
        let owned_states = if target as i32 > 0 {
            game.array(self.country(game, target)?, ccountry::OWNED_STATES, 8)?
                .count as i32
        } else {
            0
        };
        let network_gain_scale = if variant == action::BUILD_NETWORK {
            self.network_scale(game, owner)?
        } else {
            1
        };
        Ok(Some(Arc::new(OperativeEffect {
            owned_states,
            network_gain_scale,
            trade_opinion: if variant == action::CONTROL_TRADE {
                self.trade_opinion(game, target, row.owner_country).ok()
            } else {
                None
            },
            modifiers,
        })))
    }
}

impl Game {
    pub(in crate::native::game) fn operative_nationality_modifier(&self) -> Result<Option<usize>> {
        let database = self.pointer(self.site(STATIC_MODIFIERS)?, 0)?;
        if database == 0 {
            return Ok(None);
        }
        let modifier = self.pointer(database, NATIONALITY_MODIFIER)?;
        if modifier == 0 {
            return Ok(None);
        }
        self.check(
            modifier,
            STATIC_MODIFIER,
            "native operative nationality modifier mismatch",
        )?;
        Ok(Some(modifier + cstatic_modifier::ACCUMULATOR))
    }

    pub(super) fn operations(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        let operations = self.operation_roster(countries);
        let roster = operations.as_deref().map_err(|&reason| reason);
        snapshot.record(
            TableId::Operations,
            roster.and_then(|rows| self.operation_rows(state, rows, links)),
        );
        snapshot.record(
            TableId::OperationAssignments,
            roster.and_then(|rows| self.operation_assignments(rows)),
        );
        snapshot.record(
            TableId::AgencyOperationBuffers,
            self.operation_buffers(state, countries, links),
        );
        snapshot.scheduled(TableId::OperationTokens, hour, full, || {
            self.operation_tokens(countries, links)
        });
    }

    fn operation_roster(&self, countries: &[Country]) -> Result<Vec<Operation>> {
        let mut operations = Vec::new();
        let mut seen = HashSet::new();
        for country in countries {
            let manager = self.pointer(country.pointer, COUNTRY_OPERATIONS)?;
            let head = Block::<32>::read(self, manager)?;
            if head.pointer(0)? != self.site(OPERATION_MANAGER)?
                || head.pointer(8)? != country.pointer
            {
                return Err("native operation manager identity mismatch");
            }
            let roster = Array::from_header(head.field(OPERATIONS)?, 8)
                .ok_or("invalid native operation roster")?;
            for pointer in self.read_slots(roster)? {
                let id = self.reference(pointer, OPERATION, instance::REFERENCE_TYPE)?;
                if id == 0
                    || !seen.insert(id)
                    || self.pointer(pointer, instance::OWNER_COUNTRY)? != country.pointer
                {
                    return Err("duplicate or invalid native operation identity");
                }
                operations.push(Operation {
                    id,
                    owner: country.id,
                    pointer,
                    assignments: self.array(
                        pointer,
                        instance::ASSIGNED_OPERATIVE_DATA,
                        assigned::STRIDE,
                    )?,
                });
            }
        }
        Ok(operations)
    }

    fn operation_assignments(&self, roster: &[Operation]) -> Result<TableRows> {
        let mut rows = Vec::new();
        for operation in roster {
            for ordinal in 0..operation.assignments.count {
                let at = operation
                    .assignments
                    .element(ordinal, assigned::STRIDE)
                    .ok_or("invalid native operation assignment")?;
                let slot = Block::<12>::read(self, at)?;
                rows.push(OperationAssignmentRow {
                    operation: operation.id,
                    ordinal,
                    operative: slot.field(assigned::HANDLE)?,
                    selection: slot.field(SELECTION)?,
                });
            }
        }
        Ok(TableRows::OperationAssignments(rows))
    }

    fn operation_definition(&self, pointer: usize) -> Result<u32> {
        self.check(
            pointer,
            OPERATION_DEFINITION,
            "native operation definition mismatch",
        )?;
        self.field(pointer, coperation::TOKEN_ID)
    }

    fn operation_archetype(&self, definition: usize) -> Result<u32> {
        self.check(
            definition,
            EQUIPMENT_TYPE,
            "native operation equipment type mismatch",
        )?;
        let archetype = self.pointer(definition, cequipment_type::ARCHETYPE)?;
        self.check(
            archetype,
            EQUIPMENT_TYPE,
            "native operation equipment archetype mismatch",
        )?;
        self.field(archetype, cequipment_type::TOKEN)
    }

    fn operation_requirements(&self, pointer: usize) -> Result<Vec<OperationRequirement>> {
        self.check(
            pointer + RESOURCES,
            OPERATION_RESOURCES,
            "native operation resources type mismatch",
        )?;
        let list = self.array(
            pointer,
            instance::REQUIREMENT_DATA,
            instance::REQUIREMENT_STRIDE,
        )?;
        entries::<{ instance::REQUIREMENT_STRIDE }, _>(self, list, |body| {
            let equipment = body.pointer(instance::REQUIREMENT_EQUIPMENT)?;
            Ok(OperationRequirement {
                amount: body.field(instance::REQUIREMENT_AMOUNT)?,
                days: body.field(instance::REQUIREMENT_DAYS)?,
                archetype: if equipment == 0 {
                    0
                } else {
                    self.operation_archetype(equipment)?
                },
                equipment: u8::from(equipment != 0),
                uses_time: body.field(instance::REQUIREMENT_USES_TIME)?,
            })
        })
    }

    fn operation_rows(
        &self,
        state: usize,
        roster: &[Operation],
        links: Array,
    ) -> Result<TableRows> {
        let provinces = self.array(state, cgame_state::PROVINCES, 8)?;
        let mut rows = Vec::with_capacity(roster.len());
        for operation in roster {
            let pointer = operation.pointer;
            let body = Block::<{ instance::DETECTED + 1 }>::read(self, pointer)?;
            let target = body.field(instance::TARGET_COUNTRY_ID)?;
            if target != 0 {
                country_slot(self, links, target)?;
            }
            let province = body.pointer(instance::TARGET_PROVINCE)?;
            let target_province = (province != 0)
                .then(|| self.province_id(province, provinces))
                .transpose()?;
            let phases = self
                .pointers(pointer, instance::PHASE_DATA)?
                .into_iter()
                .map(|phase| {
                    self.check(
                        phase,
                        OPERATION_PHASE,
                        "native operation phase type mismatch",
                    )?;
                    self.field(phase, instance::PHASE_TOKEN)
                })
                .collect::<Result<Vec<u32>>>()?;
            let pool = pointer + instance::EQUIPMENT_POOL;
            self.check(
                pool,
                EQUIPMENT_POOL,
                "native operation equipment pool mismatch",
            )?;
            let items = self.array(pool, pool::ITEMS, equipment_entry::STRIDE)?;
            let equipment = entries::<{ equipment_entry::STRIDE }, _>(self, items, |item| {
                let variant = item.pointer(equipment_entry::VARIANT)?;
                Ok(OperationEquipment {
                    variant: self.variant(variant)?,
                    archetype: self
                        .operation_archetype(self.pointer(variant, VARIANT_DEFINITION)?)?,
                    amount: item.field(equipment_entry::AMOUNT)?,
                })
            })?;
            let totals = self.array(pool, pool::ALLOCATIONS, allocation::STRIDE)?;
            let equipment_totals = entries::<{ allocation::STRIDE }, _>(self, totals, |total| {
                let archetype = total.pointer(allocation::ARCHETYPE)?;
                self.check(
                    archetype,
                    EQUIPMENT_TYPE,
                    "native operation allocation type mismatch",
                )?;
                Ok(OperationEquipmentTotal {
                    archetype: self.field(archetype, cequipment_type::TOKEN)?,
                    amount: total.field(allocation::AMOUNT)?,
                })
            })?;
            let flag = |offset| match body.field::<u8>(offset)? {
                value @ 0..=1 => Ok(value),
                _ => Err("invalid native operation flag"),
            };
            rows.push(OperationRow {
                id: operation.id,
                owner: operation.owner,
                target,
                target_province,
                definition_token: self.operation_definition(body.pointer(instance::DEFINITION)?)?,
                preparation_current: body.field(instance::PREPARATION_CURRENT)?,
                preparation_required: body.field(PREPARATION_REQUIRED)?,
                flag_40: flag(FLAG_40)?,
                auto_repeat: flag(AUTO_REPEAT)?,
                terminal: flag(instance::TERMINAL)?,
                start_hour: body.field(instance::START_HOUR)?,
                duration_days: body.field(instance::DURATION_DAYS)?,
                phase_count: phases.len() as u32,
                assigned_slots: operation.assignments.count,
                bonus: flag(instance::BONUS)?.into(),
                detected: flag(instance::DETECTED)?.into(),
                effect_description: body
                    .text(self, pointer, instance::EFFECT_DESCRIPTION)?
                    .into(),
                phases,
                requirements: self.operation_requirements(pointer)?,
                equipment,
                equipment_totals,
                equipment_allow_zero: self.field(pool, pool::ALLOW_ZERO)?,
            });
        }
        Ok(TableRows::Operations(rows))
    }

    fn operation_tokens(&self, countries: &[Country], links: Array) -> Result<TableRows> {
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        for country in countries {
            let manager = self.pointer(country.pointer, COUNTRY_TOKENS)?;
            let body = Block::<{ tokens::TARGETS + 17 }>::read(self, manager)?;
            if body.pointer(0)? != self.site(TOKEN_MANAGER)?
                || body.pointer(tokens::COUNTRY)? != country.pointer
            {
                return Err("native operation token manager identity mismatch");
            }
            if body.field::<[u8; 9]>(tokens::TARGETS + 8)? == [0; 9] {
                if body.pointer(tokens::TARGETS)? != self.site(EMPTY_TOKENS)? {
                    return Err("invalid native operation token empty storage");
                }
                continue;
            }
            seen.clear();
            self.intel_map::<{ entry::STRIDE }>(
                manager + tokens::TARGETS,
                links,
                |target, body| {
                    if !seen.insert(target) {
                        return Err("duplicate native operation token target");
                    }
                    let list = Array::from_header(body.field(entry::TOKENS)?, entry::TOKEN_STRIDE)
                        .ok_or("invalid native operation token vector")?;
                    rows.push(OperationTokensRow {
                        owner: country.id,
                        target,
                        tokens: words(self, list)?,
                    });
                    Ok(())
                },
            )?;
        }
        rows.sort_unstable_by_key(|row| (row.owner, row.target));
        Ok(TableRows::OperationTokens(rows))
    }

    fn operation_state(&self, states: Array, pointer: usize) -> Result<u32> {
        if pointer == 0 {
            return Ok(0);
        }
        self.check(pointer, STATE, "native operation target state mismatch")?;
        let id = self.field(pointer, STATE_ID)?;
        let slot = states
            .element(id, 8)
            .ok_or("native operation target outside state roster")?;
        if self.pointer(slot, 0)? != pointer {
            return Err("native operation target state differs from roster");
        }
        Ok(id)
    }

    fn completion_map<const N: usize>(
        &self,
        map: &Block<17>,
        probe: usize,
    ) -> Result<Vec<Block<N>>> {
        let data = map.pointer(0)?;
        let count = map.field::<u32>(8)?;
        let mask = map.field::<u32>(12)?;
        let overflow = map.field::<u8>(16)?;
        let buckets = mask
            .checked_add(1)
            .ok_or("native operation history mask overflow")?;
        if data == 0 || !buckets.is_power_of_two() || count > buckets {
            return Err("invalid native operation history map");
        }
        let slots = buckets as usize + usize::from(overflow);
        if self.field::<u8>(data + slots * N, probe)? != u8::MAX {
            return Err("native operation history end marker missing");
        }
        let mut rows = Vec::new();
        for index in 0..slots {
            let entry = Block::<N>::read(self, data + index * N)?;
            let distance = entry.field::<u8>(probe)?;
            if distance > overflow {
                return Err("invalid native operation history probe");
            }
            if distance != 0 {
                rows.push(entry);
            }
        }
        if rows.len() != count as usize {
            return Err("native operation history count mismatch");
        }
        Ok(rows)
    }

    fn completed_operations(
        &self,
        owner: &Country,
        target: &Country,
        definition: usize,
        links: Array,
    ) -> Result<i32> {
        let manager = self.pointer(owner.pointer, COUNTRY_OPERATIONS)?;
        self.check(
            manager,
            OPERATION_MANAGER,
            "native operation history manager mismatch",
        )?;
        if self.pointer(manager, 8)? != owner.pointer {
            return Err("native operation history owner mismatch");
        }
        let history = manager + COMPLETION_HISTORY;
        self.check(history, COMPLETED, "native operation history type mismatch")?;
        let token = self.operation_definition(definition)?;
        let all_targets = self.field::<u8>(definition, SCALE_WITH_ALL_TARGETS)? != 0;
        let definitions = Block::<17>::read(self, history + HISTORY_MAP)?;
        for entry in self.completion_map::<0x28>(&definitions, 4)? {
            if entry.field::<u32>(8)? != token {
                continue;
            }
            let mut total = 0_i32;
            let map = Block::<17>(entry.field(TARGET_MAP)?);
            let entries = self.completion_map::<12>(&map, 0)?;
            for item in entries {
                let country = item.field::<u32>(4)?;
                if all_targets
                    || (country != 0
                        && country_slot(self, links, country)? == target.canonical_slot)
                {
                    total = total.wrapping_add(item.field(8)?);
                }
            }
            return Ok(total);
        }
        Ok(0)
    }

    fn offer_duration(
        &self,
        owner: &Country,
        target: &Country,
        definition: usize,
        links: Array,
    ) -> Result<i32> {
        let speed = Modifiers::read(self)?.operands(
            self,
            OPERATION_SPEED,
            b"MODIFIER_INTELLIGENCE_OPERATION_SPEED",
        )?;
        let [speed] = self.country_modifiers(owner.pointer, [OPERATION_SPEED], [speed])?;
        let multiplier = if self.field::<u8>(definition, HAS_TIME_MULTIPLIER)? != 0 {
            self.field::<i64>(definition, TIME_MULTIPLIER)?
        } else {
            self.field(self.site(DEFAULT_TIME_MULTIPLIER)?, 0)?
        };
        let repeated = if multiplier == 0 {
            0
        } else {
            let count = self.completed_operations(owner, target, definition, links)?;
            multiplier.wrapping_mul(i64::from(count))
        };
        let agency = self.pointer(target.pointer, COUNTRY_AGENCY)?;
        self.check(agency, AGENCY, "native operation target agency mismatch")?;
        if self.pointer(agency, agency::OWNER_COUNTRY)? != target.pointer {
            return Err("native operation target agency owner mismatch");
        }
        let defense = self.field::<i64>(agency, agency::DEFENSE)?;
        let defense_factor = self.field::<i64>(self.site(DEFENSE_COST_FACTOR)?, 0)?;
        let defense = defense.wrapping_mul(defense_factor) / 100_000;
        let factor = defense
            .wrapping_add(100_000)
            .wrapping_mul(repeated.wrapping_add(100_000))
            / 100_000;
        let factor = factor.wrapping_mul(100_000_i64.wrapping_sub(speed)) / 100_000;
        let days = self.field::<i32>(definition, OPERATION_DAYS)?;
        Ok((factor.wrapping_mul(i64::from(days)) / 100_000) as i32)
    }

    fn operation_buffers(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
    ) -> Result<TableRows> {
        let root = self.site(OPERATION_BUFFERS)?;
        let player = self.field::<u64>(state, LOCAL_PLAYER)?;
        let viewing = if player as i32 > 0 {
            player as u32
        } else {
            (player >> 32) as u32
        };
        let revision = self.field::<u32>(root, buffers::REVISION)?;
        let states = self.array(state, cgame_state::STATES, 8)?;
        let country = |id| {
            let slot = country_slot(self, links, id)?;
            countries
                .iter()
                .find(|country| country.canonical_slot == slot)
                .ok_or("native operation target country missing")
        };
        let capital = |country: &Country| {
            let id = self.field::<i32>(country.pointer, CAPITAL)?;
            if id <= 0 || id as u32 >= states.count {
                return Ok(0);
            }
            let slot = states
                .element(id as u32, 8)
                .ok_or("invalid native operation capital")?;
            let state = self.operation_state(states, self.pointer(slot, 0)?)?;
            if state != 0 && state != id as u32 {
                return Err("native operation capital differs from roster");
            }
            Ok(state)
        };
        let lists = || {
            let mut arrays = [Array::default(); 5];
            for (index, offset) in buffers::BUCKET_OFFSETS.into_iter().enumerate() {
                arrays[index] = self.array(root, offset, if index == 4 { 16 } else { 8 })?;
            }
            Ok::<_, &'static str>(arrays)
        };
        let arrays = lists()?;
        let bucket = |index| {
            entries::<8, _>(self, arrays[index], |body| {
                let operation = body.field(0)?;
                let state = if let Some(pointer) =
                    creference_registry::resolve_linux(self, &self.image, operation)?
                {
                    if self.reference(pointer, OPERATION, instance::REFERENCE_TYPE)? != operation {
                        return Err("native buffered operation identity mismatch");
                    }
                    let province = self.pointer(pointer, instance::TARGET_PROVINCE)?;
                    let target = self.field::<u32>(pointer, instance::TARGET_COUNTRY_ID)?;
                    Some(if province != 0 {
                        self.check(
                            province,
                            PROVINCE,
                            "native operation target province mismatch",
                        )?;
                        self.operation_state(states, self.pointer(province, PROVINCE_STATE)?)?
                    } else if target == 0 {
                        0
                    } else {
                        capital(country(target)?)?
                    })
                } else {
                    None
                };
                Ok(AgencyBufferedOperation { operation, state })
            })
        };
        let offers = entries::<16, _>(self, arrays[4], |body| {
            let pointer = body.pointer(0)?;
            let definition = self.operation_definition(pointer)?;
            let target = body.field(8)?;
            let recipient = country(target)?;
            let duration = country(viewing)
                .and_then(|owner| self.offer_duration(owner, recipient, pointer, links))
                .ok();
            Ok(AgencyBufferedOffer {
                definition,
                country: target,
                state: Some(capital(recipient)?),
                duration,
            })
        })?;
        let row = AgencyOperationBuffersRow {
            snapshot: 0,
            completed: bucket(0)?,
            running: bucket(1)?,
            ready: bucket(2)?,
            unready: bucket(3)?,
            offers: Recorded::Value(offers),
        };
        if revision != self.field::<u32>(root, buffers::REVISION)?
            || player != self.field::<u64>(state, LOCAL_PLAYER)?
            || arrays != lists()?
        {
            return Err("native agency operation buffer changed during capture");
        }
        Ok(TableRows::AgencyOperationBuffers(vec![row]))
    }

    fn mission_ideology(&self, group: usize) -> Result<Vec<u8>> {
        if group == 0 {
            return Ok(Vec::new());
        }
        self.check(
            group,
            IDEOLOGY_GROUP,
            "native operative mission ideology mismatch",
        )?;
        self.text(group + cideology_group::TOKEN)
    }

    fn operative_map_warnings(&self) -> Result<HashSet<u64>> {
        let idler = self.pointer(self.site(IDLER)?, 0)?;
        self.check(idler, IN_GAME_IDLER, "native operative map idler mismatch")?;
        let controller = self.pointer(idler, OPERATIVE_CONTROLLER)?;
        if controller == 0 {
            return Ok(HashSet::new());
        }
        let warnings = self.array(controller, WARNING_HANDLES, 8)?;
        let handles = entries::<8, u64>(self, warnings, |body| body.field(0))?;
        if warnings != self.array(controller, WARNING_HANDLES, 8)?
            || controller != self.pointer(idler, OPERATIVE_CONTROLLER)?
        {
            return Err("native operative map warnings changed during capture");
        }
        Ok(handles.into_iter().collect())
    }

    pub(super) fn operative_missions(
        &self,
        agencies: &[Agency],
        links: Array,
        state: usize,
    ) -> Result<TableRows> {
        let states = self.array(state, cgame_state::STATES, 8)?;
        let context = MissionContext {
            state,
            links,
            states,
            countries: self.array(state, cgame_state::COUNTRIES, 8)?,
        };
        let warnings = self.operative_map_warnings().ok();
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        for agency in agencies {
            let active = Array::from_header(agency.body.field(agency::OPERATIVES)?, 8)
                .ok_or("invalid native operative mission roster")?;
            seen.clear();
            for (ordinal, pointer) in self.read_slots(active)?.into_iter().enumerate() {
                let id = self.reference(pointer, OPERATIVE, leader::HANDLE_TYPE)?;
                if id == 0 || !seen.insert(id) {
                    return Err("invalid or duplicate native mission operative");
                }
                let assignment = self.field(pointer, ASSIGNMENT)?;
                let cooldown = assignment == leader::COOLDOWN_ASSIGNMENT;
                let owner_country = self.field(pointer, leader::OWNER_COUNTRY)?;
                country_slot(self, links, owner_country)?;
                let selected = self
                    .field::<u8>(pointer, MAP_SELECTED)
                    .ok()
                    .map(|v| u8::from(v != 0));
                let warning = if selected == Some(1) {
                    Some(0)
                } else {
                    warnings
                        .as_ref()
                        .map(|handles| u8::from(handles.contains(&id)))
                };
                let mut row = OperativeMissionRow {
                    map_selected: Recorded::Value(selected),
                    map_warning: Recorded::Value(warning),
                    roster_country: agency.country.id,
                    id,
                    ordinal: ordinal as u32,
                    owner_country,
                    assignment,
                    cooldown_kind: cooldown
                        .then(|| self.field(pointer, COOLDOWN_KIND))
                        .transpose()?,
                    cooldown_start_hour: cooldown
                        .then(|| self.field(pointer, COOLDOWN_START))
                        .transpose()?,
                    cooldown_end_hour: cooldown
                        .then(|| self.field(pointer, COOLDOWN_END))
                        .transpose()?,
                    portrait: self.text(pointer + leader::PORTRAIT_GFX)?,
                    ..OperativeMissionRow::default()
                };
                if let Some((variant, object)) = self.mission_implementation(pointer)? {
                    row.variant = Some(variant);
                    row.target_country = Some(self.field(object, mission::TARGET_COUNTRY)?);
                    if action::targets_state(variant) {
                        let target = self.pointer(object, mission::TARGET_POINTER)?;
                        if target != 0 {
                            row.target_state = Some(self.operation_state(states, target)? as i32);
                        }
                    }
                    if variant == action::BOOST_IDEOLOGY {
                        row.ideology =
                            self.mission_ideology(self.pointer(object, BOOST_IDEOLOGY)?)?;
                    }
                }
                if self.field::<u8>(pointer, PENDING_PRESENT)? != 0 {
                    let pending = pointer + PENDING;
                    self.check(
                        pending,
                        PENDING_MISSION,
                        "native pending operative mission mismatch",
                    )?;
                    row.pending_variant = Some(self.field(pending, action::PENDING_VARIANT)?);
                    row.pending_country =
                        Some(self.field(pending, action::PENDING_TARGET_COUNTRY)?);
                    let target = self.pointer(pending, action::PENDING_TARGET_STATE)?;
                    if target != 0 {
                        row.pending_state = Some(self.operation_state(states, target)? as i32);
                    }
                    row.pending_ideology =
                        self.mission_ideology(self.pointer(pending, action::PENDING_IDEOLOGY)?)?;
                }
                row.active_effect =
                    Recorded::Value(context.effect(self, pointer, &mut row, false)?);
                row.pending_effect =
                    Recorded::Value(context.effect(self, pointer, &mut row, true)?);
                rows.push(row);
            }
        }
        Ok(TableRows::OperativeMissions(rows))
    }
}
