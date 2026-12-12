use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::{Definitions, ReworkTarget};
use dataset::fold::{self, In};
use dataset::keyed::NameKey;
use replay_data::rows::{EquipmentDomain, Recorded, TableId, VariantDesignState};

use crate::organisations::spell_token;

#[derive(PartialEq, Eq)]
struct Design {
    archetype: u32,
    equipment: u32,
    naval: Option<bool>,
    domestic: Option<bool>,
    parent: Option<Option<u64>>,
}

fn code(value: Option<bool>) -> NameKey {
    NameKey::Code(match value {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    })
}

fn value(key: &NameKey) -> Option<bool> {
    match key.code() {
        Some(1) => Some(false),
        Some(2) => Some(true),
        _ => None,
    }
}

#[derive(Default)]
pub(crate) struct Targets {
    designs: HashMap<u64, Design>,
    types: HashMap<String, NameKey>,
    used_tokens: HashSet<u32>,
    ready: bool,
}

impl Targets {
    fn read_design(definitions: &In<'_>, slot: u32, cols: [usize; 5]) -> Design {
        let [arch, ty, flags, origin, state] = cols;
        let number = |field| definitions.number(field, slot);
        let parent = match definitions.opaque::<Recorded<VariantDesignState>>(state, slot) {
            Some(Ok(Recorded::Value(design))) => Some(design.parent),
            _ => None,
        };
        Design {
            archetype: number(arch).unwrap_or(0) as u32,
            equipment: number(ty).unwrap_or(0) as u32,
            naval: number(flags).map(|flags| EquipmentDomain::of(flags as u64) == EquipmentDomain::Naval),
            domestic: number(origin).map(|link| link as i32 <= 0),
            parent,
        }
    }

    pub(crate) fn refresh(&mut self, definitions: &In<'_>, lexical: &In<'_>, fresh: bool) -> bool {
        if !definitions.complete() {
            self.designs.clear();
            self.types.clear();
            self.used_tokens.clear();
            return std::mem::take(&mut self.ready);
        }
        let reset = fresh || !self.ready || definitions.whole || definitions.moved;
        self.ready = true;
        let lex_hit = lexical.whole
            || lexical.moved
            || (!lexical.quiet() && {
                lexical.deleted().iter().copied().chain(lexical.touched()).any(|(_, key)| u32::try_from(key).is_ok_and(|tok| self.used_tokens.contains(&tok)))
            });
        let changed = reset || !definitions.quiet() || lex_hit;
        if !changed {
            return false;
        }
        let col = |name| fold::column(TableId::VariantDefinitions, name);
        let cols = ["archetype_token", "equipment_token", "classifier_flags", "origin_link", "design"].map(col);
        let mut designs_changed = false;
        if reset {
            let rows = definitions.rows();
            self.designs.clear();
            self.designs.reserve(rows.len());
            self.used_tokens.clear();
            for (slot, id) in rows {
                let design = Self::read_design(definitions, slot, cols);
                if design.archetype != 0 {
                    self.used_tokens.insert(design.archetype);
                }
                if design.equipment != 0 {
                    self.used_tokens.insert(design.equipment);
                }
                self.designs.insert(id as u64, design);
            }
            designs_changed = true;
        } else if !definitions.quiet() {
            for &(_, id) in definitions.deleted() {
                if self.designs.remove(&(id as u64)).is_some() {
                    designs_changed = true;
                }
            }
            for (slot, id) in definitions.touched() {
                let design = Self::read_design(definitions, slot, cols);
                if design.archetype != 0 {
                    self.used_tokens.insert(design.archetype);
                }
                if design.equipment != 0 {
                    self.used_tokens.insert(design.equipment);
                }
                if self.designs.get(&(id as u64)) != Some(&design) {
                    self.designs.insert(id as u64, design);
                    designs_changed = true;
                }
            }
        }
        if !designs_changed && !lex_hit {
            return false;
        }
        let types = Self::by_archetype(&self.designs, lexical);
        if self.types == types {
            return false;
        }
        self.types = types;
        true
    }

