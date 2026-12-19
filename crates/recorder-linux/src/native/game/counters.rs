use super::{
    Block, COUNTRY_PRODUCTION, Country, Game, Result, STATE,
    cores::words,
    equipment::{POLICY, entries},
    modifiers::COUNTRY_MODIFIERS,
    naval::{
        HOLDER_MANAGER, NAVAL_BASE, NAVY_MANAGER, SHIP, STRATEGIC_NAVY, STRATEGIC_NAVY_MANAGER,
    },
    politics::{COUNTRY_CHARACTERS, COUNTRY_ROSTER},
};
use engine_executable::modifier_keys as keys;
use engine_native::{
    ccountry::{self, COUNTER_MODIFIER_KEYS, counter_entries},
    cgame_state, cproduction_status as production, creference_registry, cship,
    cstrategic_navy_manager, modifier_accumulator,
};
use engine_native_memory::modifier_cache::Value;
use engine_native_parts::cnaval_base_layout as base;
use replay_data::rows::{
    CountryAttackModifiers, CountryCounterInputRow, CountryMovementModifiers, LaunchNavalBase,
    LaunchNavalBases, PacketHour, Recorded, ReservedLaunchSources, Retired, TableRows, Witnessed,
};
use std::collections::HashMap;

const ARMY_LEADERS: usize = 0x70;
const NAVY_LEADERS: usize = 0x88;
const NEIGHBORS: usize = 0x1060;
const STATE_ID: usize = 0x48;
const NAVAL_BASES: usize = 0x18;

impl Game {
    pub(super) fn country_counters(
        &self,
        state: usize,
        countries: &[Country],
    ) -> Result<TableRows> {
        let links = words(self, self.array(state, cgame_state::COUNTRY_LINKS, 4)?)?;
        let mut state_ids = HashMap::new();
        for (index, pointer) in self
            .slots(state, cgame_state::STATES)?
            .into_iter()
            .enumerate()
            .skip(1)
        {
            if pointer == 0 {
                continue;
            }
            self.check(pointer, STATE, "native country state type mismatch")?;
            let id = self.field::<u32>(pointer, STATE_ID)?;
            if id as usize != index || state_ids.insert(pointer, id).is_some() {
                return Err("native country state registry identity mismatch");
            }
        }
        let mut rows = Vec::with_capacity(countries.len());
        for &country in countries {
            let states = |offset| {
                self.pointers(country.pointer, offset)?
                    .into_iter()
                    .map(|pointer| {
                        state_ids
                            .get(&pointer)
                            .copied()
                            .ok_or("native country state outside registry")
                    })
                    .collect::<Result<Vec<_>>>()
            };
            let owned = states(ccountry::OWNED_STATES)?;
            let controlled = states(ccountry::CONTROLLED_STATES)?;
            let cores = states(ccountry::CORE_STATES)?;
            let divisions = self.array(country.pointer, ccountry::DIVISIONS, 8)?;
            let first_division = match divisions.element(0, 8) {
                None => 0,
                Some(slot) => match self.pointer(slot, 0)? {
                    0 => 0,
                    pointer => {
                        let (id, class) = self.unit(pointer)?;
                        if class != 0 {
                            return Err("native first division is not an army");
                        }
                        id
                    }
                },
            };
            let pride_of_the_fleet =
                self.field::<u64>(country.pointer, ccountry::PRIDE_OF_THE_FLEET)?;
            if pride_of_the_fleet != 0 && pride_of_the_fleet as u32 != cship::HANDLE_TYPE {
                return Err("native pride of the fleet has an invalid reference type");
            }
            let relations = self.counter_diplomacy(country, &links).unwrap_or_default();
            let [army_leaders, navy_leaders] = self
                .counter_leaders(country)
                .map(|lists| lists.map(Some))
                .unwrap_or_default();
            let neighbors = self
                .array(country.pointer, NEIGHBORS, 4)
                .and_then(|list| words(self, list));
            let sent = self
                .array(country.pointer, ccountry::SENT_EXPEDITIONARIES, 8)
                .and_then(|list| {
                    entries(self, list, |item: Block<8>| Ok(u64::from_le_bytes(item.0)))
                });
            let mut row = CountryCounterInputRow {
                country: country.id,
                pride_of_the_fleet,
                first_division,
                owned_state_count: owned.len() as i32,
                controlled_state_count: controlled.len() as i32,
                owned_states: Recorded::Value(Some(owned)),
                controlled_states: Recorded::Value(Some(controlled)),
                core_states: Recorded::Value(Some(cores)),
                army_leaders: Recorded::Value(army_leaders),
                navy_leaders: Recorded::Value(navy_leaders),
                sent_expeditionaries: Recorded::Value(sent.ok().map(Into::into)),
                mio_policies: Recorded::Value(self.counter_policies(country).ok()),
                neighbors: Recorded::Value(neighbors.ok()),
                co_belligerents: Recorded::Value(relations.co_belligerents),
                zero_war: Recorded::Value(relations.zero_war),
                movement: Recorded::Value(Retired),
                zero_subject: Recorded::Value(relations.zero_subject),
                pride_name: Recorded::Value(self.pride_name(pride_of_the_fleet).ok().flatten()),
                forward_visibility: Recorded::Value(relations.forward_visibility),
                attack: Recorded::Value(Witnessed(None)),
                directed_wars: Recorded::Value(None),
                recruitment_modifiers: Recorded::Value(None),
                attack_modifiers: Recorded::Value(None),
                movement_modifiers: Recorded::Value(None),
                combat_width_factor: Recorded::Value(None),
                mines_effect_reduction: Recorded::Value(None),
                naval_detection: Recorded::Value(None),
                air_modifiers: Recorded::Value(None),
                air_combat_modifiers_known: Recorded::Value(false),
                air_superiority_efficiency: Recorded::Value(None),
                air_intercept_efficiency: Recorded::Value(None),
                air_cas_efficiency: Recorded::Value(None),
                air_nav_efficiency: Recorded::Value(None),
                air_attack_factor: Recorded::Value(None),
                air_defence_factor: Recorded::Value(None),
                air_strategic_bomber_defence_factor: Recorded::Value(None),
            };
            let mut modifiers = [Value::default(); COUNTER_MODIFIER_KEYS.len()];
            let read = modifier_accumulator::lookup_many_at(
                self,
                country.pointer + COUNTRY_MODIFIERS,
                &COUNTER_MODIFIER_KEYS,
                &mut modifiers,
            );
            if read.is_ok() {
                project_modifiers(&mut row, modifiers);
            }
            rows.push(row);
        }
        Ok(TableRows::CountryCounterInputs(rows))
    }

