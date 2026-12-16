use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use game_model::operatives::working;
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Bound, Fixed, Format, Text, TextValue, Value};

pub static PAIRS: Descriptor = Descriptor {
    name: "intelligence.operative-pairs",
    version: 1,
    title: "Operative pairs",
    shape: Shape::Table,
    key: "The spy country's TAG#slot and the target country's TAG#slot (SPY#slot>TARGET#slot), or the spy's TAG#slot and ? (SPY#slot>?) for its working operatives whose target is not known; one row for every such pair holding at least one working operative abroad at the hour",
    columns: &[
        ColumnSpec::new(
            "name",
            CellKind::Text,
            "Spy → target, from both countries' names at the hour; partial, naming why, where a name or the target is not known",
        )
        .label("Pair"),
        ColumnSpec::new("paint", CellKind::Paint, "The spy country's recorded map colour at the hour"),
        ColumnSpec::new("art", CellKind::Art, "The spy country's recorded flag chain at the hour"),
        ColumnSpec::new(
            "operatives",
            CellKind::Value,
            "The spy's operatives working in the target: on a chosen mission or a named operation, not captured; counter-intelligence at home is not a pair",
        )
        .label("Operatives"),
        ColumnSpec::new("short", CellKind::Text, "Spy tag → target tag (or ? when the target is not known), the pair's label where the names do not fit"),
        ColumnSpec::new(
            "names",
            CellKind::Text,
            "The names of the operatives the pair counts, in the order the recording keeps them, localised as the roster's names are; a name that is not recorded is left out and makes the list partial naming why, and a list with no recorded name is not recorded",
        )
        .label("Names"),
        ColumnSpec::new("target_art", CellKind::Art, "The target country's recorded flag chain at the hour; empty where the target is not known"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or OperativeMemberships is not complete; working operatives whose own country no slot holds are counted as not placed; a target recorded as none or held by no slot is counted on the spy's unknown-target row, naming why; a target that is not recorded is not counted, and makes that row's count not recorded, or a lower bound beside what is counted, naming why",
};

const MEMBER_FIELDS: [&str; 6] = ["owner_country", "assignment", "action_variant", "target_country", "operation", "name"];

pub static DATASET: Dataset = Dataset {
    descriptor: &PAIRS,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::OperativeMemberships, columns: &MEMBER_FIELDS, keyed: false }],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Pairs::new(Arc::clone(&facts.names)), facts, DATASET.inputs),
};

const UNPLACED_WHY: &str = "Some working operatives could not be placed on a country at this hour";
const TARGET_NONE: &str = "An operative's target country is recorded as none at this hour";
const TARGET_UNHELD: &str = "An operative's target country is not known at this hour";
const TARGET_UNRECORDED: &str = "An operative's target country was not recorded at this hour";
const NO_NAME: &str = "The recording holds no name for this country";
const UNKNOWN: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Country(u32),
    None,
    Unrecorded,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Working {
    owner: u32,
    target: Target,
    name: TextValue,
}

#[derive(Default)]
struct Unknown<'a> {
    none: i64,
    unheld: i64,
    unrecorded: i64,
    names: Vec<&'a TextValue>,
}

pub fn names_of(names: &[&TextValue]) -> Cell {
    let mut why: Option<&str> = None;
    let shown: Vec<&str> = names
        .iter()
        .map(|n| match n {
            TextValue::Known(t) => t.as_str(),
            TextValue::Partial { text, reason, .. } => {
                why.get_or_insert(reason.as_str());
                text.as_str()
            }
            TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason) => {
                why.get_or_insert(reason.as_str());
                widget_data::missing::BLANK_VALUE
            }
        })
        .filter(|name| !name.is_empty())
        .collect();
    let Ok(text) = Text::new(shown.join(", ")) else {
        return match why {
            Some(why) => Cell::Text(TextValue::NotRecorded(reason(why))),
            None => Cell::Empty,
        };
    };
    Cell::Text(match why {
        None => TextValue::Known(text),
        Some(why) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
    })
}

