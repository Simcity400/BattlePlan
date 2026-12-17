use std::{
    collections::{BTreeMap, HashMap},
    fmt,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fact {
    pub(crate) equipment: usize,
    pub(crate) archetype: usize,
    pub(crate) visual_level: i32,
    pub(crate) model_priority: i32,
    pub(crate) depth: i32,
    pub(crate) has_enabled_module_slots: bool,
}

type Held = HashMap<String, Fact>;

#[derive(Clone, Default)]
pub(crate) struct Retained(Arc<Mutex<BTreeMap<u64, Arc<Held>>>>);

impl fmt::Debug for Retained {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RetainedModelFacts")
    }
}

impl Retained {
    pub(crate) fn census(&self, module_categories: u64) -> View<'_> {
        let held = self
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&module_categories)
            .cloned();
        View {
            bank: self,
            module_categories,
            held,
            reached: HashMap::new(),
        }
    }
}

pub(crate) struct View<'a> {
    bank: &'a Retained,
    module_categories: u64,
    held: Option<Arc<Held>>,
    reached: HashMap<&'a str, Fact>,
}

impl<'a> View<'a> {
    pub(crate) fn module_categories(&self) -> u64 {
        self.module_categories
    }

    pub(crate) fn get(&self, key: &str) -> Option<Fact> {
        self.reached
            .get(key)
            .or_else(|| self.held.as_ref()?.get(key))
            .copied()
    }

    pub(crate) fn insert(&mut self, key: &'a str, fact: Fact) {
        self.reached.insert(key, fact);
    }

    pub(crate) fn commit(self) {
        let Self {
            bank,
            module_categories,
            held,
            reached,
        } = self;
        if reached.is_empty() {
            return;
        }
        drop(held);
        let mut banks = bank.0.lock().unwrap_or_else(|p| p.into_inner());
        let held = Arc::make_mut(banks.entry(module_categories).or_default());
        for (key, fact) in reached {
            held.entry(key.to_owned()).or_insert(fact);
        }
    }
}
