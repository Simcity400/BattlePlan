use game_base::equipment::ReworkTarget;

use super::{Database, category_families};

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Sources {
    listed: Vec<usize>,
    counterparts: Vec<usize>,
    variants: Vec<usize>,
}

impl Sources {
    pub(super) fn resolve(db: &Database) -> Vec<Self> {
        let mut types = vec![Self::default(); db.equipment.len()];
        for (at, kind) in db.equipment.iter().enumerate() {
            types[at].listed = kind.can_convert_from.iter().filter_map(|name| db.get(name)).collect();
            let original = if kind.duplicate { kind.family } else { at };
            types[original].counterparts.push(at);
            if let Some(arch) = kind.archetype.filter(|&arch| arch != at) {
                types[arch].variants.push(at);
            }
        }
        types
    }
}

impl Database {
    pub fn reworkable(&self, name: &str, target: ReworkTarget) -> Result<Option<bool>, String> {
        if let Some(why) = &self.lost {
            return Err(format!("Equipment definitions are incomplete: {why}"));
        }
        let at = self.get(name).ok_or_else(|| format!("Equipment type {name} is not in the recording's equipment definitions"))?;
        let mask = category_families()?.naval;
        let naval = |at: usize| {
            let kind = &self.equipment[at];
            self.category(kind) & mask != 0 || kind.archetype.is_some_and(|arch| self.category(&self.equipment[arch]) & mask != 0)
        };
        let eligible = |at: usize| {
            let kind = &self.equipment[at];
            if !kind.is_buildable {
                return Some(false);
            }
            let ship = naval(at);
            let original = if kind.duplicate { kind.family } else { at };
            let counterparts = self.rework[original].counterparts.iter().copied().filter(|&other| other != at);
            if self.rework[at].listed.iter().copied().chain(counterparts).any(|source| !ship || naval(source)) {
                return Some(true);
            }
            match target {
                ReworkTarget::Archetype => None,
                ReworkTarget::Design { parent, shared_ship_root, domestic } => {
                    let derived = if kind.duplicate { Some(true) } else { parent };
                    let compatible = if ship { shared_ship_root } else { domestic };
                    match (derived, compatible) {
                        (Some(false), _) | (_, Some(false)) => Some(false),
                        (Some(true), Some(true)) => Some(true),
                        _ => None,
                    }
                }
            }
        };
        let mut answer = eligible(at);
        if matches!(target, ReworkTarget::Archetype) && answer != Some(true) {
            for &member in &self.rework[at].variants {
                match eligible(member) {
                    Some(true) => return Ok(Some(true)),
                    None => answer = None,
                    Some(false) => {}
                }
            }
        }
        Ok(answer)
    }
}
