use super::{
    Array, COUNTRY_MODIFIERS, Context, Country, Game, HashMap, Land, Province, Result, TableRows,
    ccountry, cgame_state, definition, keys, modifier_accumulator, words,
};
use crate::native::game::modifiers::{FEATURE_FLAGS, Modifiers};
use engine_native::{
    ccountry_intel as intel,
    cnaval_unit_transfer::{
        ComposedInputs, MineTotals, SpeedInputs, mine_fraction, reduction_fraction,
    },
    country_intel_row as lane, modifier_definition,
};
use engine_native_naval::naval_mine_inputs;
use engine_native_parts::{cdiplomacy_status_layout as diplomacy, cstatic_modifier};
use engine_sites::Rva;
use replay_data::rows::{OwnerTransportSpeedRow, Recorded};
use std::collections::BTreeSet;

const BASE_SPEED: (Rva, Rva) = (Rva(0x45b2f68), Rva(0x44659b8));
const STATIC_MODIFIERS: Rva = Rva(0x45b76b0);
const STATIC_MODIFIER: Rva = Rva(0x4479ff8);
const TRANSPORT_MODIFIER: usize = 0xf8;
const MAXIMUM_MINES: (Rva, Rva) = (Rva(0x45b2d58), Rva(0x4465280));
const MINIMUM_INTEL: (Rva, Rva) = (Rva(0x45acc28), Rva(0x4451b00));
const MAXIMUM_INTEL: (Rva, Rva) = (Rva(0x45acc38), Rva(0x4451b38));
const INTEL_REDUCTION: (Rva, Rva) = (Rva(0x45b2dc8), Rva(0x4465408));
const COUNTRY_INTEL: Rva = Rva(0x43a7538);
const INTEL_TABLE: usize = 0xfc0;
const CAPITULATED: usize = 0x318;

struct Enemy {
    mines: Array,
    intel_difference: i64,
}

struct Penalty {
    definition: usize,
    enemies: Vec<Enemy>,
}

pub(super) struct Transport {
    regions: Array,
    modifiers: Modifiers,
    operands: modifier_definition::Operands,
    penalties: HashMap<u32, Result<Option<Penalty>>>,
}

pub(in crate::native::game::land) fn transport_speeds(
    game: &Game,
    state: usize,
    links: Array,
    countries: &[Country],
    owners: &BTreeSet<(u32, u32)>,
) -> Result<Vec<OwnerTransportSpeedRow>> {
    Context::new(game, state, countries, links)?.speeds(owners)
}

impl Transport {
    pub(super) fn new(world: &Context<'_>, modifiers: Modifiers) -> Result<Self> {
        Ok(Self {
            regions: world.game.weather_regions(world.state)?,
            modifiers,
            operands: modifiers.registered_operands(world.game, keys::NAVAL_SPEED_FACTOR)?,
            penalties: HashMap::new(),
        })
    }

    pub(super) fn inputs(
        &mut self,
        world: &Context<'_>,
        owner: u32,
        region: u32,
        speed: i64,
    ) -> Result<SpeedInputs> {
        let game = world.game;
        let country = world.country(owner)?;
        let weather = if region < self.regions.count {
            let accumulator = game.weather_modifiers(self.regions, region)?;
            let value =
                modifier_accumulator::lookup_at(game, accumulator, keys::NAVAL_SPEED_FACTOR)?;
            self.operands.effective(value.raw)
        } else {
            0
        };
        let penalty = self
            .penalties
            .entry(owner)
            .or_insert_with(|| world.penalty(country));
        let composed = match penalty.as_ref().map_err(|&reason| reason)? {
            None => ComposedInputs::Zero,
            Some(penalty) => penalty.composed(game, self.modifiers, country, region)?,
        };
        Ok(SpeedInputs {
            speed,
            weather,
            composed,
        })
    }
}

