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
    StaticPreset { id: "navy-size:grouping=class,view=mix", kind: "navy-size", view: "mix", title: "Fleet By Class", category: "Navy", choices: &[("grouping", "class")] },
    StaticPreset { id: "navy-size:grouping=type,view=mix", kind: "navy-size", view: "mix", title: "Fleet By Role", category: "Navy", choices: &[("grouping", "type")] },
    StaticPreset { id: "naval-losses:kind=ships,attribution=sunkBy,view=lines", kind: "naval-losses", view: "lines", title: "Ships Sunk By Country", category: "Navy", choices: &[("kind", "ships"), ("attribution", "sunkBy")] },
    StaticPreset { id: "naval-losses:kind=ships,attribution=lost,view=lines", kind: "naval-losses", view: "lines", title: "Ships Lost By Country", category: "Navy", choices: &[("kind", "ships"), ("attribution", "lost")] },
    StaticPreset { id: "naval-losses:attribution=sunkBy,view=mix", kind: "naval-losses", view: "mix", title: "Sunk By Type", category: "Navy", choices: &[("attribution", "sunkBy")] },
    StaticPreset { id: "naval-losses:attribution=lost,view=mix", kind: "naval-losses", view: "mix", title: "Lost By Type", category: "Navy", choices: &[("attribution", "lost")] },
    StaticPreset { id: "naval-losses:kind=convoys,attribution=sunkBy,view=race", kind: "naval-losses", view: "race", title: "Convoys Sunk", category: "Navy", choices: &[("kind", "convoys"), ("attribution", "sunkBy")] },
    StaticPreset { id: "naval-losses:kind=convoys,attribution=lost,view=lines", kind: "naval-losses", view: "lines", title: "Convoys Lost", category: "Navy", choices: &[("kind", "convoys"), ("attribution", "lost")] },
    StaticPreset { id: "research:groupBy=category,view=summary", kind: "research", view: "summary", title: "Research By Category", category: "Research", choices: &[("groupBy", "category")] },
    StaticPreset { id: "research:groupBy=slot,view=summary", kind: "research", view: "summary", title: "Research By Slot", category: "Research", choices: &[("groupBy", "slot")] },
    StaticPreset { id: "agency-comparison:rank=defense", kind: "agency-comparison", view: "default", title: "Counter-Intelligence", category: "Intelligence", choices: &[("rank", "defense")] },
    StaticPreset { id: "agency-comparison:rank=active", kind: "agency-comparison", view: "default", title: "Active Operatives", category: "Intelligence", choices: &[("rank", "active")] },
    StaticPreset { id: "espionage-log:role=owner", kind: "espionage-log", view: "default", title: "Outgoing Operations", category: "Intelligence", choices: &[("role", "owner")] },
    StaticPreset { id: "espionage-log:role=target", kind: "espionage-log", view: "default", title: "Incoming Operations", category: "Intelligence", choices: &[("role", "target")] },
    StaticPreset { id: "intel-network-coverage:measure=covered,basis=controlled", kind: "intel-network-coverage", view: "default", title: "Controlled States Covered", category: "Intelligence", choices: &[("measure", "covered"), ("basis", "controlled")] },
    StaticPreset { id: "intel-network-coverage:measure=covered,basis=core", kind: "intel-network-coverage", view: "default", title: "Core States Covered", category: "Intelligence", choices: &[("measure", "covered"), ("basis", "core")] },
    StaticPreset { id: "raid-tally:count=both,view=race", kind: "raid-tally", view: "race", title: "Raid Results", category: "Intelligence", choices: &[("count", "both")] },
    StaticPreset { id: "raid-tally:count=succeeded,view=race", kind: "raid-tally", view: "race", title: "Successful Raids", category: "Intelligence", choices: &[("count", "succeeded")] },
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
    StaticPreset { id: "territory:rule=occupied,view=lines", kind: "territory", view: "lines", title: "Foreign States Controlled", category: "Occupation", choices: &[("rule", "occupied"), ("measure", "states")] },
    StaticPreset { id: "occupation-trend:measure=both,view=mix", kind: "occupation-trend", view: "mix", title: "Resistance & Compliance", category: "Occupation", choices: &[("measure", "both")] },
    StaticPreset {
        id: "faction-strength:measure=territory,territoryMeasure=victoryPoints,rule=controlled,view=lines",
        kind: "faction-strength",
        view: "lines",
        title: "Victory Points By Faction",
        category: "Occupation",
        choices: &[("measure", "territory"), ("territoryMeasure", "victoryPoints"), ("rule", "controlled")],
    },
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