impl Unknown<'_> {
    fn why(&self) -> String {
        [(self.none, TARGET_NONE), (self.unheld, TARGET_UNHELD), (self.unrecorded, TARGET_UNRECORDED)].into_iter().filter(|(n, _)| *n > 0).map(|(_, why)| why).collect::<Vec<_>>().join("; ")
    }

    fn operatives(&self) -> Value {
        let counted = self.none + self.unheld;
        let unrecorded = |more: &str| {
            let (n, noun) = (self.unrecorded, widget_data::format::plural(self.unrecorded, "operative", "operatives"));
            format!("The target country of {n}{more} working {noun} was not recorded at this hour, so they are not counted")
        };
        match (counted, self.unrecorded) {
            (n, 0) => Value::known(Fixed::from(n)),
            (0, _) => Value::NotRecorded(reason(&unrecorded(""))),
            (n, _) => Value::partial(Fixed::from(n), reason(&unrecorded(" more")), Bound::AtLeast),
        }
    }
}

fn columns() -> Vec<Column> {
    PAIRS
        .columns
        .iter()
        .map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

fn named(cell: &Cell, tag: &Cell) -> (String, Option<String>) {
    let fallback = || match tag {
        Cell::Text(TextValue::Known(t)) => t.as_str().to_owned(),
        _ => "?".to_owned(),
    };
    match cell {
        Cell::Text(TextValue::Known(t)) => (t.as_str().to_owned(), None),
        Cell::Text(TextValue::Partial { text, reason, .. }) => (text.as_str().to_owned(), Some(reason.as_str().to_owned())),
        Cell::Text(TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Pending(why)) => (fallback(), Some(why.as_str().to_owned())),
        _ => (fallback(), Some(NO_NAME.to_owned())),
    }
}

fn short(spy: &Cell, target: Option<&Cell>) -> Cell {
    let tag = |c: &Cell| match c {
        Cell::Text(TextValue::Known(t)) => Some(t.as_str().to_owned()),
        _ => None,
    };
    let shown = match (tag(spy), target.map(tag)) {
        (Some(s), Some(Some(t))) => format!("{s} → {t}"),
        (Some(s), None) => format!("{s} → ?"),
        _ => return Cell::Empty,
    };
    Text::new(shown).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)))
}

pub fn label(spy: (String, Option<String>), target: Result<(String, Option<String>), &str>) -> TextValue {
    let (spy, spy_why) = spy;
    let (shown, mut reasons) = match target {
        Ok((target, why)) => (format!("{spy} → {target}"), vec![spy_why, why]),
        Err(why) => (format!("{spy} → Target not known"), vec![spy_why, Some(why.to_owned())]),
    };
    reasons.dedup();
    let reasons: Vec<String> = reasons.into_iter().flatten().collect();
    match (Text::new(shown), reasons.is_empty()) {
        (Ok(text), true) => TextValue::Known(text),
        (Ok(text), false) => TextValue::Partial { text, reason: reason(&reasons.join("; ")), bound: Bound::Partial },
        (Err(_), _) => TextValue::NotRecorded(reason(NO_NAME)),
    }
}

pub struct Pairs {
    shown: Shown<u64>,
    working: BTreeMap<u128, Working>,
    fields: [usize; 6],
    names: Arc<Names>,
    refused: bool,
    seen: u64,
}

impl Pairs {
    pub fn new(names: Arc<Names>) -> Self {
        Self { shown: Shown::new(columns()), working: BTreeMap::new(), fields: MEMBER_FIELDS.map(|f| fold::column(TableId::OperativeMemberships, f)), names, refused: false, seen: u64::MAX }
    }

    fn read(&self, at: &In<'_>, slot: u32, key: u128) -> Option<Working> {
        let [owner, assignment, variant, target, operation, name] = self.fields;
        let assignment = at.number(assignment, slot).map(|v| v as u32)?;
        let variant = at.number(variant, slot).map(|v| v as u32);
        let operation = at.number(operation, slot).map(|v| v as u64);
        let target = match at.number(target, slot) {
            Some(raw) => Target::Country(raw as u32),
            None if at.recorded(target, slot) => Target::None,
            None => Target::Unrecorded,
        };
        working(key as u8, assignment, variant, operation).then(|| Working { owner: at.number(owner, slot).map_or(UNKNOWN, |v| v as u32), target, name: crate::operatives::operative_name(at.text(name, slot), &self.names) })
    }

