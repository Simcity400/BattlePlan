use super::{Country, Game, Result, STATE, modifiers::COUNTRY_MODIFIERS};
use engine_executable::modifier_keys as keys;
use engine_native::{
    ccountry::{self, COUNTER_MODIFIER_KEYS, counter_entries},
    cgame_state, cship,
};
use engine_native_memory::modifier_cache::Value;
use engine_native_parts::modifier_accumulator;
use replay_data::rows::{
    CountryAttackModifiers, CountryCounterInputRow, CountryMovementModifiers, Recorded, TableRows,
};
use std::collections::HashMap;

impl Game {
    pub(super) fn country_counters(&self, state: usize, countries: &[Country]) -> Result<TableRows> {
        let mut state_ids = HashMap::new();
        for (index, pointer) in self.slots(state, cgame_state::STATES)?.into_iter().enumerate().skip(1) {
            if pointer == 0 {
                continue;
            }
            self.check(pointer, STATE, "native country state type mismatch")?;
            let id = self.field::<u32>(pointer, 0x48)?;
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
            let pride_of_the_fleet = self.field::<u64>(country.pointer, ccountry::PRIDE_OF_THE_FLEET)?;
            if pride_of_the_fleet != 0 && pride_of_the_fleet as u32 != cship::HANDLE_TYPE {
                return Err("native pride of the fleet has an invalid reference type");
            }
            let mut row = CountryCounterInputRow {
                country: country.id,
                pride_of_the_fleet,
                first_division,
                owned_state_count: owned.len() as i32,
                controlled_state_count: controlled.len() as i32,
                owned_states: Recorded::Value(Some(owned)),
                controlled_states: Recorded::Value(Some(controlled)),
                core_states: Recorded::Value(Some(cores)),
                army_leaders: Recorded::NotRecorded,
                navy_leaders: Recorded::NotRecorded,
                sent_expeditionaries: Recorded::NotRecorded,
                mio_policies: Recorded::NotRecorded,
                neighbors: Recorded::NotRecorded,
                co_belligerents: Recorded::NotRecorded,
                zero_war: Recorded::NotRecorded,
                movement: Recorded::NotRecorded,
                zero_subject: Recorded::NotRecorded,
                pride_name: Recorded::NotRecorded,
                forward_visibility: Recorded::NotRecorded,
                attack: Recorded::NotRecorded,
                directed_wars: Recorded::NotRecorded,
                recruitment_modifiers: Recorded::NotRecorded,
                attack_modifiers: Recorded::NotRecorded,
                movement_modifiers: Recorded::NotRecorded,
                combat_width_factor: Recorded::NotRecorded,
                mines_effect_reduction: Recorded::NotRecorded,
                naval_detection: Recorded::NotRecorded,
                air_modifiers: Recorded::NotRecorded,
                air_combat_modifiers_known: Recorded::NotRecorded,
                air_superiority_efficiency: Recorded::NotRecorded,
                air_intercept_efficiency: Recorded::NotRecorded,
                air_cas_efficiency: Recorded::NotRecorded,
                air_nav_efficiency: Recorded::NotRecorded,
                air_attack_factor: Recorded::NotRecorded,
                air_defence_factor: Recorded::NotRecorded,
                air_strategic_bomber_defence_factor: Recorded::NotRecorded,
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
}

fn project_modifiers(row: &mut CountryCounterInputRow, modifiers: [Value; COUNTER_MODIFIER_KEYS.len()]) {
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
    row.recruitment_modifiers = Recorded::Value(Some(counter_entries(&values, &ccountry::RECRUITMENT_MODIFIER_KEYS)));
    row.air_modifiers = Recorded::Value(Some(counter_entries(&values, &ccountry::AIR_MODIFIER_KEYS)));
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
    let [mines, detection] = counter_entries(&values, &[keys::NAVAL_MINES_EFFECT_REDUCTION, keys::NAVAL_DETECTION]);
    row.mines_effect_reduction = Recorded::Value(Some(mines));
    row.naval_detection = Recorded::Value(Some(detection));
}

#[test]
fn recorder_oracle_native_country_modifiers_distinguish_absence_from_zero() {
    let mut row = CountryCounterInputRow::default();
    let modifiers = COUNTER_MODIFIER_KEYS.map(|key| match key {
        keys::AIR_ATTACK_FACTOR => Value { present: true, raw: 0 },
        keys::COMBAT_WIDTH_FACTOR => Value {
            present: true,
            raw: -321,
        },
        keys::NAVAL_DETECTION => Value {
            present: true,
            raw: 123,
        },
        _ => Value {
            present: false,
            raw: 99,
        },
    });
    project_modifiers(&mut row, modifiers);
    assert_eq!(row.air_attack_factor, Recorded::Value(Some(0)));
    assert_eq!(row.air_defence_factor, Recorded::Value(None));
    assert_eq!(row.combat_width_factor, Recorded::Value(Some(-321)));
    assert_eq!(row.naval_detection, Recorded::Value(Some(Some(123))));
    assert_eq!(row.mines_effect_reduction, Recorded::Value(Some(None)));
}