    fn counter_leaders(&self, country: Country) -> Result<[Vec<u64>; 2]> {
        let characters = self.pointer(country.pointer, COUNTRY_ROSTER)?;
        if characters == 0 {
            return Ok(Default::default());
        }
        self.check(
            characters,
            COUNTRY_CHARACTERS,
            "native country character pool type mismatch",
        )?;
        if self.pointer(characters, ccountry::rosters::OWNER)? != country.pointer {
            return Err("native counter character pool owner mismatch");
        }
        let leaders = |offset| {
            self.pointers(characters, offset)?
                .into_iter()
                .map(|pointer| self.commander_handle(pointer))
                .collect::<Result<Vec<_>>>()
        };
        Ok([leaders(ARMY_LEADERS)?, leaders(NAVY_LEADERS)?])
    }

    fn counter_policies(&self, country: Country) -> Result<Vec<u32>> {
        let source = self.pointer(country.pointer, COUNTRY_PRODUCTION)?;
        if self.pointer(source, production::COUNTRY)? != country.pointer {
            return Err("native counter production owner mismatch");
        }
        self.pointers(source, production::POLICIES)?
            .into_iter()
            .map(|pointer| {
                self.check(
                    pointer,
                    POLICY,
                    "native industrial organisation policy type mismatch",
                )?;
                self.field(pointer, production::POLICY_TOKEN)
            })
            .collect()
    }

    fn pride_name(&self, handle: u64) -> Result<Option<Vec<u8>>> {
        if handle == 0 {
            return Ok(None);
        }
        let Some(ship) = creference_registry::resolve_linux(self, &self.image, handle)? else {
            return Ok(None);
        };
        if self.reference(ship, SHIP, cship::HANDLE_TYPE)? != handle {
            return Err("native fleet pride ship identity mismatch");
        }
        self.cached_ship_name(ship)
    }

    pub(super) fn reserved_launch_sources(
        &self,
        state: usize,
        reserved: usize,
    ) -> ReservedLaunchSources {
        ReservedLaunchSources {
            sample_hour: PacketHour::Host,
            owned_states: self.reserved_owned_states(state, reserved).ok(),
            naval_bases: self
                .reserved_naval_bases(state)
                .unwrap_or(LaunchNavalBases::Unavailable),
        }
    }

