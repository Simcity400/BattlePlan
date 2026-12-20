pub(super) mod sources;

use super::super::{
    cores,
    modifiers::{COUNTRY_MODIFIERS, Modifiers},
};
use super::{
    Block, Country, Game, PARTY, RULING_PARTY, Recorded, Result, Snapshot, TableRows, party,
};
use engine_executable::modifier_keys;
use engine_native::{
    ccountry_manpower as manpower, cdiplomacy_status, cgame_state, crelation,
    modifier_definition::Operands,
};
use engine_native_memory::{country_identity::MANPOWER, cpdx_array::Array};
use engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS;
use engine_sites::{FixedToken, Rva};
use replay_data::rows::{CountryStabilityInputRow as Input, SliceReadRow, TableId};

const BASE_STABILITY_WAR_FACTOR: (Rva, Rva) = (Rva(0x45a7cd0), Rva(0x4442c58));
const BASE_STABILITY_PARTY_FACTOR: (Rva, Rva) = (Rva(0x45a7ce0), Rva(0x4442c90));
const MIN_STABILITY: (Rva, Rva) = (Rva(0x45a7f40), Rva(0x44434e0));
const MAX_STABILITY: (Rva, Rva) = (Rva(0x45a7f30), Rva(0x44434a8));
const OFFENSIVE_SUPPORT: (Rva, Rva) = (Rva(0x45a7d30), Rva(0x4442da8));
const DEFENSIVE_SUPPORT: (Rva, Rva) = (Rva(0x45a7d40), Rva(0x4442de0));
const TENSION_IMPACT: (Rva, Rva) = (Rva(0x45a7d50), Rva(0x4442e18));
const MIN_SUPPORT: (Rva, Rva) = (Rva(0x45a7f60), Rva(0x4443550));
const MAX_SUPPORT: (Rva, Rva) = (Rva(0x45a7f50), Rva(0x4443518));
const INTERCEPTION_SCALE: (Rva, Rva) = (Rva(0x45a8210), Rva(0x4443eb8));
const INTERCEPTION_IMPACT: (Rva, Rva) = (Rva(0x45a8220), Rva(0x4443ef0));
const BASE_MAX_COMMAND_POWER: (Rva, Rva) = (Rva(0x45a8290), Rva(0x4444040));
const LANGUAGE: Rva = Rva(0x47f1bb0);

const MANPOWER_TYPE: Rva = Rva(0x44784b8);
const STABILITY: usize = 0x10a8;
pub(in crate::native::game) const WAR_SUPPORT: usize = 0x10b0;
const PENALTIES: usize = 0x1480;
const COASTAL_PROTECTION: usize = 0x15a0;
const MODIFIER_CHILDREN: usize = COUNTRY_MODIFIERS + 0x18;
const AIR_STATISTICS: usize = 0xfa0;
const AIR_STATISTICS_TYPE: Rva = Rva(0x4478410);
const RING: usize = 0x10;
const RING_TYPE: Rva = Rva(0x4478350);
const RING_DATA: usize = 0x08;
const RING_SIZE: usize = 0x20;
const RING_SATURATION: i64 = 0x53e2_d620_fb40;
const INTERCEPTION_COLUMN: usize = 1;
const WAR: Rva = Rva(0x4374498);
const ATTACHE: Rva = Rva(0x43748a8);
const FIRST_COUNTRY: usize = 0x0c;
const SECOND_COUNTRY: usize = 0x10;
const FIRST_WAS_INSTIGATOR: usize = 0x198;

const STABILITY_FACTOR: u32 = 141;
const STABILITY_WEEKLY: u32 = 142;
const PARTY_FACTOR: u32 = 144;
const WAR_FACTOR: u32 = 145;
const SUPPORT_FACTOR: u32 = 149;
const SUPPORT_WEEKLY: u32 = 150;
const OFFENSIVE_FACTOR: u32 = 379;
const DEFENSIVE_FACTOR: u32 = 380;
const TRACKED: [u32; 10] = [
    STABILITY_FACTOR,
    PARTY_FACTOR,
    WAR_FACTOR,
    OFFENSIVE_FACTOR,
    DEFENSIVE_FACTOR,
    SUPPORT_FACTOR,
    STABILITY_WEEKLY,
    SUPPORT_WEEKLY,
    modifier_keys::MAX_COMMAND_POWER,
    modifier_keys::MAX_COMMAND_POWER_MULT,
];
const SORTED_TOTALS: [u32; 8] = [
    STABILITY_FACTOR,
    STABILITY_WEEKLY,
    PARTY_FACTOR,
    WAR_FACTOR,
    SUPPORT_FACTOR,
    SUPPORT_WEEKLY,
    OFFENSIVE_FACTOR,
    DEFENSIVE_FACTOR,
];

