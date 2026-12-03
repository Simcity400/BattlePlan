use content_reader_script::sub_units::SubUnits;

use crate::catalogue::Catalogue;
use crate::products::LoadContext;
use crate::Source;

pub fn groups(source: &Source, load: &LoadContext) -> dataset::army::Groups {
    let catalogue = load.content.as_ref().and_then(|options| crate::catalogue::catalogue(source, options).ok());
    let units = catalogue.as_ref().and_then(|catalogue| content_reader_key_names::unit_leader::sub_units(&catalogue.content.layers).ok());
    let mut out = dataset::army::Groups::default();
    let Some(units) = &units else { return out };
    for name in units.registered().filter_map(|name| std::str::from_utf8(name).ok()) {
        let (key, label, warning) = group_label(Some(units), catalogue.as_deref(), name);
        let missing = if warning.is_some() {
            Some(dataset::army::GROUP_NAME_MISSING.to_owned())
        } else if label.trim().is_empty() {
            Some("This sub-unit has no unit group in this recording.".to_owned())
        } else {
            None
        };
        let label = if missing.is_some() { String::new() } else { label };
        out.parts.insert(name.to_owned(), dataset::army::Part { key, label, missing });
    }
    if units.gap().is_none() {
        for group in units.in_content_order().filter_map(|unit| units.group(unit).ok().flatten()) {
            let next = u32::try_from(out.order.len()).unwrap_or(u32::MAX);
            out.order.entry(group_key(group)).or_insert(next);
        }
    }
    out
}

pub fn group_key(group: &str) -> String {
    let identity = match content_reader_parser::tokens::Token::c_str(group.as_bytes()) {
        content_reader_parser::tokens::Token::Name(name) => String::from_utf8(name).unwrap_or_else(|_| group.to_owned()),
        content_reader_parser::tokens::Token::Rejected => String::new(),
    };
    format!("group:{identity}")
}

pub fn group_label(units: Option<&SubUnits>, catalogue: Option<&Catalogue>, name: &str) -> (String, String, Option<String>) {
    let group = units.map_or_else(|| Err("game content is unavailable".into()), |units| units.group(name.as_bytes()));
    let (key, label, mut warning) = match group {
        Ok(Some(group)) => (group_key(group), group, None),
        Ok(None) => ("group:".into(), "", None),
        Err(why) => (format!("unknown:{name}"), name, Some(format!("{name}: unknown unit group: {why}"))),
    };
    let localised = if label.is_empty() {
        Some(Ok(String::new()))
    } else {
        let titled = format!("group_{label}_title");
        catalogue.and_then(|catalogue| {
            let key = if catalogue.localisation.get(&titled).is_some() {
                titled.as_str()
            } else if catalogue.localisation.get(label).is_some() {
                label
            } else {
                return None;
            };
            Some(dashboard_text::catalogue::localised(&catalogue.localisation, key, dashboard_text::catalogue::View::Plain))
        })
    };
    let label = match localised {
        Some(Ok(label)) => label,
        result => {
            let reason = result.and_then(Result::err).unwrap_or_else(|| "localized title is absent from the recorded language".into());
            if warning.is_none() {
                warning = Some(format!("{key}: {reason}"));
            }
            "Unit group name unavailable".into()
        }
    };
    (key, label, warning)
}
