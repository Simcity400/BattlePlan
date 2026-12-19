use super::{
    Array, Block, Country, Game, OCCUPATION_TABLE, Recorded, Result, Rva, STATE, STATE_ID,
    TableRows, group, scope_country, status_pointer, table,
};
use crate::native::game::{
    COUNTRY,
    diplomacy::{RELATION_STATUS, STATUS_OWNER},
    equipment::entries,
    modifiers::{COUNTRY_MODIFIERS, Modifiers},
    read_blocks,
};
use engine_native::{cgame_state, cmodifier, crelation::status, cstate, modifier_accumulator};
use engine_native_parts::{cdiplomacy_status_layout as diplomacy, modifier_entry};
use engine_occupation::cresistance::{self as resistance, hover, map_icons};
use replay_data::rows::{
    OccupationAddedTarget, OccupationEffect, OccupationEffectExtra, OccupationHover, OccupationMap,
    OccupationModifierSource, StateResistanceRow, printed_tree,
};
use std::collections::HashMap;

const RESISTANCE: Rva = Rva(0x4485bb8);
const DEFINITION: Rva = Rva(0x447d9f8);
const MODIFIER: Rva = Rva(0x447a178);
const ACTIVE: usize = 0x1e8;
const RESISTANCE_DEFINITIONS: usize = 0x1f0;
const COMPLIANCE_DEFINITIONS: usize = 0x208;
const RESISTANCE_MODIFIER: usize = 0x108;
const ADDED_TARGETS: usize = 0x238;
const GAIN_RATIO: usize = 0x2b0;
const EFFECT_CHILD_COUNT: usize = 0x24;
const EFFECT_TOOLTIP_COUNT: usize = 0x70;
type State = Block<{ cstate::RESISTANCE + GAIN_RATIO + 8 }>;

struct World<'a> {
    game: &'a Game,
    links: Array,
    countries: HashMap<u32, Country>,
    modifiers: Modifiers,
    sources: HashMap<(usize, u8), Vec<OccupationModifierSource>>,
}