    fn rebuild(&mut self, holders: &Holders) {
        let holding = holders.holding();
        let slot_of = |raw: u32| holding.slots_of_id(raw).find(|&s| holding.held(s));
        let mut pairs: BTreeMap<(u32, u32), Vec<&TextValue>> = BTreeMap::new();
        let mut unknown: BTreeMap<u32, Unknown> = BTreeMap::new();
        let mut unplaced = 0u32;
        for member in self.working.values() {
            let Some(spy) = slot_of(member.owner).filter(|&s| holders.country(s).is_some()) else {
                unplaced = unplaced.saturating_add(1);
                continue;
            };
            match member.target {
                Target::Country(raw) => match slot_of(raw).filter(|&s| holders.country(s).is_some()) {
                    Some(target) if target == spy => {}
                    Some(target) => pairs.entry((spy, target)).or_default().push(&member.name),
                    None => {
                        let u = unknown.entry(spy).or_default();
                        u.unheld += 1;
                        u.names.push(&member.name);
                    }
                },
                Target::None => {
                    let u = unknown.entry(spy).or_default();
                    u.none += 1;
                    u.names.push(&member.name);
                }
                Target::Unrecorded => unknown.entry(spy).or_default().unrecorded += 1,
            }
        }
        let mut kept: BTreeSet<u64> = BTreeSet::new();
        let who = |slot: u32| holders.country(slot).expect("placed slots hold a country");
        let mut rows: Vec<(u64, RowKey, Vec<Cell>)> = Vec::new();
        for ((spy, target), names) in pairs {
            let (s, t) = (who(spy), who(target));
            let id = u64::from(spy) << 32 | u64::from(target);
            let name = label(named(&s.cells[0], &s.cells[3]), Ok(named(&t.cells[0], &t.cells[3])));
            let count = i64::try_from(names.len()).unwrap_or(i64::MAX);
            let cells = vec![Cell::Text(name), s.cells[1].clone(), s.cells[2].clone(), Cell::Value(Value::known(Fixed::from(count))), short(&s.cells[3], Some(&t.cells[3])), names_of(&names), t.cells[2].clone()];
            rows.push((id, RowKey::new(format!("{}>{}", s.key.as_str(), t.key.as_str())), cells));
        }
        for (spy, unknown) in unknown {
            let s = who(spy);
            let id = u64::from(spy) << 32 | u64::from(UNKNOWN);
            let cells = vec![Cell::Text(label(named(&s.cells[0], &s.cells[3]), Err(unknown.why().as_str()))), s.cells[1].clone(), s.cells[2].clone(), Cell::Value(unknown.operatives()), short(&s.cells[3], None), names_of(&unknown.names), Cell::Empty];
            rows.push((id, RowKey::new(format!("{}>?", s.key.as_str())), cells));
        }
        for (id, key, cells) in rows {
            self.shown.set(id, key, cells);
            kept.insert(id);
        }
        let gone: Vec<u64> = self.shown.ids().filter(|id| !kept.contains(id)).collect();
        for id in gone {
            self.shown.remove(id);
        }
        self.shown.populate(Population { refused: (unplaced > 0).then(|| reason(UNPLACED_WHY)), unplaced, breakdown: None });
    }
}

impl Fold for Pairs {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, members) = (at.input(0), at.input(2));
        let mut changed = held.renamed() || held.whole() || holding.version() != self.seen;
        self.seen = holding.version();
        if members.complete() {
            if members.whole || members.moved {
                self.working = members.rows().into_iter().filter_map(|(slot, key)| Some((key, self.read(&members, slot, key)?))).collect();
                changed = true;
            } else {
                for &(_, key) in members.deleted() {
                    changed |= self.working.remove(&key).is_some();
                }
                for (slot, key) in members.touched() {
                    let next = self.read(&members, slot, key);
                    if self.working.get(&key) != next.as_ref() {
                        match next {
                            Some(w) => self.working.insert(key, w),
                            None => self.working.remove(&key),
                        };
                        changed = true;
                    }
                }
            }
        }
        let why = holding
            .refused()
            .cloned()
            .or_else(|| (!members.complete()).then(|| members.refused("Operatives are")));
        if let Some(why) = why {
            if !self.refused || members.moved || holders.moved {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
                self.refused = true;
            }
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            changed = true;
        }
        if changed {
            self.rebuild(held);
        }
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = Pairs::new(Arc::clone(&self.names));
        shown.clear();
        shown.populate(Population::default());
        shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.shown = shown;
        self.refused = true;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
