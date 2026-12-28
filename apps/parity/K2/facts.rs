use crate::{Case, Draws};
use collector_certificates::slicing::FAMILIES;
use collector_combat::combat_details::parity::{experience_ratio, skill_progress};
use collector_hook_failures::Family;
use collector_new_divisions::new_divisions::Counters;
use collector_unit_inputs::{supply_inputs, unit_combat_references};
use engine_native::{cunit::MapCombatReference, cunit_supply_inputs::{Demand, Inputs, Origin}};
use engine_native_naval::naval_commander_inputs::SkillDefinition;
use replay_data::rows::TableId;
use std::{error::Error, fmt::Write as _};

pub fn run(game: &str, seeds: u64, case_path: &str, out: &str) -> Result<(), Box<dyn Error>> {
    crate::install(game)?;
    let (mut case, mut text) = (Case::default(), String::new());
    for family in Family::ALL {
        let lost: Vec<String> = TableId::ALL.iter().filter(|table| family.tables().contains(table) && !family.preserves_capture(**table) && family != Family::Templates).map(|table| format!("{table:?}")).collect();
        writeln!(text, "family {} {}", family.name(), lost.join(" "))?;
    }
    for family in &FAMILIES { writeln!(text, "sliced {} {:?} {}", family.name, family.owner, family.tables.iter().map(|table| format!("{table:?}")).collect::<Vec<_>>().join(" "))?; }
    case.word(seeds as u32);
    let mut draws = Draws(99);
    let large = |draws: &mut Draws| match draws.below(12) { 0 => i64::MAX, 1 => i64::MIN, 2 => i64::MIN + 1, 3 => 0, 4 => draws.next() as i64, 5 => -(draws.next() as i64), 6 => 499, 7 => -500, _ => draws.below(4_000_000) as i64 - 1_000_000 };
    for _ in 0..seeds {
        let numbers: [i64; 8] = std::array::from_fn(|_| large(&mut draws));
        let counts: [i32; 3] = std::array::from_fn(|_| draws.below(9) as i32 - 2);
        numbers.iter().for_each(|&number| case.long(number as u64));
        counts.iter().for_each(|&count| case.word(count as u32));
        let origins: Option<Vec<Origin>> = (!draws.one_in(5)).then(|| (0..draws.below(4)).map(|_| Origin { province: draws.below(900) as i32 - 100, requested: large(&mut draws), received: large(&mut draws) }).collect());
        case.word(origins.as_ref().map_or(99, |origins| origins.len() as u32));
        for origin in origins.iter().flatten() { case.word(origin.province as u32); case.long(origin.requested as u64); case.long(origin.received as u64); }
        let inputs = Inputs { asked: numbers[0], received: numbers[1], from_state: numbers[2], air_drops: numbers[3], disruption: numbers[4], division_demand: Demand { count: counts[0], value: numbers[5] }, airplane_demand: Demand { count: counts[1], value: numbers[6] }, ship_demand: Demand { count: counts[2], value: numbers[7] }, ..Default::default() };
        let told = supply_inputs::project(Some(inputs), origins.as_deref()).unwrap();
        write!(text, "supply {} {} {} {} {}", told.asked, told.received, told.from_state, told.air_drops, told.disruption)?;
        for one in [&told.division_demand, &told.airplane_demand, &told.ship_demand] { write!(text, " {}x{}", one.count, one.value)?; }
        writeln!(text, " {}", told.origins.map_or("-".into(), |origins| origins.iter().map(|one| format!("{}:{}:{}", one.province, one.requested, one.received)).collect::<Vec<_>>().join(",")))?;

        let battles: Option<Vec<MapCombatReference>> = (!draws.one_in(8)).then(|| (0..draws.below(4)).map(|_| MapCombatReference { combat: draws.below(9), kind: draws.below(6) as u8 / 2 + u8::from(draws.one_in(12)) }).collect());
        let count = battles.as_ref().map_or(0, Vec::len) as u32 + u32::from(draws.one_in(9));
        case.word(battles.as_ref().map_or(99, |battles| battles.len() as u32));
        for one in battles.iter().flatten() { case.long(one.combat); case.word(one.kind.into()); }
        case.word(count);
        let told = unit_combat_references::project(Some(1), battles.as_deref(), count);
        writeln!(text, "battles {}", told.map_or("-".into(), |told| told.entries.iter().map(|one| format!("{}:{}", one.combat, one.kind)).collect::<Vec<_>>().join(",")))?;

        let (unit, registry, number) = (draws.below(6) as u32, draws.below(6) as u32, draws.below(8));
        let handle = number << 32 | if draws.one_in(2) { u64::from(engine_native::cship::HANDLE_TYPE) } else { draws.below(60) };
        for word in [u64::from(unit), u64::from(registry), handle] { case.long(word); }
        let (experience, required) = (large(&mut draws), [0, 1, 5, -3, 700, i32::MAX, i32::MIN][draws.below(7) as usize]);
        case.long(experience as u64);
        case.word(required as u32);
        let skill = match draws.below(3) { 0 => None, one => Some(SkillDefinition { present: 1, valid: u8::from(one == 1), required_experience: required, ..Default::default() }) };
        let refused = draws.one_in(3);
        case.word(skill.map_or(0, |skill| 1 + u32::from(skill.valid)));
        case.word(u32::from(refused));
        writeln!(text, "new {} ratio {} skill {}", Counters { unit, registry }.minted_after(handle), experience_ratio(experience, required), skill_progress(experience, skill, refused))?;
    }
    std::fs::write(case_path, case.0)?;
    std::fs::write(out, text)?;
    Ok(())
}
