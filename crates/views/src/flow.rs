use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::rows::reason;
use dataset::{Descriptor, State};
use widget_data::drill::{Drillable, Into as DrillInto};
use widget_data::model::{Paint, Valid};
use widget_data::{Art, Format, TextValue, Value};
use widget_models::flow::{FlowBuilder, FlowModel, Side, Tint, Who};

use crate::common::{COUNTRIES, FOLLOW};
use crate::pairs;
use crate::series::Labels;
use crate::{OptionKind, OptionSpec, Options, Plain, When};

pub const RATE: &str = "rate";
pub const TOTAL: &str = "total";
const PERIODS: &[(&str, &str)] = &[(RATE, "Rate"), (TOTAL, "Total")];

pub const PERIOD: OptionSpec = OptionSpec { name: "flow-period", label: "Period", kind: OptionKind::Choice { choices: PERIODS, default: RATE } };
pub const SINCE: OptionSpec = OptionSpec { name: "flow-since", label: "Since", kind: OptionKind::Number { min: i32::MIN as i64, max: i32::MAX as i64 } };
pub const UNTIL: OptionSpec = OptionSpec { name: "flow-until", label: "Until", kind: OptionKind::Number { min: i32::MIN as i64, max: i32::MAX as i64 } };

pub const fn period(when: When) -> OptionSpec {
    OptionSpec { kind: OptionKind::Shown { when, kind: Plain::Choice { choices: PERIODS, default: RATE } }, ..PERIOD }
}

