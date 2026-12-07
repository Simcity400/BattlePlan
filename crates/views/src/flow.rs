use std::collections::BTreeSet;
use std::sync::Arc;

use dataset::rows::reason;
use dataset::{Descriptor, State};
use widget_data::model::{Paint, Valid};
use widget_data::{Format, TextValue, Value};
use widget_models::flow::{FlowBuilder, FlowModel, Side, Who};

use crate::common::{COUNTRIES, FOLLOW};
use crate::pairs;
use crate::{Beside, OptionKind, OptionSpec, Options};
use crate::series::Labels;

#[derive(Clone, Copy, Debug)]
pub struct FlowLook {
    pub value: &'static str,
    pub parts: Option<&'static str>,
    pub names: &'static Descriptor,
    pub label: &'static str,
    pub headers: (&'static str, &'static str),
    pub unread: &'static str,
    pub unit: Option<&'static str>,
}

pub const SHOWN: OptionSpec = OptionSpec { name: "top", label: "Countries Shown", kind: OptionKind::Count { min: 1, max: 1_500, default: None } };

pub const fn between(choices: &'static [(&'static str, &'static str); 2]) -> OptionSpec {
    OptionSpec { name: "between", label: "With Countries Chosen, Show", kind: OptionKind::Choice { choices, default: choices[0].0 } }
}

#[derive(Clone, Debug, Default)]
pub struct Chosen {
    pub countries: Vec<Arc<str>>,
    pub between: bool,
    pub top: Option<u32>,
    pub follow: Option<Arc<str>>,
}

impl Chosen {
    pub fn of(options: &Options) -> Chosen {
        let countries = options.countries(COUNTRIES.name).to_vec();
        let between = options.choice("between") == "between";
        let top = if countries.is_empty() { options.count(SHOWN.name) } else { None };
        let follow = options.country(FOLLOW.name).map(Arc::from);
        Chosen { countries, between, top, follow }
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

pub fn flow(look: &FlowLook, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<FlowModel>, String> {
    chosen_flow(look, &Chosen::default(), state, beside, hour)
}

pub fn chosen_flow(look: &FlowLook, chosen: &Chosen, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<FlowModel>, String> {
    let mut read = pairs::read(state, look.value, look.unread)?;
    let at = pairs::column(state, look.value)?;
    let t = &state.table;
    let format = t.columns().get(at).map_or(Format::Integer, |c| c.format.clone());
    let parts: Vec<usize> = look.parts.map_or_else(Vec::new, |prefix| (0..t.columns().len()).filter(|&c| t.columns()[c].key.starts_with(prefix) && t.columns()[c].key.len() > prefix.len()).collect());
    let labels = Labels::from(beside, look.names);
    read.pairs.retain(|&(from, to), _| chosen.keeps(&labels, from, to));
    let mut b = FlowBuilder::bipartite(hour, look.label, format);
    b.headers(look.headers.0, look.headers.1);
    if let Some(unit) = look.unit {
        b.unit(unit);
    }
    if let Some(top) = chosen.top {
        b.top(top);
    }
    for &c in &parts {
        let column = &t.columns()[c];
        b.part(&column.key, TextValue::from_option(Some(column.label.as_ref()), reason(look.unread)), column.paint);
    }
    let froms: BTreeSet<u64> = read.pairs.keys().map(|(from, _)| *from).collect();
    let tos: BTreeSet<u64> = read.pairs.keys().map(|(_, to)| *to).collect();
    for (side, prefix, ends) in [(Side::Left, "l", &froms), (Side::Right, "r", &tos)] {
        for &end in ends {
            let mut node = b.node(&format!("{prefix}:{end}"), side, who(&labels, end));
            if chosen.follows(&labels, end) {
                node = node.held();
            }
            if let Some(tag) = labels.tag(end).and_then(|t| widget_data::Text::new(t).ok()) {
                node.country(TextValue::Known(tag));
            }
        }
    }
    for (&(from, to), &row) in &read.pairs {
        let mut edge = b.edge(&format!("l:{from}"), &format!("r:{to}"), amount(pairs::value(state, row, at, look.unread), &t.columns()[at].label));
        for &c in &parts {
            edge = edge.part(&t.columns()[c].key, amount(pairs::value(state, row, c, look.unread), &t.columns()[c].label));
        }
    }
    b.build().map_err(|e| e.to_string())
}
