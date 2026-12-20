use content_reader_layers::{GatheredContent, ResolvedLayers};
use content_reader_map::scripted_map_modes::LayerType;
use std::{collections::BTreeSet, io};

#[derive(serde::Serialize)]
pub struct Demand {
    victory_point: bool,
    pub sharing_roster: bool,
    all_controllers: bool,
    controller_states: BTreeSet<u32>,
}

pub fn capture(content: &GatheredContent) -> io::Result<Demand> {
    let language = content
        .language
        .strip_prefix("l_")
        .unwrap_or(&content.language);
    match read(&content.layers, language) {
        Ok(demand) => Ok(demand),
        Err(error) if !content.withheld.is_empty() => {
            println!(
                "Scripted map modes are captured in full, since a withheld mod keeps what they need from being read: {error}"
            );
            Ok(Demand {
                victory_point: true,
                sharing_roster: true,
                all_controllers: true,
                controller_states: BTreeSet::new(),
            })
        }
        Err(error) => Err(io::Error::other(format!(
            "scripted map capture demand: {error}"
        ))),
    }
}

fn reaches_sharing(
    items: &[content_reader_parser::parser::Item],
    templates: &content_reader_script::scripted_trigger_grammar::ScriptedTriggers,
    visited: &mut BTreeSet<Vec<u8>>,
) -> bool {
    items.iter().any(|item| {
        if item.keyword_is("is_in_tech_sharing_group") {
            return true;
        }
        let key = item.key.as_deref().unwrap_or_default();
        if key.contains(&b'$') {
            return true;
        }
        if item
            .value
            .items()
            .is_some_and(|body| reaches_sharing(body, templates, visited))
        {
            return true;
        }
        let folded = key.to_ascii_lowercase();
        if !visited.insert(folded.clone()) {
            return false;
        }
        templates
            .templates
            .get(&folded)
            .and_then(|entry| entry.body.as_ref().ok())
            .is_some_and(|body| reaches_sharing(body, templates, visited))
    })
}

fn read(layers: &ResolvedLayers, language: &str) -> io::Result<Demand> {
    let modes = content_reader_map::scripted_map_modes::read(layers)?;
    let templates = if modes.modes.is_empty() {
        Default::default()
    } else {
        content_reader_key_names::scripted_triggers::read(
            layers,
            content_reader_defines::defines::read,
        )?
    };
    let mut sharing_roster = false;
    let mut all_controllers = false;
    let mut controller_states = BTreeSet::new();
    for mode in &modes.modes {
        for layer in [&mode.bottom, &mode.top] {
            sharing_roster |= reaches_sharing(&layer.color, &templates, &mut BTreeSet::new());
            if let Some(targets) = &layer.targets {
                sharing_roster |= reaches_sharing(targets, &templates, &mut BTreeSet::new());
            }
            if layer.kind != LayerType::StateController {
                continue;
            }
            let Some(block) = layer.targets.as_ref().filter(|block| !block.is_empty()) else {
                all_controllers = true;
                continue;
            };
            let targets = content_reader_politics::country_scorers::script_targets(block);
            if !targets.arrays.is_empty() {
                all_controllers = true;
            }
            for target in targets.targets {
                match std::str::from_utf8(&target)
                    .ok()
                    .and_then(|text| text.parse::<u32>().ok())
                {
                    Some(id) if id > 0 => {
                        controller_states.insert(id);
                    }
                    Some(0) => {}
                    _ => all_controllers = true,
                }
            }
        }
    }
    let mut victory_point = false;
    if !modes.modes.is_empty() {
        let localisation = content_reader_localisation::localisation::read(layers, language)?;
        let scripted = content_reader_scripted_localisation::scripted_localisation::names(
            layers,
            &content_reader_key_names::key_name_products::key_names_source(
                content_reader_defines::defines::read,
            ),
        )?;
        let mut pending = modes
            .modes
            .iter()
            .flat_map(|mode| {
                [
                    format!("{}_tooltip", mode.name),
                    format!("{}_tooltip_delayed", mode.name),
                ]
            })
            .collect::<Vec<_>>();
        let mut visited = BTreeSet::new();
        while let Some(key) = pending.pop() {
            if !visited.insert(key.clone()) {
                continue;
            }
            if let Some(text) = localisation.get(&key) {
                let expanded = localisation.localise(key.as_bytes()).ok();
                let text = expanded.as_deref().unwrap_or(&text);
                let mut rest = text;
                while let Some(at) = rest.find('$') {
                    rest = &rest[at + 1..];
                    let Some(end) = rest.find('$') else {
                        break;
                    };
                    pending.push(rest[..end].split('|').next().unwrap_or_default().to_owned());
                    rest = &rest[end + 1..];
                }
                let mut rest = text;
                while let Some(at) = rest.find('[') {
                    rest = &rest[at + 1..];
                    let Some(end) = rest.find(']') else {
                        break;
                    };
                    let property = rest[..end]
                        .split('|')
                        .next()
                        .unwrap_or_default()
                        .rsplit('.')
                        .next()
                        .unwrap_or_default();
                    if property.eq_ignore_ascii_case("GetCapitalVictoryPointName") {
                        victory_point = true;
                    }
                    pending.push(property.to_owned());
                    rest = &rest[end + 1..];
                }
            }
            if let Some(entry) = scripted.entries.get(key.as_bytes()) {
                for text in &entry.texts {
                    sharing_roster |=
                        reaches_sharing(&text.trigger.items(), &templates, &mut BTreeSet::new());
                    use content_reader_scripted_localisation::scripted_localisation::TextValue;
                    match &text.value {
                        Some(TextValue::Key(key)) => {
                            pending.push(String::from_utf8_lossy(key).into_owned())
                        }
                        Some(TextValue::RandomList(list)) => pending.extend(
                            list.members
                                .iter()
                                .map(|member| String::from_utf8_lossy(&member.key).into_owned()),
                        ),
                        None => {}
                    }
                }
            }
        }
    }
    Ok(Demand {
        victory_point,
        sharing_roster,
        all_controllers,
        controller_states,
    })
}
