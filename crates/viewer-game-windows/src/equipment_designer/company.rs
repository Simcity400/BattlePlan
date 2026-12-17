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
                add(&mut traits, equipment_bonuses(&definition.bonuses));
            }
        }
        let mut sum = if traits.is_empty() || open()? { traits } else { Bonuses::new() };
        if let Some(initial) = self.initial
            && trait_admits(database, groups, initial, at)?
        {
            add(&mut sum, equipment_bonuses(&initial.bonuses));
        }
        for (name, bonuses) in self.policy {
            if policy_admits(database, groups, self.equipment_types, name, at)? {
                add(&mut sum, equipment_bonuses(bonuses));
            }
        }
        Ok(sum)
    }
}

fn equipment_bonuses(bonuses: &[Bonus]) -> impl Iterator<Item = &Bonus> {
    bonuses.iter().filter(|bonus| stat_index(bonus.name.as_bytes()).is_some())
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