pub const fn between(choices: &'static [(&'static str, &'static str); 2]) -> OptionSpec {
    OptionSpec { name: "between", label: "With Countries Chosen, Show", kind: OptionKind::Choice { choices, default: choices[0].0 } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Rate,
    Total { since: Option<i32>, until: Option<i32> },
}

impl Period {
    pub fn of(options: &Options) -> Period {
        if options.choice(PERIOD.name) != TOTAL {
            return Period::Rate;
        }
        let hour = |option: &OptionSpec| options.number(option.name).and_then(|h| i32::try_from(h).ok());
        Period::Total { since: hour(&SINCE), until: hour(&UNTIL) }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Heads {
    pub left: &'static str,
    pub right: &'static str,
    pub out: &'static str,
    pub into: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct Chosen {
    pub countries: Vec<Arc<str>>,
    pub between: bool,
    pub top: Option<u32>,
    pub follow: Option<Arc<str>>,
    pub hidden: Vec<Arc<str>>,
    pub drilled: Option<Arc<str>>,
    pub legend: widget_data::legend_at::LegendAt,
}

impl Chosen {
    pub fn of(options: &Options) -> Chosen {
        let countries = options.countries(COUNTRIES.name).to_vec();
        let between = options.choice("between") == "between";
        let top = if countries.is_empty() { options.count(crate::common::TOP.name) } else { None };
        let follow = options.country(FOLLOW.name).map(Arc::from);
        let hidden = crate::chart::hidden(options);
        let drilled = options.drill().and_then(|d| d.path.last().cloned());
        Chosen { countries, between, top, follow, hidden, drilled, legend: crate::chart::legend_at(options) }
    }

    fn keeps(&self, labels: &Labels, from: u64, to: u64) -> bool {
        if self.countries.is_empty() {
            return true;
        }
        let chosen = |end: u64| bare(labels, end).is_some_and(|tag| self.countries.iter().chain(&self.follow).any(|c| **c == tag));
        if self.between { chosen(from) && chosen(to) } else { chosen(from) || chosen(to) }
    }

    fn follows(&self, labels: &Labels, end: u64) -> bool {
        self.follow.as_deref().is_some_and(|follow| bare(labels, end).as_deref() == Some(follow))
    }
}

fn bare(labels: &Labels, end: u64) -> Option<String> {
    let mut tag = labels.tag(end)?;
    tag.truncate(tag.find('#').unwrap_or(tag.len()));
    Some(tag)
}

fn who(labels: &Labels, end: u64) -> Who {
    let (name, paint, art) = labels.who(end);
    let who = match paint {
        Some(Paint::Role(_)) | None => Who::new(name),
        Some(paint) => Who::new(name).paint(paint),
    };
    match art {
        Some(art) => who.art(art),
        None => who,
    }
}

fn amount(value: Value, what: &str) -> Value {
    match value.measured() {
        Some(n) if n.is_negative() => Value::NotApplicable(reason(&format!("{what} is below zero here ({n}), so it cannot be drawn as a flow."))),
        _ => value,
    }
}

#[derive(Clone, Debug)]
pub struct Part {
    pub key: String,
    pub label: TextValue,
    pub paint: Option<Paint>,
    pub art: Option<Art>,
}

#[derive(Clone, Debug)]
pub struct Pair {
    pub from: u64,
    pub to: u64,
    pub amount: Value,
    pub parts: Vec<Value>,
}

#[derive(Clone, Debug)]
pub struct Unlinked {
    pub amount: Value,
    pub label: Arc<str>,
}

#[derive(Clone, Debug)]
pub struct Flows {
    pub format: Format,
    pub label: String,
    pub parts: Vec<Part>,
    pub pairs: Vec<Pair>,
    pub unlinked: BTreeMap<u64, Unlinked>,
}

#[derive(Clone, Copy, Debug)]
pub struct FlowLook {
    pub names: &'static Descriptor,
    pub heads: Heads,
    pub unread: &'static str,
    pub tint: Tint,
    pub drill: Option<&'static str>,
    pub legend: bool,
    pub none: &'static str,
}

fn nothing_flows(look: &FlowLook, chosen: &Chosen, labels: &Labels) -> Option<String> {
    let mut named: Vec<Arc<str>> = chosen.countries.clone();
    named.extend(chosen.follow.iter().filter(|tag| !chosen.countries.contains(tag)).cloned());
    if named.is_empty() {
        return Some(look.none.to_owned());
    }
    labels.names_of(&named).map(|names| format!("Nothing flows to or from {names} at this date"))
}

pub fn parts_of(state: &State, prefix: &str) -> Vec<usize> {
    let t = &state.table;
    (0..t.columns().len()).filter(|&c| t.columns()[c].key.starts_with(prefix) && t.columns()[c].key.len() > prefix.len()).collect()
}

pub fn rates(state: &State, value: &str, prefix: Option<&str>, unread: &str) -> Result<Flows, String> {
    let read = pairs::read(state, value, unread)?;
    let at = pairs::column(state, value)?;
    let t = &state.table;
    let format = t.columns().get(at).map_or(Format::Integer, |c| c.format.clone());
    let columns: Vec<usize> = prefix.map_or_else(Vec::new, |p| parts_of(state, p));
    let parts = columns.iter().map(|&c| part_of(t.columns()[c].key.as_ref(), &t.columns()[c].label, t.columns()[c].paint, unread)).collect();
    let pairs = read
        .pairs
        .iter()
        .map(|(&(from, to), &row)| Pair {
            from,
            to,
            amount: amount(pairs::value(state, row, at, unread), &t.columns()[at].label),
            parts: columns.iter().map(|&c| amount(pairs::value(state, row, c, unread), &t.columns()[c].label)).collect(),
        })
        .collect();
    Ok(Flows { format, label: t.columns()[at].label.to_string(), parts, pairs, unlinked: BTreeMap::new() })
}

pub fn part_of(key: &str, label: &str, paint: Option<Paint>, unread: &str) -> Part {
    Part { key: key.to_owned(), label: TextValue::from_option(Some(label), reason(unread)), paint, art: None }
}

pub fn hide(flows: &mut Flows, hidden: &[Arc<str>]) {
    if hidden.is_empty() || flows.parts.is_empty() {
        return;
    }
    let shown: Vec<bool> = flows.parts.iter().map(|p| !widget_data::legend_toggle::is_hidden(hidden, &p.key)).collect();
    if shown.iter().all(|&keep| keep) {
        return;
    }
    for pair in &mut flows.pairs {
        let visible = pair.parts.iter().zip(&shown).filter_map(|(value, &keep)| keep.then_some(value));
        pair.amount = Value::sum(visible).unwrap_or_else(|_| Value::NotRecorded(reason("The total is too large to show")));
        for (v, keep) in pair.parts.iter_mut().zip(&shown) {
            if !keep {
                *v = Value::Zero;
            }
        }
    }
    flows.pairs.retain(|p| !matches!(p.amount, Value::Zero) || p.parts.is_empty());
}

fn drill_into(labels: &Labels, end: u64, suffix: &str) -> Option<DrillInto> {
    let tag = bare(labels, end)?;
    let name = labels.who(end).0.text().map_or_else(|| tag.clone(), |t| t.as_str().to_owned());
    Some(DrillInto { ids: vec![Arc::from(tag.as_str())], title: Arc::from(format!("{name} {suffix}")), name: Arc::from(name), view: None })
}

fn drilled_slot(labels: &Labels, tag: &str) -> Result<u64, crate::Blocked> {
    match labels.slots(tag).as_slice() {
        [slot] => Ok(*slot),
        [] => Err(crate::common::country_absent()),
        _ => Err(crate::common::shared_tag()),
    }
}

pub fn project(look: &FlowLook, chosen: &Chosen, mut flows: Flows, beside: &crate::Beside<'_>, hour: i32, unit: &str) -> Result<Valid<FlowModel>, crate::Blocked> {
    let labels = Labels::from(beside, look.names);
    hide(&mut flows, &chosen.hidden);
    let drilled = match (&chosen.drilled, look.drill) {
        (Some(tag), Some(_)) => Some(drilled_slot(&labels, tag)?),
        _ => None,
    };
    let mut pairs: Vec<&Pair> = flows.pairs.iter().filter(|p| p.from != p.to).collect();
    match drilled {
        Some(c) => pairs.retain(|p| p.from == c || p.to == c),
        None => pairs.retain(|p| chosen.keeps(&labels, p.from, p.to)),
    }
    let mut b = match drilled {
        Some(_) => FlowBuilder::centred(hour, &flows.label, flows.format.clone()),
        None => FlowBuilder::bipartite(hour, &flows.label, flows.format.clone()),
    };
    let heads = look.heads;
    match look.drill.filter(|_| drilled.is_some()) {
        Some(_) => b.headers("Suppliers", "Customers").verbs("Supplied", "Bought"),
        None => b.headers(heads.left, heads.right).verbs(heads.out, heads.into),
    };
    b.unit(unit).tint(look.tint).hidden(chosen.hidden.clone()).legend(chosen.legend, look.legend);
    if pairs.is_empty() && flows.unlinked.is_empty() {
        match nothing_flows(look, chosen, &labels) {
            Some(why) => b.none_because(widget_models::flow::NOTHING_FLOWS, &why),
            None => b.none(widget_models::flow::NOTHING_FLOWS),
        };
    }
    if let (Some(top), None) = (chosen.top, drilled) {
        b.top(top);
    }
    for p in &flows.parts {
        b.part(&p.key, p.label.clone(), p.paint);
        if let Some(art) = &p.art {
            b.part_art(&p.key, art.clone());
        }
    }
    let ends = |side: Side| -> BTreeSet<u64> {
        pairs
            .iter()
            .filter_map(|p| match (side, drilled) {
                (Side::Left, Some(c)) => (p.to == c).then_some(p.from),
                (Side::Right, Some(c)) => (p.from == c).then_some(p.to),
                (Side::Left, None) => Some(p.from),
                (Side::Right, None) => Some(p.to),
                (Side::Centre, _) => None,
            })
            .collect()
    };
    let mut drill = Drillable::default();
    let suffix = look.drill.unwrap_or_default();
    let mut add = |b: &mut FlowBuilder, key: &str, side: Side, end: u64| {
        let mut node = b.node(key, side, who(&labels, end));
        if chosen.follows(&labels, end) {
            node = node.held();
        }
        if let Some(tag) = labels.tag(end).and_then(|t| widget_data::Text::new(t).ok()) {
            node = node.country(TextValue::Known(tag));
        }
        if let Some(u) = flows.unlinked.get(&end).filter(|_| side == Side::Right) {
            let flowed: Vec<&Value> = pairs.iter().filter(|p| p.to == end).map(|p| &p.amount).collect();
            if let Ok(total) = Value::sum(flowed.into_iter().chain(std::iter::once(&u.amount))) {
                node.total(total).unaccounted(&u.label);
            }
        }
        if look.drill.is_some() && side != Side::Centre && drilled.is_none()
            && let Some(into) = drill_into(&labels, end, suffix)
        {
            drill.parts.push((Arc::from(key), into));
        }
    };
    if let Some(c) = drilled {
        add(&mut b, &format!("c:{c}"), Side::Centre, c);
        if let Some(into) = drill_into(&labels, c, suffix) {
            drill.trail.push(into);
        }
    }
    let chosen_alone = |end: u64| chosen.countries.is_empty() || bare(&labels, end).is_some_and(|tag| chosen.countries.iter().chain(&chosen.follow).any(|c| **c == tag));
    for (side, prefix) in [(Side::Left, "l"), (Side::Right, "r")] {
        let mut shown = ends(side);
        if side == Side::Right && drilled.is_none() {
            shown.extend(flows.unlinked.keys().copied().filter(|&end| chosen_alone(end)));
        }
        for end in shown {
            add(&mut b, &format!("{prefix}:{end}"), side, end);
        }
    }
    for p in &pairs {
        let (from, to) = match drilled {
            Some(c) if p.to == c => (format!("l:{}", p.from), format!("c:{c}")),
            Some(c) => (format!("c:{c}"), format!("r:{}", p.to)),
            None => (format!("l:{}", p.from), format!("r:{}", p.to)),
        };
        let mut edge = b.edge(&from, &to, p.amount.clone());
        for (part, v) in flows.parts.iter().zip(&p.parts) {
            edge = edge.part(&part.key, v.clone());
        }
    }
    if look.drill.is_some() {
        b.drill(drill);
    }
    if let Some(c) = drilled {
        let into: Vec<&Value> = pairs.iter().filter(|p| p.to == c).map(|p| &p.amount).collect();
        let out: Vec<&Value> = pairs.iter().filter(|p| p.from == c).map(|p| &p.amount).collect();
        let sum = |v: Vec<&Value>| Value::sum(v).unwrap_or_else(|_| Value::NotRecorded(reason("The total is too large to show")));
        b.foot(sum(into), sum(out), flows.format.clone());
    }
    b.build().map_err(crate::not_built)
}
