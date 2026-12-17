use super::rules::{Lines, Text};
use content_reader_key_names::equipment::{Database, Groups};
use content_reader_parser::parser;
use content_reader_localisation::localisation::Argument as Arg;
use content_reader_localisation::localisation::Localisation;
use content_reader_raids::raids::RaidType;
use viewer_foundation::tooltip_text::value_limit;
use viewer_foundation::tooltip_text::{ensure_newlines, localise};

fn stored<'a>(what: &str, bytes: &'a [u8]) -> Result<&'a str, String> {
    parser::text(bytes).map_err(|refused| format!("{what}: {refused}"))
}

fn group(
    loc: &Localisation,
    groups: &Groups,
    names: &[Vec<u8>],
    seen: &mut Vec<Vec<u8>>,
    path: &mut Vec<Vec<u8>>,
) -> Text {
    let mut out = Vec::new();
    for name in names {
        match groups.group(name)? {
            Some(inner) => {
                if path
                    .iter()
                    .any(|outer| outer.eq_ignore_ascii_case(&inner.name))
                {
                    return Err(format!(
                        "equipment group {} contains itself; recursive expansion has no guard",
                        String::from_utf8_lossy(&inner.name)
                    ));
                }
                let key = stored("equipment group key", inner.key())?;
                if loc.get(key).is_some() {
                    groups.expand_into(&inner.members, seen)?;
                    out.push(localise(loc, key, &[])?);
                } else {
                    path.push(inner.name.clone());
                    out.push(group(loc, groups, &inner.members, seen, path)?);
                    path.pop();
                }
            }
            None if !seen.iter().any(|known| known.eq_ignore_ascii_case(name)) => {
                seen.push(name.clone());
                out.push(localise(loc, stored("equipment group member", name)?, &[])?);
            }
            None => {}
        }
    }
    Ok(out.join(", "))
}

fn anonymous_group(loc: &Localisation, groups: Result<&Groups, String>, names: &[Vec<u8>]) -> Text {
    const KEY: &str = "none";
    if loc.get(KEY).is_some() {
        localise(loc, KEY, &[])
    } else {
        group(loc, groups?, names, &mut Vec::new(), &mut Vec::new())
    }
}

pub fn build(
    loc: &Localisation,
    equipment: Result<(&Database, &Groups), String>,
    kind: &RaidType,
    country_name: impl Fn(&str) -> Text,
    active_subunit: impl Fn(&str) -> Result<bool, String>,
) -> Lines {
    let mut lines = Vec::new();
    for requirement in &kind.unit_requirements {
        for req in &requirement.equipment {
            if req.types.is_empty() {
                continue;
            }
            let text = (|| {
                let types: Vec<Vec<u8>> = req
                    .types
                    .iter()
                    .map(|name| name.as_bytes().to_vec())
                    .collect();
                let name =
                    anonymous_group(loc, equipment.clone().map(|(_, groups)| groups), &types)?;
                let mut text = localise(
                    loc,
                    "raid_unit_requirements_equipment_header",
                    &[
                        ("EQUIPMENT", Arg::Text(&name)),
                        ("AMOUNT", Arg::Text(&value_limit(loc, req.min, req.max)?)),
                    ],
                )?;
                let mut groups = String::new();
                if !req.modules.is_empty() {
                    let (equipment, _) = equipment.clone()?;
                    for alternatives in &req.modules {
                        let mut modules = Vec::new();
                        for module in alternatives {
                            if let Some(found) = equipment.module(module) {
                                let found = stored("equipment module name", found)?;
                                modules.push(localise(
                                    loc,
                                    "raid_unit_requirements_module",
                                    &[("NAME", Arg::Text(&country_name(found)?))],
                                )?);
                            }
                        }
                        let separator = format!(" {} ", localise(loc, "OR", &[])?);
                        groups.push_str(&localise(
                            loc,
                            "raid_unit_requirements_module_group",
                            &[("LIST", Arg::Text(&modules.join(&separator)))],
                        )?);
                        ensure_newlines(&mut groups, 1);
                    }
                }
                if !groups.is_empty() {
                    ensure_newlines(&mut text, 1);
                    text.push_str(&localise(loc, "raid_unit_requirements_module_header", &[])?);
                    ensure_newlines(&mut text, 1);
                    text.push_str(&groups);
                }
                ensure_newlines(&mut text, 2);
                Ok(text)
            })();
            lines.push(("raid_unit_requirements_equipment_header".into(), text));
        }
        for req in &requirement.battalions {
            let text = (|| {
                if !active_subunit(&req.name)? {
                    return Ok(String::new());
                }
                let value = value_limit(loc, req.min, req.max)?;
                if value.is_empty() {
                    return Ok(value);
                }
                let mut text = localise(
                    loc,
                    "raid_unit_requirements_battalion",
                    &[
                        ("NAME", Arg::Text(&country_name(&req.name)?)),
                        ("LIMIT", Arg::Text(&value)),
                    ],
                )?;
                ensure_newlines(&mut text, 1);
                Ok(text)
            })();
            lines.push(("raid_unit_requirements_battalion".into(), text));
        }
    }
    lines
}
