use crate::admirals::{self, Official, Roster};
use crate::content::{aimed, gathered};
use content_reader_layers::ResolvedLayers;
use content_reader_military::leader_traits::{self, LeaderTraits};
use content_reader_politics::dynamic_modifiers::{self, Database, Dynamic};
use content_reader_politics::ideas::{self, IdeaContent};
use content_reader_script::modifiers::{EquipmentBonus, Modifiers, TargetedModifier};
use game_naval::factors::Factors;
use game_naval::rivalry::Against;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;

pub struct Held<'a> {
    pub modifiers: Vec<&'a Modifiers>,
    pub equipment: Vec<&'a EquipmentBonus>,
    pub targeted: Vec<&'a TargetedModifier>,
}

pub fn target(held: &TargetedModifier) -> String {
    String::from_utf8_lossy(held.operand.as_deref().unwrap_or_default()).to_ascii_uppercase()
}

pub struct Officials {
    roster: Arc<Roster>,
    traits: LeaderTraits,
}

impl Officials {
    pub fn read(layers: &ResolvedLayers) -> io::Result<Self> {
        let (traits, _) = leader_traits::read(layers)?;
        Ok(Self { roster: admirals::roster(layers)?, traits })
    }

    pub fn iter(&self) -> impl Iterator<Item = &Official> {
        self.roster.officials.values()
    }

    pub fn spirit<'a>(&'a self, ideas: &'a IdeaContent, token: &str) -> Option<Held<'a>> {
        let (own, equipment, targeted, traits) = match ideas.idea(token) {
            Ok(Some(idea)) => (&idea.modifiers, idea.equipment_bonuses.as_slice(), idea.targeted.as_slice(), &idea.traits),
            _ => self.roster.officials.get(&token.to_ascii_lowercase()).map(|held| (&held.role.modifiers, [].as_slice(), [].as_slice(), &held.role.traits))?,
        };
        let traits: Vec<_> = traits.iter().filter_map(|held| self.traits.get(held).ok().flatten()).collect();
        Some(Held {
            modifiers: std::iter::once(own).chain(traits.iter().map(|held| &held.modifiers)).collect(),
            equipment: equipment.iter().chain(traits.iter().flat_map(|held| &held.equipment_bonuses)).collect(),
            targeted: targeted.iter().chain(traits.iter().flat_map(|held| &held.targeted)).filter(|held| aimed(&held.modifiers) != Against::default()).collect(),
        })
    }
}

pub fn aimed_by_variable(layers: &ResolvedLayers) -> io::Result<Arc<BTreeMap<String, BTreeSet<String>>>> {
    layers.retained_recorded_product("naval spirits aimed by a variable", 1, b"", |layers| {
        let (ideas, ..) = ideas::read(layers, &[])?;
        let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for token in ideas.tokens().0 {
            let Ok(Some(idea)) = ideas.idea(token) else { continue };
            let naval = idea.targeted.iter().filter(|held| aimed(&held.modifiers) != Against::default());
            let variables: BTreeSet<String> = naval.map(target).filter(|target| target.contains('.')).collect();
            if !variables.is_empty() {
                found.insert(token.to_ascii_lowercase(), variables);
            }
        }
        Ok(found)
    })
}

pub fn dynamics(layers: &ResolvedLayers) -> io::Result<Arc<Database>> {
    layers.retained_recorded_product("naval dynamic spirits", 1, b"", dynamic_modifiers::read)
}

pub fn naval(held: &Dynamic) -> bool {
    gathered(&held.modifiers) != Factors::default() || held.scoped_modifiers.iter().any(|(name, _)| Factors::named(name).is_some())
}

pub fn recorded(held: &Dynamic, values: &[i64]) -> Option<BTreeMap<String, i64>> {
    if held.scripted.len() == values.len() {
        let mut out = gathered(&held.modifiers);
        for (name, value) in held.scripted.iter().zip(values) {
            if let Some(factor) = Factors::named(name) {
                out[factor] += value;
            }
        }
        return Some(out.iter().map(|(factor, value)| (factor.name().to_owned(), value)).collect());
    }
    (held.scoped_modifiers.len() == values.len()).then(|| valued(held, |at, _| values[at]))
}

pub fn valued(held: &Dynamic, value: impl Fn(usize, &[u8]) -> i64) -> BTreeMap<String, i64> {
    let mut out = gathered(&held.modifiers);
    for (at, (name, expression)) in held.scoped_modifiers.iter().enumerate() {
        if let Some(factor) = Factors::named(name) {
            out[factor] += value(at, expression);
        }
    }
    out.iter().map(|(factor, value)| (factor.name().to_owned(), value)).collect()
}