struct Context {
    inputs: Input,
    operands: [Operands; 8],
    links: Vec<u32>,
    slots: Array,
}

#[derive(Default)]
struct Wars {
    active: bool,
    offensive: bool,
    defensive: bool,
    attache: bool,
    has_enemies: bool,
}

struct CountrySources {
    country: Country,
    status: usize,
    party: usize,
    wars: Wars,
    children: Vec<usize>,
}

impl Game {
    pub(super) fn stability(
        &self,
        state: usize,
        countries: &[Country],
        hour: i32,
        snapshot: &mut Snapshot,
    ) {
        let dynamic = self.country_dynamic_modifiers(countries);
        let inputs = self.stability_inputs(state, countries, snapshot);
        let (inputs, lines) = match inputs {
            Ok((rows, sources)) => {
                let lines = dynamic
                    .as_ref()
                    .map_err(|&reason| reason)
                    .and_then(|modifiers| self.stability_lines(&sources, modifiers));
                (Ok(TableRows::CountryStabilityInputs(rows)), lines)
            }
            Err(reason) => (Err(reason), Err(reason)),
        };
        for (table, result) in [
            (TableId::CountryStabilityInputs, inputs),
            (TableId::CountryStabilityLines, lines),
        ] {
            if result.is_ok() {
                snapshot
                    .reads
                    .extend(countries.iter().map(|country| SliceReadRow {
                        table: table.index() as u32,
                        owner: country.id,
                        sample_hour: hour,
                    }));
            }
            snapshot.record(table, result);
        }
        snapshot.record(
            TableId::DynamicModifiers,
            dynamic.map(|data| TableRows::DynamicModifiers(data.rows)),
        );
    }

    fn stability_inputs(
        &self,
        state: usize,
        countries: &[Country],
        snapshot: &Snapshot,
    ) -> Result<(Vec<Input>, Vec<CountrySources>)> {
        let context = Context::read(self, state, snapshot)?;
        let mut inputs = Vec::with_capacity(countries.len());
        let mut sources = Vec::with_capacity(countries.len());
        for &country in countries {
            let pointer = country.pointer;
            let diplomacy = self.diplomacy(pointer)?;
            let wars = context.wars(self, country, diplomacy)?;
            self.check(
                pointer + MANPOWER,
                MANPOWER_TYPE,
                "native country manpower type mismatch",
            )?;
            if self.field::<u32>(pointer + MANPOWER, manpower::COUNTRY)? != country.id {
                return Err("native manpower belongs to another country");
            }
            let manpower = manpower::read_authenticated(self, pointer, diplomacy);
            let status = self.political_status(pointer)?;
            let ruling = self.pointer(status, RULING_PARTY)?;
            self.check(ruling, PARTY, "native ruling party type mismatch")?;
            let [
                stability,
                weekly,
                party,
                war,
                support,
                support_weekly,
                offensive,
                defensive,
            ] = self.country_modifiers(pointer, SORTED_TOTALS, context.operands)?;
            let penalties = Block::<40>(self.field(pointer, PENALTIES)?);
            let children = self.pointers(pointer, MODIFIER_CHILDREN)?;
            inputs.push(Input {
                country: country.id,
                recruitment_ratio: Recorded::Value(manpower.ratio),
                exile_host: Recorded::Value(manpower.host),
                exile_legitimacy: Recorded::Value(manpower.legitimacy),
                exile_leaders: Recorded::Value(manpower.leaders),
                exile_manpower: Recorded::Value(manpower.exile_pool),
                exile_manpower_cap: Recorded::Value(manpower.exile_cap),
                stability_raw: self.field(pointer, STABILITY)?,
                war_support_raw: self.field(pointer, WAR_SUPPORT)?,
                at_war: u8::from(wars.active),
                offensive_war: u8::from(wars.offensive),
                defensive_war: u8::from(wars.defensive),
                ruling_party_popularity_raw: self.field(ruling, party::POPULARITY)?,
                propaganda_stability_q15: penalties.field(0)?,
                coastal_protection_stability_raw: self.field(pointer, COASTAL_PROTECTION)?,
                bombing_war_support_q15: penalties.field(8)?,
                heroes_war_support_q15: penalties.field(16)?,
                convoys_war_support_q15: penalties.field(24)?,
                propaganda_war_support_q15: penalties.field(32)?,
                interception_sum_raw: self.interception_sum(pointer)?,
                stability_factor: Some(stability),
                party_popularity_stability_factor: Some(party),
                war_stability_factor: Some(war),
                offensive_war_stability_factor: Some(offensive),
                defensive_war_stability_factor: Some(defensive),
                war_support_factor: Some(support),
                stability_weekly: Some(weekly),
                war_support_weekly: Some(support_weekly),
                children: children.len() as u32,
                ..context.inputs.clone()
            });
            sources.push(CountrySources {
                country,
                status,
                party: ruling,
                wars,
                children,
            });
        }
        Ok((inputs, sources))
    }

