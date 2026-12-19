use super::super::{
    COUNTRY, MAX_BUILDING_LEVELS, MAX_BUILDING_LEVELS_TYPE, PROVINCE, STATE_BUILDINGS,
    STATE_CATEGORY_POINTER, StateBody, cores, modifiers, supply::logistics,
};
use super::{
    Array, BUILDING, BUILDING_TEMPLATE, Block, Game, OWNER, Result, TEMPLATE, TEMPLATE_ORDINAL,
    buildings, cbuilding, cbuilding_template,
};
use engine_native::{cgame_state, cstate, cstate::infrastructure_map, modifier_accumulator};
use engine_sites::Rva;
use replay_data::rows::StateInfrastructure;

const TEMPLATES: usize = 0x40;
const NULL_TEMPLATE: Rva = Rva(0x435e2e8);
const MAP_DEFINITIONS: usize = 0x280;
const ENABLED: usize = 0x18;
const TECHNOLOGIES: usize = 0x1c4;
const STATE_MAXIMUM: usize = 0x290;
const PROVINCE_MAXIMUM: usize = 0x294;
const SHARES_SLOTS: usize = 0x298;
const GROUP: usize = 0x29c;
const EXCLUSIVE: usize = 0x2a0;
const FORT_WEIGHTS: [usize; 2] = [0x2dc, 0x2e0];
const PRIMARY_QUEUE: usize = 0x10;
const SECONDARY_QUEUE: usize = 0x28;
const MAXIMUM_BONUS: usize = 0x1c8;
const CATEGORY_HAS_OVERRIDES: usize = 0x0c;
const CATEGORY_OVERRIDES: usize = 0x110;
const GAME_RULES: usize = 0x438;
const GAME_RULES_TYPE: Rva = Rva(0x4474958);
const FORT_LIMIT: usize = 0x24;
const TECHNOLOGY_STATUS: usize = 0xf38;
const TECHNOLOGY_TYPE: Rva = Rva(0x43bb6c0);
const TECHNOLOGY_LIMITS: usize = 0x58;
const EXTRA_SLOTS: usize = 0x808;
const SHARED_LIMIT: Rva = Rva(0x45a8b80);
const SHARED_LIMIT_TYPE: Rva = Rva(0x4445f88);
const PROVINCE_BUILDINGS: usize = 0x1b0;
type Template = Block<0x2e4>;
type Instance = Block<{ MAXIMUM_BONUS + 2 }>;

pub(in crate::native::game) struct Definition {
    template: usize,
    ordinal: u32,
    token: u32,
    enabled: bool,
    pub maximum: i32,
}

pub(in crate::native::game) struct Building {
    body: Instance,
    pub level: i16,
    pub healthy: i16,
}

impl Definition {
    pub(in crate::native::game) fn read(
        game: &Game,
        database: usize,
        template: usize,
    ) -> Result<Self> {
        let data = Template::read(game, template)?;
        let ordinal = data.field(TEMPLATE_ORDINAL)?;
        let slot = game
            .array(database, TEMPLATES, 8)?
            .element(ordinal, 8)
            .ok_or("native infrastructure definition outside building database")?;
        if data.pointer(0)? != game.site(BUILDING_TEMPLATE)? || game.pointer(slot, 0)? != template {
            return Err("native infrastructure template mismatch");
        }
        let mut maximum = data.field::<i32>(PROVINCE_MAXIMUM)?;
        if maximum < 1 {
            maximum = data.field(STATE_MAXIMUM)?;
        }
        if maximum < 1 {
            let levels = game.site(MAX_BUILDING_LEVELS)?;
            game.check(
                levels + 8,
                MAX_BUILDING_LEVELS_TYPE,
                "native building limit mismatch",
            )?;
            maximum = game.field(levels, 0)?;
        }
        Ok(Self {
            template,
            ordinal,
            token: data.field(cbuilding_template::TYPE_ID)?,
            enabled: data.0[ENABLED] != 0,
            maximum,
        })
    }

    pub(in crate::native::game) fn building<const N: usize>(
        &self,
        game: &Game,
        state: usize,
        body: &Block<N>,
    ) -> Result<Option<Building>> {
        let array = |offset, stride| {
            Array::from_header(body.field(STATE_BUILDINGS + offset)?, stride)
                .ok_or("invalid native infrastructure building list")
        };
        let indices = array(buildings::BUILDING_INDICES, 4)?;
        if !self.enabled || indices.count == 0 {
            return Ok(None);
        }
        let field = indices
            .element(self.ordinal, 4)
            .ok_or("native infrastructure index missing")?;
        let index = game.field::<i32>(field, 0)?;
        if index == buildings::NO_BUILDING_INDEX {
            return Ok(None);
        }
        let address = array(buildings::BUILDINGS, 8)?
            .element(index as u32, 8)
            .ok_or("native infrastructure missing")?;
        let pointer = game.pointer(address, 0)?;
        if pointer == 0 {
            return Ok(None);
        }
        let body = Instance::read(game, pointer)?;
        if body.pointer(0)? != game.site(BUILDING)?
            || body.pointer(TEMPLATE)? != self.template
            || body.pointer(OWNER)? != state + STATE_BUILDINGS
            || body.field::<u32>(cbuilding::TYPE_ID)? != self.token
        {
            return Err("native infrastructure identity mismatch");
        }
        Ok(Some(Building {
            level: body.field(cbuilding::LEVEL)?,
            healthy: body.field(cbuilding::HEALTHY_LEVEL)?,
            body,
        }))
    }
}