impl World<'_> {
    fn country(&self, id: u32) -> Result<Country> {
        let address = self
            .links
            .element(id, 4)
            .ok_or("native resistance country link missing")?;
        let slot = self.game.field::<u32>(address, 0)?;
        self.countries
            .get(&slot)
            .copied()
            .ok_or("native occupation country outside roster")
    }

    fn map(
        &self,
        controller: u32,
        object: usize,
        row: &StateResistanceRow,
    ) -> Result<Option<OccupationMap>> {
        if row.country as i32 <= 0 {
            return Ok(None);
        }
        let game = self.game;
        let status = status_pointer(game, self.country(controller)?)?;
        let slot = self.country(row.country)?.canonical_slot;
        let core = table::find(game, status + OCCUPATION_TABLE, slot)?;
        let mut map = OccupationMap::default();
        if row.level == 0 && row.compliance <= 0 {
            map.stored_target = Some(game.field(object, map_icons::STORED_TARGET)?);
        }
        if let Some(entry) = core {
            let country = group(game, status, entry.value)?;
            if self.country(country)?.canonical_slot != slot {
                return Err("native occupation map country key mismatch");
            }
            map.core_country = Some(scope_country(game, entry.value)?);
        }
        for (list, state_offset, core_offset) in [
            (
                &mut map.resistance,
                RESISTANCE_DEFINITIONS,
                map_icons::CORE_RESISTANCE_DEFINITIONS,
            ),
            (
                &mut map.compliance,
                COMPLIANCE_DEFINITIONS,
                map_icons::CORE_COMPLIANCE_DEFINITIONS,
            ),
        ] {
            let mut definitions = game.pointers(object, state_offset)?;
            if let Some(entry) = core {
                definitions.extend(game.pointers(entry.value, core_offset)?);
            }
            for definition in definitions {
                game.check(
                    definition,
                    DEFINITION,
                    "native occupation map modifier type mismatch",
                )?;
                list.push(game.text(definition + map_icons::DEFINITION_NAME)?);
            }
        }
        Ok(Some(map))
    }

    fn effects(&self, object: usize) -> Result<(Vec<OccupationEffect>, OccupationEffectExtra)> {
        let game = self.game;
        game.check(
            object,
            MODIFIER,
            "native occupation effect modifier type mismatch",
        )?;
        let root = object + cmodifier::ACCUMULATOR;
        let count = |offset| {
            u32::try_from(game.field::<i32>(root, offset)?)
                .map_err(|_| "invalid native occupation effect count")
        };
        let extra = OccupationEffectExtra {
            child_sources: count(EFFECT_CHILD_COUNT)?,
            custom_tooltips: count(EFFECT_TOOLTIP_COUNT)?,
        };
        let mut raw = Vec::new();
        modifier_accumulator::entries_at(game, root, &mut |key, value| raw.push((key, value)))?;
        let mut effects = Vec::new();
        for (key, value) in raw {
            let operand = self.modifiers.registered_operands(game, key)?;
            if operand.enabled() {
                effects.push(OccupationEffect {
                    key,
                    value: operand.effective(value),
                });
            }
        }
        Ok((effects, extra))
    }

    fn hover(&self, body: &State, object: usize, occupied: Country) -> Result<OccupationHover> {
        let game = self.game;
        let diplomacy = game.diplomacy(occupied.pointer)?;
        let flow = body.field(cstate::RESISTANCE + hover::FLOW)?;
        let mut flow_from = 0;
        if flow > 0 {
            let from = body.pointer(cstate::RESISTANCE + hover::FLOW_FROM)?;
            if from != 0 {
                game.check(from, STATE, "native resistance flow state type mismatch")?;
                flow_from = game.field(from, STATE_ID)?;
            }
        }
        let targets = Array::from_header(
            body.field(cstate::RESISTANCE + ADDED_TARGETS)?,
            hover::ADDED_TARGET_STRIDE,
        )
        .ok_or("invalid native resistance target list")?;
        let mut added = Vec::new();
        for index in 0..targets.count {
            let target = targets
                .element(index, hover::ADDED_TARGET_STRIDE)
                .ok_or("native resistance target missing")?;
            let row = Block::<{ hover::ADDED_TARGET_STRIDE }>::read(game, target)?;
            added.push(OccupationAddedTarget {
                value: row.field(hover::ADDED_VALUE)?,
                controller: row.field(hover::ADDED_CONTROLLER)?,
                occupied: row.field(hover::ADDED_OCCUPIED)?,
                localisation: row.text(game, target, hover::ADDED_LOCALISATION)?,
            });
        }
        let (resistance_effects, resistance_extra) = self.effects(object + RESISTANCE_MODIFIER)?;
        let (compliance_effects, compliance_extra) =
            self.effects(object + resistance::COMPLIANCE_MODIFIER)?;
        Ok(OccupationHover {
            exile_host: game.field(diplomacy, hover::EXILE_HOST)?,
            legitimacy: game.field(diplomacy, hover::LEGITIMACY)?,
            flow_from,
            flow,
            gain_ratio: body.field(cstate::RESISTANCE + GAIN_RATIO)?,
            added,
            resistance_effects,
            compliance_effects,
            resistance_extra,
            compliance_extra,
        })
    }

    fn relation(&self, controller: Country, occupied: Country) -> Result<usize> {
        let game = self.game;
        let diplomacy = game.diplomacy(controller.pointer)?;
        let relations = game.array(diplomacy, diplomacy::RELATIONS, 8)?;
        let slot = relations
            .element(occupied.canonical_slot, 8)
            .ok_or("native resistance relation outside diplomatic roster")?;
        let relation = game.pointer(slot, 0)?;
        if relation == 0 {
            return Ok(0);
        }
        game.check(
            relation,
            RELATION_STATUS,
            "native resistance relation type mismatch",
        )?;
        let target = self.country(game.field(relation, status::TARGET_COUNTRY)?)?;
        if game.pointer(relation, STATUS_OWNER)? != diplomacy || target.pointer != occupied.pointer
        {
            return Err("native resistance relation ownership mismatch");
        }
        game.check(
            relation + status::MODIFIER,
            MODIFIER,
            "native resistance relation modifier mismatch",
        )?;
        Ok(relation + status::MODIFIER_ACCUMULATOR)
    }

    fn source(&self, root: usize, source: u8) -> Result<Vec<OccupationModifierSource>> {
        let mut values = Vec::new();
        if root != 0 {
            let array = self.game.array(root, 0, modifier_entry::STRIDE)?;
            values =
                entries::<{ modifier_entry::STRIDE }, _>(self.game, array, |entry| Ok(entry.0))?;
            modifier_accumulator::validate_snapshot(values.as_flattened())?;
        }
        let mut sources = Vec::with_capacity(hover::KEYS.len());
        for (section, &(key, occupied_key)) in hover::KEYS.iter().enumerate() {
            let key = if source == 3 { occupied_key } else { key };
            if key == 0 {
                continue;
            }
            let raw = modifier_accumulator::lookup_snapshot(values.as_flattened(), key)?;
            let total = if raw.present {
                self.modifiers
                    .registered_operands(self.game, key)?
                    .effective(raw.raw)
            } else {
                0
            };
            sources.push(OccupationModifierSource {
                section: section as u8,
                source,
                key,
                total: Some(total),
                nodes: Vec::new(),
                failure: Vec::new(),
            });
        }
        let mut demand = sources
            .iter_mut()
            .filter(|row| row.total != Some(0) && row.key != hover::NO_COMPLIANCE_GAIN)
            .peekable();
        if demand.peek().is_none() {
            return Ok(sources);
        }
        let keys = hover::KEYS.map(|(key, occupied)| {
            if source == 3 && occupied != 0 {
                occupied
            } else {
                key
            }
        });
        let batch = self.game.modifier_trees(root, keys);
        for row in demand {
            let tree = match &batch {
                Ok(trees) => printed_tree(&trees[row.section as usize])
                    .map_err(|_| "invalid native resistance modifier breakdown"),
                Err(_) => self
                    .game
                    .modifier_trees(root, [row.key])
                    .and_then(|[tree]| {
                        printed_tree(&tree)
                            .map_err(|_| "invalid native resistance modifier breakdown")
                    }),
            };
            match tree {
                Ok(nodes) => row.nodes = nodes,
                Err(reason) => row.failure = reason.as_bytes().to_vec(),
            }
        }
        Ok(sources)
    }

    fn sources(
        &mut self,
        state: usize,
        controller: u32,
        occupied: Country,
    ) -> Result<Vec<OccupationModifierSource>> {
        let controlling = self.country(controller)?;
        let roots = [
            controlling.pointer + COUNTRY_MODIFIERS,
            self.game.state_modifiers(state, controller, self.links)?,
            self.relation(controlling, occupied)?,
            occupied.pointer + COUNTRY_MODIFIERS,
        ];
        let mut rows = Vec::new();
        for (index, root) in roots.into_iter().enumerate() {
            let key = (root, index as u8);
            if let Some(cached) = self.sources.get(&key) {
                rows.extend_from_slice(cached);
            } else {
                let source = self.source(root, index as u8)?;
                rows.extend_from_slice(&source);
                self.sources.insert(key, source);
            }
        }
        rows.sort_unstable_by_key(|row| (row.section, row.source));
        Ok(rows)
    }
}