impl Context<'_> {
    fn naval_intel(&self, source: Country, target: Country) -> Result<i64> {
        let game = self.game;
        let table = |country: Country| {
            let pointer = game.pointer(country.pointer, INTEL_TABLE)?;
            game.check(
                pointer,
                COUNTRY_INTEL,
                "native transport intel type mismatch",
            )?;
            Ok::<_, &'static str>(pointer)
        };
        let owner = game.field::<i32>(table(target)?, intel::OWNER)?;
        if owner <= 0 {
            return Ok(0);
        }
        if self.country(owner as u32)?.pointer != target.pointer {
            return Err("native transport intel target mismatch");
        }
        let lanes = game.array(table(source)?, intel::DATA, lane::STRIDE)?;
        match lanes.element(target.canonical_slot, lane::STRIDE) {
            Some(address) => game.field(address, lane::NAVY),
            None => Ok(0),
        }
    }

    fn penalty(&self, owner: Country) -> Result<Option<Penalty>> {
        let game = self.game;
        if game.field::<u32>(game.site(FEATURE_FLAGS)?, 0)? & (1 << 4) == 0 {
            return Ok(None);
        }
        let definitions = game.pointer(game.site(STATIC_MODIFIERS)?, 0)?;
        let definition = game.pointer(definitions, TRANSPORT_MODIFIER)?;
        if definition == 0 {
            return Ok(None);
        }
        game.check(
            definition,
            STATIC_MODIFIER,
            "native transport modifier type mismatch",
        )?;
        let diplomacy = game.diplomacy(owner.pointer)?;
        let opponents = game.array(diplomacy, diplomacy::ENEMY_COUNTRIES, 4)?;
        let mut countries = vec![owner];
        for raw in words(game, opponents)? {
            let enemy = self.country(raw)?;
            if game.field::<i32>(enemy.pointer, ccountry::FOG_NETWORK_TABLE_COUNT)? > 0
                && game.field::<u8>(game.diplomacy(enemy.pointer)?, CAPITULATED)? == 0
            {
                countries.push(enemy);
            }
        }
        let mut enemies = Vec::new();
        for (enemy, navy) in game
            .navy_roster(self.state, &countries)?
            .into_iter()
            .skip(1)
        {
            let mines = Array::from_header(navy.field(naval_mine_inputs::REGIONAL_MINES)?, 8)
                .ok_or("native transport regional mines invalid")?;
            let intel_difference = self
                .naval_intel(owner, enemy)?
                .wrapping_sub(self.naval_intel(enemy, owner)?);
            enemies.push(Enemy {
                mines,
                intel_difference,
            });
        }
        Ok(Some(Penalty {
            definition,
            enemies,
        }))
    }

    fn speeds(&self, owners: &BTreeSet<(u32, u32)>) -> Result<Vec<OwnerTransportSpeedRow>> {
        let mut rows = Vec::with_capacity(owners.len());
        if owners.is_empty() {
            return Ok(rows);
        }
        let game = self.game;
        let modifiers = Modifiers::read(game)?;
        let speed = game
            .scalar_define(BASE_SPEED.0, BASE_SPEED.1)
            .ok_or("native naval speed registration mismatch")?;
        let mut transport = Transport::new(self, modifiers)?;
        for &(owner, region) in owners {
            let speed = transport
                .inputs(self, owner, region, speed)
                .map(SpeedInputs::evaluate)
                .ok();
            rows.push(OwnerTransportSpeedRow {
                owner,
                region,
                speed,
            });
        }
        Ok(rows)
    }

    pub(super) fn transport(
        &self,
        locations: &HashMap<u32, Province>,
        land: &mut Land,
    ) -> Result<TableRows> {
        let mut requests = BTreeSet::new();
        let mut transfers = Vec::new();
        let regions = self
            .game
            .array(self.state, cgame_state::STRATEGIC_REGIONS, 8)?;
        let mut region_ids = HashMap::new();
        let mut region = |from: &Province| {
            *region_ids.entry(from.region).or_insert_with(|| {
                self.game
                    .mission_region(from.region, regions)?
                    .ok_or("native transfer region absent")
            })
        };
        for (index, (division, movement)) in land.divisions.iter().zip(&land.movement).enumerate() {
            let movement = movement.as_ref().map_err(|&reason| reason)?;
            let naval = movement.naval_transfer != 0;
            if movement.path.is_empty() && !naval {
                continue;
            }
            let mut from = &locations[&division.province];
            if naval {
                transfers.push((index, (division.logical_owner, region(from)?)));
            }
            for (index, &to) in movement.path.iter().enumerate() {
                let to = &locations[&to];
                if (index == 0 || from.id != to.id)
                    && (naval || from.flags & to.flags & definition::LAND_FLAG == 0)
                {
                    requests.insert((division.logical_owner, region(from)?));
                }
                from = to;
            }
        }
        let mut queried = requests.clone();
        queried.extend(transfers.iter().map(|&(_, key)| key));
        let mut rows = self.speeds(&queried)?;
        for (index, key) in transfers {
            let row = rows
                .binary_search_by_key(&key, |row| (row.owner, row.region))
                .map_err(|_| "native division transport result missing")?;
            if let Ok(movement) = &mut land.movement[index] {
                movement.transport_speed = Recorded::Value(rows[row].speed);
            }
        }
        rows.retain(|row| requests.contains(&(row.owner, row.region)));
        Ok(TableRows::DivisionTransportSpeeds(rows))
    }
}

impl Penalty {
    fn composed(
        &self,
        game: &Game,
        modifiers: Modifiers,
        country: Country,
        region: u32,
    ) -> Result<ComposedInputs> {
        let mut totals = MineTotals::default();
        for enemy in &self.enemies {
            let address = enemy
                .mines
                .element(region, 8)
                .ok_or("native transport mine region absent")?;
            totals.add(game.field(address, 0)?, enemy.intel_difference);
        }
        let (total, mean) = totals.total_and_mean()?;
        let define = |(value, registry)| {
            game.scalar_define::<i64>(value, registry)
                .ok_or("native mine penalty registration mismatch")
        };
        let maximum = define(MAXIMUM_MINES)?;
        if mine_fraction(total, maximum)? == 0 {
            return Ok(ComposedInputs::Zero);
        }
        let key = keys::NAVAL_MINES_EFFECT_REDUCTION;
        let value =
            modifier_accumulator::lookup_at(game, country.pointer + COUNTRY_MODIFIERS, key)?;
        let reduction = modifiers
            .registered_operands(game, key)?
            .effective(value.raw);
        let minimum = define(MINIMUM_INTEL)?;
        let (upper, scale) = if mean.wrapping_sub(minimum) > 0 {
            (define(MAXIMUM_INTEL)?, define(INTEL_REDUCTION)?)
        } else {
            (minimum, 0)
        };
        let fraction = reduction_fraction(total, mean, maximum, reduction, minimum, upper, scale)?;
        if fraction <= 0 {
            return Ok(ComposedInputs::Zero);
        }
        let key = keys::NAVAL_SPEED_FACTOR;
        let speed = modifier_accumulator::lookup_at(
            game,
            self.definition + cstatic_modifier::ACCUMULATOR,
            key,
        )?;
        if !speed.present
            || modifiers
                .row(game, key)?
                .1
                .field::<u32>(modifier_definition::CATEGORY_MASK)?
                == 0
        {
            return Ok(ComposedInputs::Zero);
        }
        Ok(ComposedInputs::Modifier {
            raw: speed.raw,
            fraction,
            operands: modifiers.registered_operands(game, key)?,
        })
    }
}
