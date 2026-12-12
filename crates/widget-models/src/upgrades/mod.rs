use std::sync::Arc;

use widget_data::model::{Cell, Codec, CodecError, DeltaError, Model, Reader, Refusal, Spec, Writer};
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

fn put_text(w: &mut Writer, text: &TextValue) {
    text.encode(w);
}

impl Codec for Figure {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.label);
        self.value.encode(w);
        w.opt(&self.of, |w, c| c.encode(w));
        self.format.encode(w);
        w.bool(self.compact);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Figure { label: r.str()?, value: Cell::decode(r)?, of: r.opt(Cell::decode)?, format: Format::decode(r)?, compact: r.bool()? })
    }
}

impl Codec for Lead {
    fn encode(&self, w: &mut Writer) {
        w.opt(&self.flag, |w, a| a.encode(w));
        put_text(w, &self.name);
        put_text(w, &self.sub);
        w.opt(&self.status, put_text);
        w.list(&self.figures, |w, f| f.encode(w));
        w.opt(&self.work, |w, r| r.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Lead {
            flag: r.opt(Art::decode)?,
            name: TextValue::decode(r)?,
            sub: TextValue::decode(r)?,
            status: r.opt(TextValue::decode)?,
            figures: r.list(Figure::decode)?,
            work: r.opt(Reason::decode)?,
        })
    }
}

impl Codec for Work {
    fn encode(&self, w: &mut Writer) {
        self.level.encode(w);
        self.done.encode(w);
        self.cost.encode(w);
        self.left.encode(w);
        self.started.encode(w);
        w.str(&self.unit);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Work { level: Value::decode(r)?, done: Value::decode(r)?, cost: Value::decode(r)?, left: Value::decode(r)?, started: Value::decode(r)?, unit: r.str()? })
    }
}

impl Codec for Upgrade {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.key);
        put_text(w, &self.name);
        w.opt(&self.art, |w, a| a.encode(w));
        w.u64(u64::from(self.levels));
        match &self.held {
            Held::Levels(levels) => {
                w.bool(true);
                w.list(levels, |w, v| v.encode(w));
            }
            Held::NotRecorded(why) => {
                w.bool(false);
                why.encode(w);
            }
        }
        w.opt(&self.work, |w, p| p.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let key = r.str()?;
        let name = TextValue::decode(r)?;
        let art = r.opt(Art::decode)?;
        let levels = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
        let held = if r.bool()? { Held::Levels(r.list(Value::decode)?) } else { Held::NotRecorded(Reason::decode(r)?) };
        Ok(Upgrade { key, name, art, levels, held, work: r.opt(Work::decode)? })
    }
}

impl Codec for Branch {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.key);
        put_text(w, &self.name);
        w.list(&self.upgrades, |w, u| u.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Branch { key: r.str()?, name: TextValue::decode(r)?, upgrades: r.list(Upgrade::decode)? })
    }
}

impl Codec for Tree {
    fn encode(&self, w: &mut Writer) {
        self.lead.encode(w);
        match &self.branches {
            Ok(branches) => {
                w.bool(true);
                w.list(branches, |w, b| b.encode(w));
            }
            Err(why) => {
                w.bool(false);
                why.encode(w);
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let lead = Lead::decode(r)?;
        let branches = if r.bool()? { Ok(r.list(Branch::decode)?) } else { Err(Reason::decode(r)?) };
        Ok(Tree { lead, branches })
    }
}

impl Codec for UpgradesModel {
    fn encode(&self, w: &mut Writer) {
        w.i64(i64::from(self.hour));
        self.tree.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
        Ok(UpgradesModel { hour, tree: Spec::decode(r)? })
    }
}

impl Codec for UpgradesDelta {
    fn encode(&self, w: &mut Writer) {
        w.opt(&self.hour, |w, h| w.i64(i64::from(*h)));
        w.opt(&self.tree, |w, t| t.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?;
        Ok(UpgradesDelta { hour, tree: r.opt(Tree::decode)? })
    }
}