    fn by_archetype(designs: &HashMap<u64, Design>, lexical: &In<'_>) -> HashMap<String, NameKey> {
        let mut roots = HashMap::new();
        let mut counts = HashMap::<u64, usize>::new();
        let mut uncertain = false;
        for (&id, design) in designs {
            if design.naval == Some(false) {
                continue;
            }
            let root = Self::root(designs, id, &mut roots);
            uncertain |= root.is_none() || design.naval.is_none();
            if let Some(root) = root && design.naval == Some(true) {
                *counts.entry(root).or_default() += 1;
            }
        }
        let mut groups = BTreeSet::new();
        for (&id, design) in designs {
            let parent = design.parent.map(|p| p.is_some());
            let relative = roots.get(&id).copied().flatten().and_then(|root| {
                let shared = counts.get(&root).copied().unwrap_or(0) > 1;
                (shared || !uncertain).then_some(shared)
            });
            groups.insert((design.archetype, design.equipment, parent, relative, design.domestic));
        }
        let literal = fold::column(TableId::LexicalTokens, "literal");
        let mut types = HashMap::<String, Vec<NameKey>>::new();
        let mut unknown_type = false;
        for (arch, ty, parent, relative, domestic) in groups {
            let Some(arch) = spell_token(lexical, literal, arch).ok().flatten() else {
                unknown_type = true;
                continue;
            };
            let name = spell_token(lexical, literal, ty).ok().flatten().map_or(NameKey::Code(0), |s| NameKey::Spelling(Arc::from(s)));
            types.entry(arch).or_default().push(NameKey::List(vec![name, code(parent), code(relative), code(domestic)]));
        }
        types.into_iter()
            .map(|(arch, mut keys)| {
                if unknown_type {
                    keys.push(NameKey::Code(0));
                }
                (arch, NameKey::List(keys))
            })
            .collect()
    }

    fn root(designs: &HashMap<u64, Design>, id: u64, roots: &mut HashMap<u64, Option<u64>>) -> Option<u64> {
        let mut path = HashSet::new();
        let mut at = id;
        let root = loop {
            if let Some(&known) = roots.get(&at) {
                break known;
            }
            if !path.insert(at) {
                break None;
            }
            match designs.get(&at).and_then(|d| d.parent) {
                Some(Some(parent)) => at = parent,
                Some(None) => break Some(at),
                None => break None,
            }
        };
        for at in path {
            roots.insert(at, root);
        }
        root
    }

    pub(crate) fn key(&self, archetype: &NameKey) -> NameKey {
        archetype.text().and_then(|name| self.types.get(name)).cloned().unwrap_or(NameKey::Code(0))
    }
}

fn allowed(definitions: &Definitions, archetype: &str, key: Option<&NameKey>) -> Result<bool, String> {
    let unknown = || format!("The recording lacks the design lineage for equipment type {archetype}");
    if let Some(answer) = definitions.equipment_reworkable(archetype, ReworkTarget::Archetype)? {
        return Ok(answer);
    }
    let Some(NameKey::List(designs)) = key else { return Err(unknown()) };
    let mut answer = Ok(false);
    for design in designs {
        let [NameKey::Spelling(ty), parent, relative, domestic] = design.list() else {
            answer = Err(unknown());
            continue;
        };
        let target = ReworkTarget::Design { parent: value(parent), shared_ship_root: value(relative), domestic: value(domestic) };
        match definitions.equipment_reworkable(ty, target) {
            Ok(Some(true)) => return Ok(true),
            Ok(Some(false)) => {}
            Ok(None) => answer = Err(unknown()),
            Err(why) => answer = Err(why),
        }
    }
    answer
}

pub(crate) fn reading(definitions: &Definitions, archetype: &str, key: Option<&NameKey>) -> widget_data::Value {
    use widget_data::{Fixed, Value};
    match allowed(definitions, archetype, key) {
        Ok(yes) => Value::known(Fixed::integer(i128::from(yes))),
        Err(why) => Value::NotRecorded(dataset::rows::reason(&why)),
    }
}