    fn interception_sum(&self, country: usize) -> Result<i64> {
        let stats = self.pointer(country, AIR_STATISTICS)?;
        self.check(
            stats,
            AIR_STATISTICS_TYPE,
            "native air statistics type mismatch",
        )?;
        let ring = self.pointer(stats, RING)?;
        self.check(ring, RING_TYPE, "native interception ring type mismatch")?;
        let header = Block::<{ RING_SIZE + 9 }>::read(self, ring)?;
        let size = header.field::<i32>(RING_SIZE)?;
        let head = header.field::<i32>(RING_SIZE + 4)?;
        let wrapped = header.0[RING_SIZE + 8] != 0;
        let count = if wrapped { size } else { head.min(size) };
        if count <= 0 {
            return Ok(0);
        }
        let data = header.pointer(RING_DATA)?;
        let mut sum = 0_i64;
        for index in 0..count {
            let slot = if wrapped {
                head.wrapping_add(index) % size
            } else {
                index
            };
            let slot = usize::try_from(slot).map_err(|_| "negative native interception slot")?;
            let row = self.pointer(data, slot * 8)?;
            let values = self.pointer(row, 0)?;
            let value = self.field::<i64>(values, INTERCEPTION_COLUMN * 8)?;
            sum = sum
                .wrapping_add(value)
                .clamp(-RING_SATURATION, RING_SATURATION);
        }
        Ok(sum)
    }
}

