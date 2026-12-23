use content_reader_key_names::equipment::{Database, Groups};
use content_reader_military::mio_traits::{Bonus, TraitName};
use super::stat_index;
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
            if database.limited_to(groups, &definition.equipment_types, at)? {
                add(&mut traits, equipment_bonuses(&definition.bonuses));
            }
        }
        let mut sum = if traits.is_empty() || open()? { traits } else { Bonuses::new() };
        if let Some(initial) = self.initial
            && database.limited_to(groups, &initial.equipment_types, at)?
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

pub(crate) fn policy_admits(database: &Database, groups: &Groups, organisation_types: &[Vec<u8>], name: &[u8], at: usize) -> Result<bool, String> {
    Ok(database.selected(groups, name, at)?
        || name.eq_ignore_ascii_case(b"same_as_mio") && database.group_admits(&groups.expand(organisation_types)?, at))
}