fn queued(game: &Game, building: &Instance) -> Result<(i16, i16)> {
    let queue = |offset| {
        Array::from_header(building.field(offset)?, 8).ok_or("invalid native construction queue")
    };
    infrastructure_map::construction_of(game, [queue(PRIMARY_QUEUE)?, queue(SECONDARY_QUEUE)?])
}

pub(in crate::native::game) struct State<'a> {
    pub session: usize,
    pub pointer: usize,
    pub body: &'a StateBody,
    pub links: &'a [u32],
}

impl State<'_> {
    fn country(&self, game: &Game, offset: usize) -> Result<usize> {
        let tag = self.body.field::<u32>(offset)?;
        let slot = self
            .links
            .get(tag as usize)
            .copied()
            .filter(|&slot| slot != 0)
            .ok_or("native infrastructure country link missing")?;
        let address = game
            .array(self.session, cgame_state::COUNTRIES, 8)?
            .element(slot, 8)
            .ok_or("native infrastructure country outside roster")?;
        let country = game.pointer(address, 0)?;
        game.check(
            country,
            COUNTRY,
            "native infrastructure country type mismatch",
        )?;
        Ok(country)
    }

    fn free_slots(&self, game: &Game, occupied: i32) -> Result<i32> {
        let owner = self.body.field(cstate::OWNER)?;
        let local = logistics::state_accumulator(game, self.pointer, owner, self.links)?;
        let global = self.country(game, cstate::OWNER)? + modifiers::COUNTRY_MODIFIERS;
        let registry = modifiers::Modifiers::read(game)?;
        let modifier = |root, key| -> Result<i64> {
            let operands = registry.registered_operands(game, key)?;
            Ok(operands.effective(modifier_accumulator::lookup_at(game, root, key)?.raw))
        };
        let mut slots = modifier(local, 0xa3)?.wrapping_add(modifier(global, 0xa1)?);
        if slots > 0 {
            let factor = 100_000_i64
                .wrapping_add(modifier(local, 0xa4)?)
                .wrapping_add(modifier(global, 0xa2)?);
            slots = slots.wrapping_mul(factor) / 100_000;
        }
        let limit = game.site(SHARED_LIMIT)?;
        game.check(
            limit + 8,
            SHARED_LIMIT_TYPE,
            "native shared building slot limit mismatch",
        )?;
        let available = ((slots / 100_000) as i32).wrapping_add(self.body.field(EXTRA_SLOTS)?);
        Ok(available
            .max(0)
            .min(game.field(limit, 0)?)
            .wrapping_sub(occupied)
            .max(0))
    }
}

pub(in crate::native::game) struct Map {
    definition: Definition,
    state_maximum: i32,
    group: Option<u32>,
    exclusive: Vec<u32>,
    shares_slots: bool,
    technology: bool,
    fort: bool,
}

impl Map {
    pub(in crate::native::game) fn read(game: &Game, database: usize) -> Result<Self> {
        let slot = game
            .array(database, MAP_DEFINITIONS, 8)?
            .element(0, 8)
            .ok_or("native infrastructure map definition missing")?;
        let pointer = game.pointer(slot, 0)?;
        let definition = Definition::read(game, database, pointer)?;
        let data = Template::read(game, pointer)?;
        if data.field::<i32>(PROVINCE_MAXIMUM)? > 0 {
            return Err("native infrastructure map province-capped definition unsupported");
        }
        let null = game.pointer(game.array(database, TEMPLATES, 8)?.data, 0)?;
        game.check(
            null,
            NULL_TEMPLATE,
            "native null building template mismatch",
        )?;
        let group = data.field::<u32>(GROUP)?;
        let null_token = game.field::<u32>(null, cbuilding_template::TYPE_ID)?;
        Ok(Self {
            definition,
            state_maximum: data.field(STATE_MAXIMUM)?,
            group: (group != null_token).then_some(group),
            exclusive: cores::words(game, game.array(pointer, EXCLUSIVE, 4)?)?,
            shares_slots: data.0[SHARES_SLOTS] != 0,
            technology: data.field::<i32>(TECHNOLOGIES)? != 0,
            fort: data.field::<i32>(FORT_WEIGHTS[0])? > 0
                || data.field::<i32>(FORT_WEIGHTS[1])? > 0,
        })
    }

