use std::sync::Arc;

use widget_data::model::{Cell, DeltaError, Model, Refusal, Spec};
use widget_data::value::Reason;
use widget_data::{Art, Format, TextValue, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct UpgradesModel {
    pub hour: i32,
    pub tree: Spec<Tree>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct UpgradesDelta {
    pub hour: Option<i32>,
    pub tree: Option<Tree>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tree {
    pub lead: Lead,
    pub branches: Result<Vec<Branch>, Reason>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lead {
    pub flag: Option<Art>,
    pub name: TextValue,
    pub sub: TextValue,
    pub status: Option<TextValue>,
    pub figures: Vec<Figure>,
    pub work: Option<Reason>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub label: Arc<str>,
    pub value: Cell,
    pub of: Option<Cell>,
    pub format: Format,
    pub compact: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Branch {
    pub key: Arc<str>,
    pub name: TextValue,
    pub upgrades: Vec<Upgrade>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Upgrade {
    pub key: Arc<str>,
    pub name: TextValue,
    pub art: Option<Art>,
    pub levels: u32,
    pub held: Held,
    pub work: Option<Work>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Held {
    Levels(Vec<Value>),
    NotRecorded(Reason),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Work {
    pub level: Value,
    pub done: Value,
    pub cost: Value,
    pub left: Value,
    pub started: Value,
    pub unit: Arc<str>,
}

impl Held {
    pub fn count(&self) -> Option<u32> {
        match self {
            Held::Levels(levels) => u32::try_from(levels.len()).ok(),
            Held::NotRecorded(_) => None,
        }
    }
}

impl Work {
    pub fn fraction(&self) -> Option<f32> {
        let done = self.done.exact()?.to_f64();
        let cost = self.cost.exact()?.to_f64();
        (cost > 0.0).then(|| (done / cost).clamp(0.0, 1.0) as f32)
    }

    pub fn target(&self) -> Option<u32> {
        self.level.exact().and_then(|level| u32::try_from(level.trunc()).ok())
    }
}

impl Model for UpgradesModel {
    type Delta = UpgradesDelta;

    fn diff(&self, next: &Self) -> UpgradesDelta {
        UpgradesDelta { hour: (self.hour != next.hour).then_some(next.hour), tree: self.tree.diff(&next.tree) }
    }

    fn change(&mut self, d: &UpgradesDelta) -> Result<(), DeltaError> {
        if let Some(hour) = d.hour {
            self.hour = hour;
        }
        self.tree.change(&d.tree)
    }

    fn check(&self) -> Result<(), Refusal> {
        check(&self.tree.0)
    }

    fn admits(&self, d: &UpgradesDelta) -> Result<(), Refusal> {
        d.tree.as_ref().map_or(Ok(()), check)
    }
}

fn check(tree: &Tree) -> Result<(), Refusal> {
    let Ok(branches) = &tree.branches else { return Ok(()) };
    for upgrade in branches.iter().flat_map(|b| &b.upgrades) {
        if upgrade.held.count().is_some_and(|held| held > upgrade.levels) {
            return Err(Refusal::new(format!("the upgrade {} holds more levels than it has", upgrade.key)));
        }
    }
    let working = branches.iter().flat_map(|b| &b.upgrades).filter(|u| u.work.is_some()).count();
    if working > 1 {
        return Err(Refusal::new("an agency works on one upgrade at a time, and the tree holds more than one in progress"));
    }
    Ok(())
}

