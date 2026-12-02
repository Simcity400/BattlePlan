use std::collections::BTreeSet;

use dataset::rows::reason;
use dataset::{Descriptor, State};
use widget_core::model::{Paint, Valid};
use widget_core::{Format, TextValue, Value};
use widget_flow::{FlowBuilder, FlowModel, Side, Who};

use crate::Beside;
use crate::pairs;
use crate::series::Labels;

#[derive(Clone, Copy, Debug)]
pub struct FlowLook {
    pub value: &'static str,
    pub parts: Option<&'static str>,
    pub names: &'static Descriptor,
    pub label: &'static str,
    pub headers: (&'static str, &'static str),
    pub unread: &'static str,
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
    let read = pairs::read(state, look.value, look.unread)?;
    let at = pairs::column(state, look.value)?;
    let t = &state.table;
    let format = t.columns().get(at).map_or(Format::Integer, |c| c.format.clone());
    let parts: Vec<usize> = look.parts.map_or_else(Vec::new, |prefix| (0..t.columns().len()).filter(|&c| t.columns()[c].key.starts_with(prefix) && t.columns()[c].key.len() > prefix.len()).collect());
    let labels = Labels::from(beside, look.names);
    let mut b = FlowBuilder::bipartite(hour, look.label, format);
    b.headers(look.headers.0, look.headers.1);
    for &c in &parts {
        let column = &t.columns()[c];
        b.part(&column.key, TextValue::from_option(Some(column.label.as_ref()), reason(look.unread)), column.paint);
    }
    let froms: BTreeSet<u64> = read.pairs.keys().map(|(from, _)| *from).collect();
    let tos: BTreeSet<u64> = read.pairs.keys().map(|(_, to)| *to).collect();
    for &end in &froms {
        let node = b.node(&format!("l:{end}"), Side::Left, who(&labels, end));
        if let Some(tag) = labels.tag(end).and_then(|t| widget_core::Text::new(t).ok()) {
            node.country(TextValue::Known(tag));
        }
    }
    for &end in &tos {
        let node = b.node(&format!("r:{end}"), Side::Right, who(&labels, end));
        if let Some(tag) = labels.tag(end).and_then(|t| widget_core::Text::new(t).ok()) {
            node.country(TextValue::Known(tag));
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
