use std::sync::Arc;

use crate::frame::Drill;

pub const LABEL: &str = "n:";
pub const COUNTRY: &str = "t:";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Into {
    pub ids: Vec<Arc<str>>,
    pub name: Arc<str>,
    pub title: Arc<str>,
    pub view: Option<Sibling>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sibling {
    pub view: Arc<str>,
    pub options: Vec<(Arc<str>, Arc<str>)>,
    pub hour: Option<i32>,
}

impl Sibling {
    pub fn new(view: &str, options: &[(&str, &str)]) -> Sibling {
        Sibling { view: Arc::from(view), options: options.iter().map(|(name, value)| (Arc::from(*name), Arc::from(*value))).collect(), hour: None }
    }

    pub fn at(self, hour: i32) -> Sibling {
        Sibling { hour: Some(hour), ..self }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Drillable {
    pub trail: Vec<Into>,
    pub parts: Vec<(Arc<str>, Into)>,
    pub share: Option<Arc<str>>,
    pub held: Vec<crate::hold::HeldOption>,
    pub moved: Option<Arc<str>>,
}

impl Drillable {
    pub fn part(&self, key: &str) -> Option<&Into> {
        self.parts.iter().find(|(k, _)| &**k == key).map(|(_, into)| into)
    }

    pub fn reached(&self) -> usize {
        self.trail.iter().map(|step| step.ids.len()).sum()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Kept {
    pub opened: Vec<Arc<str>>,
    pub colours: Vec<(Arc<str>, u8)>,
}

impl Kept {
    pub fn is_empty(&self) -> bool {
        self.opened.is_empty() && self.colours.is_empty()
    }

    pub fn colour(&self, id: &str) -> Option<u8> {
        self.colours.iter().find(|(k, _)| &**k == id).map(|(_, c)| *c)
    }

    pub fn was_open(&self, id: &str) -> bool {
        self.opened.iter().any(|k| &**k == id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Drilling {
    pub root: Vec<Arc<str>>,
    pub label: Option<Arc<str>>,
    pub steps: Vec<Into>,
    pub kept: Kept,
}

impl Drilling {
    pub fn path(&self) -> Vec<Arc<str>> {
        self.root.iter().cloned().chain(self.steps.iter().flat_map(|s| s.ids.iter().cloned())).collect()
    }

    pub fn country(&self) -> Option<&str> {
        self.root.iter().chain(self.steps.iter().flat_map(|step| &step.ids)).find_map(|id| id.strip_prefix(COUNTRY))
    }

    pub fn is_rooted(&self) -> bool {
        !self.root.is_empty()
    }

    pub fn drill(&mut self, into: Into) {
        self.steps.push(into);
        self.kept = Kept::default();
    }

    pub fn back(&mut self, shown: Option<&Drillable>) -> bool {
        let depth = self.levels(shown).map_or(self.steps.len(), |below| below.len()).saturating_sub(1);
        self.back_to(shown, depth)
    }

    pub fn back_to(&mut self, shown: Option<&Drillable>, depth: usize) -> bool {
        self.kept = Kept::default();
        if let Some(below) = self.levels(shown).filter(|below| depth < below.len()) {
            self.steps = below[..depth].iter().map(|&step| step.clone()).collect();
            return true;
        }
        if let Some(reached) = shown.map(Drillable::reached) {
            self.keep(reached);
        }
        let before = self.steps.len();
        self.steps.truncate(depth.min(before.saturating_sub(1)));
        self.steps.len() < before
    }

    fn levels<'d>(&self, shown: Option<&'d Drillable>) -> Option<Vec<&'d Into>> {
        let shown = shown?;
        if shown.reached() != self.path().len() {
            return None;
        }
        let mut ids = 0;
        Some(shown.trail.iter().filter(|s| {
            ids += s.ids.len();
            ids > self.root.len()
        }).collect())
    }

    pub fn keep(&mut self, reached: usize) {
        let mut ids = self.root.len();
        let kept = self.steps.iter().take_while(|s| {
            ids += s.ids.len();
            ids <= reached
        });
        let n = kept.count();
        if n < self.steps.len() {
            self.kept = Kept::default();
        }
        self.steps.truncate(n);
    }

    pub fn rooted(root: &[String]) -> Drilling {
        let label = root.iter().filter_map(|t| t.strip_prefix(LABEL)).next_back().map(Arc::from);
        Drilling { root: root.iter().filter(|t| !t.starts_with(LABEL)).map(|t| Arc::from(t.as_str())).collect(), label, steps: Vec::new(), kept: Kept::default() }
    }

    pub fn holding(&self, drill: &[String]) -> Drilling {
        let held = Drilling::rooted(drill);
        let below = held.root.strip_prefix(self.root.as_slice()).unwrap_or_default();
        let name = held.label.clone().unwrap_or_default();
        let steps = (!below.is_empty()).then(|| Into { ids: below.to_vec(), name: Arc::clone(&name), title: name, view: None }).into_iter().collect();
        Drilling { root: self.root.clone(), label: self.label.clone(), steps, kept: Kept::default() }
    }

    pub fn root_of(&self, shown: Option<&Drillable>) -> Vec<String> {
        let mut out: Vec<String> = self.path().iter().map(|id| id.to_string()).collect();
        let names: Vec<&str> = match shown.filter(|d| !d.trail.is_empty()) {
            Some(d) => d.trail.iter().map(|s| &*s.name).collect(),
            None => self.label.iter().map(|l| &**l).chain(self.steps.iter().map(|s| &*s.name)).collect(),
        };
        out.extend(names.into_iter().filter(|n| !n.is_empty()).map(|n| format!("{LABEL}{n}")));
        out
    }

    pub fn frame(&self, shown: Option<&Drillable>) -> Option<Drill> {
        let trail: Vec<&Into> = shown.map_or_else(Vec::new, |d| {
            let mut ids = 0;
            d.trail.iter().filter(|s| {
                ids += s.ids.len();
                ids > self.root.len()
            }).collect()
        });
        let below: Vec<&Into> = if trail.is_empty() { self.steps.iter().collect() } else { trail };
        let last = below.last()?;
        let parent = below.iter().rev().nth(1).map(|s| s.title.to_string());
        let (title, suffix) = if last.view.is_some() {
            (None, format!(" \u{b7} {}", last.title))
        } else {
            (Some(last.title.to_string()), String::new())
        };
        Some(Drill { title, suffix, parent, path: below.iter().map(|s| s.name.to_string()).collect() })
    }
}