    fn reserved_owned_states(&self, state: usize, reserved: usize) -> Result<Vec<u32>> {
        let registry = self.array(state, cgame_state::STATES, 8)?;
        self.pointers(reserved, ccountry::OWNED_STATES)?
            .into_iter()
            .map(|pointer| {
                self.check(pointer, STATE, "native reserved launch state type mismatch")?;
                let id = self.field(pointer, STATE_ID)?;
                let slot = registry
                    .element(id, 8)
                    .ok_or("native reserved launch state outside registry")?;
                if self.pointer(slot, 0)? != pointer {
                    return Err("native reserved launch state identity mismatch");
                }
                Ok(id)
            })
            .collect()
    }

    fn reserved_naval_bases(&self, state: usize) -> Result<LaunchNavalBases> {
        let manager = self.pointer(state, STRATEGIC_NAVY_MANAGER)?;
        self.check(
            manager,
            NAVY_MANAGER,
            "native reserved strategic navy manager mismatch",
        )?;
        let navies = self.array(manager, cstrategic_navy_manager::NAVIES, 8)?;
        let slot = navies
            .element(0, 8)
            .ok_or("native reserved strategic navy slot missing")?;
        let navy = self.pointer(slot, 0)?;
        if navy == 0 {
            return Ok(LaunchNavalBases::NativeNull);
        }
        self.check(
            navy,
            STRATEGIC_NAVY,
            "native reserved strategic navy type mismatch",
        )?;
        if self.pointer(navy, HOLDER_MANAGER)? != manager {
            return Err("native reserved strategic navy owner mismatch");
        }
        let country = self.field(navy, base::HOLDER_COUNTRY)?;
        let mut bases = Vec::new();
        for pointer in self.pointers(navy, NAVAL_BASES)? {
            self.check(
                pointer,
                NAVAL_BASE,
                "native reserved naval base type mismatch",
            )?;
            if self.pointer(pointer, base::HOLDER)? != navy {
                return Err("native reserved naval base holder mismatch");
            }
            bases.push(LaunchNavalBase {
                base_province: self.field(pointer, base::PROVINCE_ID)?,
                country,
            });
        }
        Ok(LaunchNavalBases::Bases(bases))
    }
}

fn project_modifiers(
    row: &mut CountryCounterInputRow,
    modifiers: [Value; COUNTER_MODIFIER_KEYS.len()],
) {
    let values = modifiers.map(|v| v.present.then_some(v.raw));
    let [land_night_attack, land_bunker_effectiveness_factor] =
        counter_entries(&values, &ccountry::ATTACK_MODIFIER_KEYS);
    row.attack_modifiers = Recorded::Value(Some(CountryAttackModifiers {
        land_night_attack,
        land_bunker_effectiveness_factor,
    }));
    let [
        army_speed_factor,
        army_armor_speed_factor,
        attrition,
        winter_attrition_factor,
        heat_attrition_factor,
        out_of_supply_factor,
        combat_width_factor,
        special_forces_out_of_supply_factor,
        army_attack_speed_factor,
        army_retreat_speed_factor,
    ] = counter_entries(&values, &ccountry::MOVEMENT_MODIFIER_KEYS);
    row.combat_width_factor = Recorded::Value(combat_width_factor);
    row.movement_modifiers = Recorded::Value(Some(CountryMovementModifiers {
        army_speed_factor,
        army_armor_speed_factor,
        attrition,
        winter_attrition_factor,
        heat_attrition_factor,
        out_of_supply_factor,
        special_forces_out_of_supply_factor,
        army_attack_speed_factor,
        army_retreat_speed_factor,
    }));
    row.recruitment_modifiers = Recorded::Value(Some(counter_entries(
        &values,
        &ccountry::RECRUITMENT_MODIFIER_KEYS,
    )));
    row.air_modifiers =
        Recorded::Value(Some(counter_entries(&values, &ccountry::AIR_MODIFIER_KEYS)));
    let [superiority, intercept, cas, naval, attack, defence, bomber] =
        counter_entries(&values, &ccountry::AIR_COMBAT_MODIFIER_KEYS);
    row.air_combat_modifiers_known = Recorded::Value(true);
    row.air_superiority_efficiency = Recorded::Value(superiority);
    row.air_intercept_efficiency = Recorded::Value(intercept);
    row.air_cas_efficiency = Recorded::Value(cas);
    row.air_nav_efficiency = Recorded::Value(naval);
    row.air_attack_factor = Recorded::Value(attack);
    row.air_defence_factor = Recorded::Value(defence);
    row.air_strategic_bomber_defence_factor = Recorded::Value(bomber);
    let [mines, detection] = counter_entries(
        &values,
        &[keys::NAVAL_MINES_EFFECT_REDUCTION, keys::NAVAL_DETECTION],
    );
    row.mines_effect_reduction = Recorded::Value(Some(mines));
    row.naval_detection = Recorded::Value(Some(detection));
}