    fn maximum(&self, game: &Game, state: &State<'_>, bonus: i32) -> Result<i32> {
        if state
            .body
            .field::<i32>(STATE_BUILDINGS + buildings::COUNTRY)?
            > 0
        {
            return Ok(i32::MAX);
        }
        let category = state.body.pointer(STATE_CATEGORY_POINTER)?;
        let mut maximum = self.definition.maximum;
        let cap = if game.field::<u8>(category, CATEGORY_HAS_OVERRIDES)? == 0 {
            maximum
        } else {
            infrastructure_map::category_limit_at(
                game,
                category + CATEGORY_OVERRIDES,
                self.definition.token,
                maximum,
            )?
        };
        maximum = maximum.min(cap.wrapping_add(bonus));
        if self.fort {
            let rules = game.pointer(state.session, GAME_RULES)?;
            game.check(
                rules,
                GAME_RULES_TYPE,
                "native infrastructure game rules mismatch",
            )?;
            let limit = game.field::<i32>(rules, FORT_LIMIT)?;
            if limit >= 0 {
                maximum = limit;
            }
        }
        if self.technology {
            let country = state.country(game, cstate::CONTROLLER)?;
            let status = game.pointer(country, TECHNOLOGY_STATUS)?;
            game.check(
                status,
                TECHNOLOGY_TYPE,
                "native infrastructure technology status mismatch",
            )?;
            let limit = game
                .array(status, TECHNOLOGY_LIMITS, 4)?
                .element(self.definition.ordinal, 4)
                .ok_or("native technology building limit outside roster")?;
            maximum = maximum.min(game.field(limit, 0)?);
        }
        Ok(maximum)
    }

    pub(in crate::native::game) fn value(
        &self,
        game: &Game,
        state: &State<'_>,
        movement: &Definition,
        held: Option<&Building>,
    ) -> Result<StateInfrastructure> {
        let other;
        let building = if self.definition.template == movement.template {
            held
        } else {
            other = self.definition.building(game, state.pointer, state.body)?;
            other.as_ref()
        };
        let (level, bonus, (ordinary, conversion)) = match building {
            Some(value) => (
                value.level,
                i32::from(value.body.field::<i16>(MAXIMUM_BONUS)?),
                queued(game, &value.body)?,
            ),
            None => (0, 0, (0, 0)),
        };
        let aggregate = i32::from(level.wrapping_add(ordinary).wrapping_add(conversion));
        let level = i32::from(level);
        let mut maximum = self.maximum(game, state, bonus)?;
        let mut usage = Usage::default();
        if self.group.is_some() || self.shares_slots || !self.exclusive.is_empty() {
            usage.add(game, self, state.pointer + STATE_BUILDINGS, true)?;
            if self.group.is_some() && self.state_maximum > 0 {
                for province in game.pointers(state.pointer, cores::STATE_PROVINCES)? {
                    game.check(
                        province,
                        PROVINCE,
                        "native grouped building province mismatch",
                    )?;
                    usage.add(game, self, province + PROVINCE_BUILDINGS, false)?;
                }
            }
        }
        if usage.blocked {
            maximum = 0;
        } else {
            if self.state_maximum > 0 {
                let used = if self.group.is_some() {
                    usage.grouped
                } else {
                    level.wrapping_add(i32::from(ordinary))
                };
                let room = self
                    .state_maximum
                    .wrapping_add(bonus)
                    .wrapping_sub(used)
                    .max(0);
                maximum = maximum.min(aggregate.wrapping_add(room));
            }
            if self.shares_slots {
                maximum =
                    maximum.min(aggregate.wrapping_add(state.free_slots(game, usage.occupied)?));
            }
        }
        Ok(StateInfrastructure {
            building_type: self.definition.token,
            level,
            maximum,
        })
    }
}

#[derive(Default)]
struct Usage {
    grouped: i32,
    occupied: i32,
    blocked: bool,
}

impl Usage {
    fn add(&mut self, game: &Game, plan: &Map, status: usize, state: bool) -> Result<()> {
        let active = if state && !plan.exclusive.is_empty() {
            game.pointers(status, buildings::ACTIVE_BUILDINGS)?
        } else {
            Vec::new()
        };
        for pointer in game.pointers(status, buildings::BUILDINGS)? {
            let building = Instance::read(game, pointer)?;
            if building.pointer(0)? != game.site(BUILDING)? || building.pointer(OWNER)? != status {
                return Err("native grouped building identity mismatch");
            }
            let template = building.pointer(TEMPLATE)?;
            game.check(
                template,
                BUILDING_TEMPLATE,
                "native grouped building template mismatch",
            )?;
            let grouped = plan.group == Some(game.field(template, GROUP)?);
            let shared =
                state && plan.shares_slots && game.field::<u8>(template, SHARES_SLOTS)? != 0;
            let exclusive = state
                && plan
                    .exclusive
                    .contains(&building.field(cbuilding::TYPE_ID)?);
            if !grouped && !shared && !exclusive {
                continue;
            }
            let (ordinary, conversion) = queued(game, &building)?;
            let used = i32::from(building.field::<i16>(cbuilding::LEVEL)?)
                .wrapping_add(i32::from(ordinary));
            if grouped {
                self.grouped = self.grouped.wrapping_add(used);
            }
            if shared {
                self.occupied = self.occupied.wrapping_add(used);
            }
            self.blocked |=
                exclusive && (active.contains(&pointer) || ordinary.wrapping_add(conversion) > 0);
        }
        Ok(())
    }
}
