use content_reader_key_names::equipment::{Database, Groups};
use content_reader_military::mio_traits::{Bonus, TraitName};
use content_reader_script::equipment_stats::{category_mask, stat_index};
use std::collections::BTreeMap;

pub type Bonuses = BTreeMap<String, i64>;

pub struct Company<'a> {
    pub equipment_types: &'a [Vec<u8>],
    pub initial: Option<&'a TraitName>,
    pub unlocked: Vec<&'a TraitName>,
    pub policy: &'a [(Vec<u8>, Vec<Bonus>)],
}

impl Company<'_> {
    pub fn bonuses(
        &self,
        database: &Database,
        groups: &Groups,
        at: usize,
        open: impl FnOnce() -> Result<bool, String>,
    ) -> Result<Bonuses, String> {
        let mut traits = Bonuses::new();
        for definition in &self.unlocked {
            if trait_admits(database, groups, definition, at)? {
                add(&mut traits, equipment_bonuses(definition));
            }
        }
        let mut sum = if traits.is_empty() || open()? { traits } else { Bonuses::new() };
        if let Some(initial) = self.initial
            && trait_admits(database, groups, initial, at)?
        {
            add(&mut sum, equipment_bonuses(initial));
        }
        for (name, bonuses) in self.policy {
            if policy_admits(database, groups, self.equipment_types, name, at)? {
                add(&mut sum, bonuses);
            }
        }
        Ok(sum)
    }
}

fn equipment_bonuses(definition: &TraitName) -> impl Iterator<Item = &Bonus> {
    definition.bonuses.iter().filter(|bonus| stat_index(bonus.name.as_bytes()).is_some())
}

fn add<'b>(sum: &mut Bonuses, bonuses: impl IntoIterator<Item = &'b Bonus>) {
    for bonus in bonuses {
        let value = sum.entry(bonus.name.to_ascii_lowercase()).or_insert(0);
        *value = value.wrapping_add(bonus.value);
    }
}

fn trait_admits(database: &Database, groups: &Groups, definition: &TraitName, at: usize) -> Result<bool, String> {
    if definition.equipment_types.is_empty() {
        return Ok(true);
    }
    Ok(database.group_admits(&groups.expand(definition.equipment_types.as_slice())?, at))
}

pub fn policy_admits(database: &Database, groups: &Groups, organisation_types: &[Vec<u8>], name: &[u8], at: usize) -> Result<bool, String> {
    let equipment = &database.equipment[at];
    let archetype = equipment.archetype;
    if let Some(named) = database.get(name)
        && (named == at || Some(named) == archetype || archetype.map(|archetype| database.equipment[archetype].family) == Some(named))
    {
        return Ok(true);
    }
    if let Some(mask) = category_mask(name).filter(|&mask| mask != 0)
        && database.category(equipment) & mask == mask
    {
        return Ok(true);
    }
    if groups.group(name)?.is_some() && database.group_admits(&groups.expand(&[name])?, at) {
        return Ok(true);
    }
    Ok(name.eq_ignore_ascii_case(b"same_as_mio") && database.group_admits(&groups.expand(organisation_types)?, at))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bonus(name: &str, value: i64) -> Bonus {
        Bonus { name: name.to_owned(), value }
    }

    fn definition(types: &[&str], bonuses: &[(&str, i64)]) -> TraitName {
        let mut definition = TraitName::default();
        definition.equipment_types = types.iter().map(|name| name.as_bytes().to_vec()).collect();
        definition.bonuses = bonuses.iter().map(|&(name, value)| bonus(name, value)).collect();
        definition
    }

    fn content() -> (Database, Groups) {
        content_reader_key_names::equipment::fixture::load(&[
            (
                "common/units/equipment/e.txt",
                "equipments = {
                    light_tank_chassis = { is_archetype = yes type = armor }
                    light_tank_chassis_1 = { archetype = light_tank_chassis }
                    small_plane_airframe = { is_archetype = yes type = fighter }
                    small_plane_airframe_1 = { archetype = small_plane_airframe }
                }",
            ),
            ("common/equipment_groups/g.txt", "tank_group = { equipment_type = { light_tank_chassis } }"),
        ])
    }

    fn bonuses(entries: &[(&str, i64)]) -> Bonuses {
        entries.iter().map(|&(name, value)| (name.to_owned(), value)).collect()
    }

    #[test]
    fn a_companys_bonus_for_a_type_sums_its_matching_traits_while_open_its_initial_trait_and_its_policy() {
        let (database, groups) = content();
        let tank = database.get("light_tank_chassis_1").unwrap();
        let armour = definition(&["tank_group"], &[("reliability", 5_000), ("production_cost_factor", -10_000)]);
        let planes = definition(&["small_plane_airframe"], &[("air_agility", 2_000)]);
        let any = definition(&[], &[("reliability", 1_000)]);
        let initial = definition(&[], &[("soft_attack", 3_000)]);
        let policy = vec![
            (b"same_as_mio".to_vec(), vec![bonus("reliability", 500), bonus("production_cost_factor", -2_000)]),
            (b"small_plane_airframe".to_vec(), vec![bonus("air_range", 9)]),
        ];
        let types = vec![b"light_tank_chassis".to_vec()];
        let company = Company { equipment_types: &types, initial: Some(&initial), unlocked: vec![&armour, &planes, &any], policy: &policy };
        assert_eq!(
            company.bonuses(&database, &groups, tank, || Ok(true)),
            Ok(bonuses(&[("reliability", 6_500), ("soft_attack", 3_000), ("production_cost_factor", -2_000)])),
            "matching traits add their equipment bonuses, a policy every bonus of each block naming the type"
        );
        assert_eq!(
            company.bonuses(&database, &groups, tank, || Ok(false)),
            Ok(bonuses(&[("reliability", 500), ("soft_attack", 3_000), ("production_cost_factor", -2_000)])),
            "a company that is not visible or not available gives no trait's bonus, but its initial trait and policy still apply"
        );
        assert!(company.bonuses(&database, &groups, tank, || Err("a trigger".to_owned())).is_err(), "an undecided trigger is named");
        let quiet = Company { equipment_types: &types, initial: None, unlocked: vec![&planes], policy: &[] };
        assert_eq!(
            quiet.bonuses(&database, &groups, tank, || Err("never read".to_owned())),
            Ok(Bonuses::new()),
            "the triggers are read only when an unlocked trait would add to the bonus"
        );
    }

    #[test]
    fn a_policy_block_names_the_type_its_archetype_a_category_a_group_or_the_companys_own_types() {
        let (database, groups) = content();
        let tank = database.get("light_tank_chassis_1").unwrap();
        let types = vec![b"tank_group".to_vec()];
        for name in ["light_tank_chassis_1", "light_tank_chassis", "armor", "tank_group", "same_as_mio", "SAME_AS_MIO"] {
            assert_eq!(policy_admits(&database, &groups, &types, name.as_bytes(), tank), Ok(true), "{name}");
        }
        for name in ["small_plane_airframe", "fighter", "unknown"] {
            assert_eq!(policy_admits(&database, &groups, &types, name.as_bytes(), tank), Ok(false), "{name}");
        }
        assert_eq!(policy_admits(&database, &groups, &[], b"same_as_mio", tank), Ok(false), "a company with no equipment types matches nothing as itself");
    }
}
