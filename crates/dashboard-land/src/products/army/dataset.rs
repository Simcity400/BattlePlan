use dashboard_base::datasets::Dataset;
use dataset::catalogue::PART;
use dataset::rows::{CountryRows, count};
use dataset::{Descriptor, Identities, Params, State};
use widget_core::Format;
use widget_core::model::{Column, Paint};

use super::{ArmyAt, ArmyAtParams, ArmyAttribution};
use crate::products::forces::ForceAtReply;

pub struct ArmyByCountry;

impl Dataset for ArmyByCountry {
    type Product = ArmyAt;

    fn params(branch: u64, params: &Params) -> ArmyAtParams {
        let count_for = if params.get("count") == Some("host") { ArmyAttribution::Host } else { ArmyAttribution::Owner };
        ArmyAtParams { branch_id: branch.to_string(), countries: Vec::new(), top: None, group: None, count_for }
    }

    fn state(descriptor: &'static Descriptor, reply: &ForceAtReply, identities: &Identities, hour: i32) -> State {
        let mut rows = CountryRows::new(descriptor, identities, hour);
        if let Some(missing) = &reply.missing {
            return State::with_missing(rows.finish(), missing.as_str());
        }
        let total = rows.at("battalions");
        let parts: Vec<usize> = reply
            .parts
            .iter()
            .zip(&reply.ordinals)
            .enumerate()
            .map(|(i, (part, ordinal))| {
                let slot = ordinal.unwrap_or(u32::try_from(i).unwrap_or(0));
                let label = part.name.clone().unwrap_or_else(|| part.key.clone());
                rows.column(Column::new(format!("{PART}{}", part.key), label).format(Format::Integer).paint(Paint::Series(u8::try_from(slot % 256).unwrap_or(0))))
            })
            .collect();
        for row in &reply.rows {
            let cells = rows.row(&row.tag, row.slot);
            cells[total] = count(row.total, row.missing.as_deref(), row.partial.as_deref());
            for (i, &column) in parts.iter().enumerate() {
                let partial = row.parts_partial.as_ref().and_then(|p| p.get(i)).and_then(Option::as_deref);
                let missing = row.parts_missing.as_deref().or(row.missing.as_deref());
                cells[column] = count(row.values.get(i).copied().flatten(), missing, partial);
            }
        }
        State::new(rows.finish())
    }
}

pub fn groups(source: &dashboard_base::Source, load: &dashboard_base::products::LoadContext) -> dataset::army::Groups {
    let catalogue = load.content.as_ref().and_then(|options| dashboard_base::catalogue::catalogue(source, options).ok());
    let units = catalogue.as_ref().and_then(|catalogue| content_reader_key_names::unit_leader::sub_units(&catalogue.content.layers).ok());
    let mut out = dataset::army::Groups::default();
    let Some(units) = &units else { return out };
    for name in units.registered().filter_map(|name| std::str::from_utf8(name).ok()) {
        let (key, info, warning) = super::group_info(Some(units), catalogue.as_deref(), name);
        let missing = if warning.is_some() {
            Some(dataset::army::GROUP_NAME_MISSING.to_owned())
        } else if info.name.trim().is_empty() {
            Some("This sub-unit has no unit group in this recording.".to_owned())
        } else {
            None
        };
        let label = if missing.is_some() { String::new() } else { info.name };
        out.parts.insert(name.to_owned(), dataset::army::Part { key, label, missing });
    }
    if units.gap().is_none() {
        for group in units.in_content_order().filter_map(|unit| units.group(unit).ok().flatten()) {
            let next = u32::try_from(out.order.len()).unwrap_or(u32::MAX);
            out.order.entry(super::group_key(group)).or_insert(next);
        }
    }
    out
}