pub(super) fn capture(
    game: &Game,
    state: usize,
    states: &[usize],
    countries: &[Country],
    links: Array,
) -> Result<TableRows> {
    let mut world = World {
        game,
        links,
        countries: countries
            .iter()
            .map(|&country| (country.canonical_slot, country))
            .collect(),
        modifiers: Modifiers::read(game)?,
        sources: HashMap::new(),
    };
    let slots = game.array(state, cgame_state::COUNTRIES, 8)?;
    let reserved = game.pointer(
        slots
            .element(0, 8)
            .ok_or("native occupation roster empty")?,
        0,
    )?;
    game.check(
        reserved,
        COUNTRY,
        "native occupation reserved country type mismatch",
    )?;
    world.countries.insert(
        0,
        Country {
            id: 0,
            canonical_slot: 0,
            pointer: reserved,
        },
    );
    let mut rows = Vec::with_capacity(states.len());
    let state_type = game.site(STATE)?;
    let resistance_type = game.site(RESISTANCE)?;
    read_blocks(
        game.pid,
        states.get(1..).unwrap_or_default(),
        |index, state, body: State| {
            let id = index as u32 + 1;
            if body.pointer(0)? != state_type
                || body.field::<u32>(STATE_ID)? != id
                || body.pointer(cstate::RESISTANCE)? != resistance_type
                || body.pointer(cstate::RESISTANCE + resistance::STATE)? != state
            {
                return Err("native resistance state identity mismatch");
            }
            let object = state + cstate::RESISTANCE;
            let controller = body.field(cstate::CONTROLLER)?;
            let mut row = StateResistanceRow {
                state: id,
                country: body.field(cstate::RESISTANCE + resistance::COUNTRY)?,
                level: body.field(cstate::RESISTANCE + resistance::LEVEL)?,
                speed: body.field(cstate::RESISTANCE + resistance::SPEED)?,
                compliance: body.field(cstate::RESISTANCE + resistance::COMPLIANCE)?,
                compliance_speed: body.field(cstate::RESISTANCE + resistance::COMPLIANCE_SPEED)?,
                active: body.field(cstate::RESISTANCE + ACTIVE)?,
                ..Default::default()
            };
            row.map = Recorded::Value(world.map(controller, object, &row)?);
            let (hover, sources) = if row.active != 0 || row.country as i32 > 0 {
                let occupied = world.country(row.country)?;
                (
                    world.hover(&body, object, occupied)?,
                    world.sources(state, controller, occupied)?,
                )
            } else {
                (OccupationHover::default(), Vec::new())
            };
            row.hover = Recorded::Value(Some(hover));
            row.modifier_sources = Recorded::Value(sources);
            rows.push(row);
            Ok(())
        },
    )?;
    if rows.is_empty() {
        return Err("native resistance state roster is empty");
    }
    Ok(TableRows::StateResistance(rows))
}
