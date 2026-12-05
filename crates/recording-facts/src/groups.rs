use content_reader_localisation::localisation::{Localisation, View, localised};
use content_reader_script::sub_units::SubUnits;
use dataset::army::{GROUP_NAME_MISSING, Groups, Part};

pub fn groups(units: Option<&SubUnits>, localisation: Option<&Localisation>) -> Groups {
    let mut out = Groups::default();
    let Some(units) = units else { return out };
    for name in units.registered().filter_map(|name| std::str::from_utf8(name).ok()) {
        let (key, label, warning) = group_label(Some(units), localisation, name);
        let missing = if warning.is_some() {
            Some(GROUP_NAME_MISSING.to_owned())
        } else if label.trim().is_empty() {
            Some("This sub-unit has no unit group in this recording.".to_owned())
        } else {
            None
        };
        let label = if missing.is_some() { String::new() } else { label };
        out.parts.insert(name.to_owned(), Part { key, label, missing, support: units.support(name.as_bytes()) });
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

pub fn group_label(units: Option<&SubUnits>, localisation: Option<&Localisation>, name: &str) -> (String, String, Option<String>) {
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
        localisation.filter(|localisation| !localisation.is_empty()).map(|localisation| {
            if localisation.get(&titled).is_some() {
                localised(localisation, &titled, View::Plain)
            } else if localisation.get(label).is_some() {
                localised(localisation, label, View::Plain)
            } else {
                Ok(label.to_owned())
            }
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
