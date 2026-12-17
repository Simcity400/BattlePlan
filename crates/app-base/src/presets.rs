use std::collections::{BTreeMap, BTreeSet};

use app_state::layout::{OptionValue, PresetEntry, PresetId, ViewRef};

struct StaticPreset {
    id: &'static str,
    kind: &'static str,
    view: &'static str,
    title: &'static str,
    category: &'static str,
    choices: &'static [(&'static str, &'static str)],
}

const STATIC_PRESETS: &[StaticPreset] = &[
    StaticPreset {
        id: "faction-strength:measure=territory",
        kind: "faction-strength",
        view: "race",
        title: "Faction Territory",
        category: "Diplomacy",
        choices: &[("measure", "territory")],
    },
    StaticPreset {
        id: "military-factory-spending:scope=land",
        kind: "military-factory-spending",
        view: "parts",
        title: "Land Factory Spending",
        category: "Economy",
        choices: &[("scope", "land")],
    },
    StaticPreset {
        id: "military-factory-spending:scope=air,view=months",
        kind: "military-factory-spending",
        view: "months",
        title: "Air Factory Spending Over Time",
        category: "Economy",
        choices: &[("scope", "air")],
    },
    StaticPreset {
        id: "military-factory-spending:scope=land,view=months",
        kind: "military-factory-spending",
        view: "months",
        title: "Land Factory Spending Over Time",
        category: "Economy",
        choices: &[("scope", "land")],
    },
    StaticPreset { id: "generals:leaders=navy", kind: "generals", view: "default", title: "Admirals", category: "Navy", choices: &[("leaders", "navy")] },
    StaticPreset { id: "territory:rule=occupied", kind: "territory", view: "race", title: "Occupied Territory", category: "Occupation", choices: &[("rule", "occupied")] },
    StaticPreset { id: "territory:rule=occupied,view=lines", kind: "territory", view: "lines", title: "Occupied Territory Over Time", category: "Occupation", choices: &[("rule", "occupied")] },
    StaticPreset {
        id: "intel-network-coverage:measure=strength",
        kind: "intel-network-coverage",
        view: "default",
        title: "Intel Network Coverage: Strength",
        category: "Intelligence",
        choices: &[("measure", "strength")],
    },
    StaticPreset {
        id: "intel-network-coverage:measure=strongest",
        kind: "intel-network-coverage",
        view: "default",
        title: "Intel Network Coverage: Strongest State",
        category: "Intelligence",
        choices: &[("measure", "strongest")],
    },
];

pub fn static_presets() -> Vec<PresetEntry> {
    STATIC_PRESETS
        .iter()
        .map(|preset| PresetEntry {
            id: PresetId(preset.id.to_owned()),
            view: ViewRef { kind: preset.kind.to_owned(), view: preset.view.to_owned() },
            title: preset.title.to_owned(),
            category: preset.category.to_owned(),
            options: preset.choices.iter().map(|&(name, value)| (name.to_owned(), OptionValue::Choice(value.to_owned()))).collect(),
            recorded: false,
        })
        .collect()
}

pub fn idea_category_presets(definitions: &dataset::definitions::Definitions, names: &dataset::Names) -> Vec<PresetEntry> {
    let Ok(categories) = definitions.idea_categories() else {
        return Vec::new();
    };
    let mut presets = Vec::new();
    let mut seen = BTreeSet::new();
    for category in categories.categories.iter().filter(|cat| cat.politics_tab && !cat.hidden && !cat.slots.is_empty()) {
        let token = category.token.trim();
        if token.is_empty() || !seen.insert(token) {
            continue;
        }
        let title = match names.get(token) {
            Ok(Some(name)) if !name.trim().is_empty() => name.trim().to_owned(),
            _ if names.is_withheld(token) => dataset::WITHHELD_LABEL.to_owned(),
            _ => token.to_owned(),
        };
        presets.push(PresetEntry {
            id: PresetId(format!("idea-timeline:{token}")),
            view: ViewRef { kind: "idea-timeline".to_owned(), view: "default".to_owned() },
            title,
            category: "Politics".to_owned(),
            options: BTreeMap::from([("categories".to_owned(), OptionValue::Rows(vec![token.to_owned()]))]),
            recorded: true,
        });
    }
    presets
}