impl Context {
    fn read(game: &Game, state: usize, snapshot: &Snapshot) -> Result<Self> {
        let world_tension_raw = snapshot
            .tables
            .iter()
            .find_map(|table| match table {
                TableRows::WorldTension(rows) => rows.first().map(|row| row.total_raw),
                _ => None,
            })
            .ok_or("native world tension unavailable for stability")?;
        let language = match game.pointer(game.site(LANGUAGE)?, 0)? {
            0 => Vec::new(),
            object => match game.pointer(object, 0)? {
                0 => Vec::new(),
                pointer => game.text(pointer)?,
            },
        };
        let define = |(value, vtable)| {
            let pointer = game.site(value)?;
            game.check(pointer + 8, vtable, "native stability define type mismatch")?;
            game.field::<i64>(pointer, 0)
        };
        let registry = Modifiers::read(game)?;
        let operands = [
            registry.operands(game, STABILITY_FACTOR, b"MODIFIER_STABILITY_FACTOR")?,
            registry.operands(game, STABILITY_WEEKLY, b"MODIFIER_STABILITY_WEEKLY")?,
            registry.operands(game, PARTY_FACTOR, b"MODIFIER_STABILITY_POPULARITY_FACTOR")?,
            registry.operands(game, WAR_FACTOR, b"MODIFIER_STABILITY_WAR_FACTOR")?,
            registry.operands(game, SUPPORT_FACTOR, b"MODIFIER_WAR_SUPPORT_FACTOR")?,
            registry.operands(game, SUPPORT_WEEKLY, b"MODIFIER_WAR_SUPPORT_WEEKLY")?,
            registry.operands(
                game,
                OFFENSIVE_FACTOR,
                b"MODIFIER_STABILITY_OFFENSIVE_WAR_FACTOR",
            )?,
            registry.operands(
                game,
                DEFENSIVE_FACTOR,
                b"MODIFIER_STABILITY_DEFENSIVE_WAR_FACTOR",
            )?,
        ];
        registry.operands(
            game,
            modifier_keys::MAX_COMMAND_POWER,
            b"MODIFIER_MAX_COMMAND_POWER",
        )?;
        registry.operands(
            game,
            modifier_keys::MAX_COMMAND_POWER_MULT,
            b"MODIFIER_MAX_COMMAND_POWER_MULT",
        )?;
        Ok(Self {
            inputs: Input {
                world_tension_raw,
                base_stability_war_factor: define(BASE_STABILITY_WAR_FACTOR)?,
                base_stability_party_popularity_factor: define(BASE_STABILITY_PARTY_FACTOR)?,
                min_stability: define(MIN_STABILITY)?,
                max_stability: define(MAX_STABILITY)?,
                war_support_offensive_war: define(OFFENSIVE_SUPPORT)?,
                war_support_defensive_war: define(DEFENSIVE_SUPPORT)?,
                war_support_tension_impact: define(TENSION_IMPACT)?,
                min_war_support: define(MIN_SUPPORT)?,
                max_war_support: define(MAX_SUPPORT)?,
                interception_war_support_scale_q15: define(INTERCEPTION_SCALE)?,
                interception_bombing_war_support_impact: define(INTERCEPTION_IMPACT)?,
                base_max_command_power: define(BASE_MAX_COMMAND_POWER)?,
                keys: TRACKED.to_vec(),
                language,
                ..Default::default()
            },
            operands,
            links: cores::words(game, game.array(state, cgame_state::COUNTRY_LINKS, 4)?)?,
            slots: game.array(state, cgame_state::COUNTRIES, 8)?,
        })
    }

    fn wars(&self, game: &Game, country: Country, diplomacy: usize) -> Result<Wars> {
        let slot = |raw: u32| {
            self.links
                .get(raw as usize)
                .copied()
                .ok_or("unknown native war country")
        };
        let mut wars = Wars::default();
        let war = engine_sites::proven(FixedToken::WarRelation)?;
        let attache = engine_sites::proven(FixedToken::AttacheRelation)?;
        for relation in game.pointers(diplomacy, OWNED_RELATIONS)? {
            let header = Block::<{ SECOND_COUNTRY + 4 }>::read(game, relation)?;
            let kind = header.field::<u32>(crelation::TYPE_ID)?;
            if kind == attache {
                if header.pointer(0)? == game.site(ATTACHE)? {
                    wars.attache |= slot(header.field(FIRST_COUNTRY)?)? == country.canonical_slot;
                }
                continue;
            }
            if kind != war {
                continue;
            }
            if header.pointer(0)? != game.site(WAR)? {
                return Err("native stability war relation type mismatch");
            }
            let first = slot(header.field(FIRST_COUNTRY)?)?;
            let second = slot(header.field(SECOND_COUNTRY)?)?;
            let instigator = game.field::<u8>(relation, FIRST_WAS_INSTIGATOR)? != 0;
            let (attacker, defender) = if instigator {
                (first, second)
            } else {
                (second, first)
            };
            wars.offensive |= attacker == country.canonical_slot;
            wars.defensive |= defender == country.canonical_slot;
            wars.has_enemies = true;
            if !wars.active {
                let entry = self
                    .slots
                    .element(second, 8)
                    .ok_or("native war endpoint outside roster")?;
                let other = game.diplomacy(game.pointer(entry, 0)?)?;
                wars.active = game.field::<i32>(other, manpower::HOST)? <= 0;
            }
        }
        wars.has_enemies |=
            game.field::<i32>(diplomacy, cdiplomacy_status::ENEMY_COUNTRY_COUNT)? != 0;
        Ok(wars)
    }
}
