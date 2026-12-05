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
    StaticPreset { id: "game-score:view=race", kind: "game-score", view: "race", title: "Game Score Race", category: "Overview", choices: &[] },
    StaticPreset { id: "game-score:view=lines", kind: "game-score", view: "lines", title: "Game Score: Lines Over Time", category: "Overview", choices: &[] },
    StaticPreset { id: "wars:view=countries", kind: "wars", view: "countries", title: "Wars by Country", category: "Diplomacy", choices: &[] },
    StaticPreset {
        id: "world-tension:values=recorded",
        kind: "world-tension",
        view: "tension",
        title: "World Tension Contributions",
        category: "Diplomacy",
        choices: &[("values", "recorded")],
    },
    StaticPreset { id: "world-tension:view=race", kind: "world-tension", view: "race", title: "World Tension: Contributions Race", category: "Diplomacy", choices: &[] },
    StaticPreset { id: "world-tension:view=lines", kind: "world-tension", view: "lines", title: "World Tension: Contributions Over Time", category: "Diplomacy", choices: &[] },
    StaticPreset { id: "world-tension:view=events", kind: "world-tension", view: "events", title: "World Tension: Threat Events", category: "Diplomacy", choices: &[] },
    StaticPreset { id: "faction-strength:view=lines", kind: "faction-strength", view: "lines", title: "Faction Strength Over Time", category: "Diplomacy", choices: &[] },
    StaticPreset {
        id: "faction-strength:measure=territory",
        kind: "faction-strength",
        view: "race",
        title: "Faction Territory",
        category: "Diplomacy",
        choices: &[("measure", "territory")],
    },
    StaticPreset { id: "factories:view=lines", kind: "factories", view: "lines", title: "Factories Over Time", category: "Economy", choices: &[] },
    StaticPreset { id: "factories:view=mix", kind: "factories", view: "mix", title: "Factories: By Type", category: "Economy", choices: &[] },
    StaticPreset { id: "equipment-produced:view=lines", kind: "equipment-produced", view: "lines", title: "Equipment Produced Over Time", category: "Economy", choices: &[] },
    StaticPreset {
        id: "production-spending:factories=dockyards",
        kind: "production-spending",
        view: "default",
        title: "Naval Production Spending",
        category: "Economy",
        choices: &[("factories", "dockyards")],
    },
    StaticPreset { id: "equipment-stockpile:view=time", kind: "equipment-stockpile", view: "time", title: "Stockpile Over Time", category: "Economy", choices: &[] },
    StaticPreset { id: "resource-balance:view=time", kind: "resource-balance", view: "time", title: "Resources Over Time", category: "Economy", choices: &[] },
    StaticPreset { id: "fuel-branches:view=time", kind: "fuel-branches", view: "time", title: "Fuel by Branch Over Time", category: "Economy", choices: &[] },
    StaticPreset { id: "international-market:view=requests", kind: "international-market", view: "requests", title: "Market Requests", category: "Economy", choices: &[] },
    StaticPreset { id: "international-market:view=inventory", kind: "international-market", view: "inventory", title: "Market Inventory", category: "Economy", choices: &[] },
    StaticPreset { id: "dockyard-spending:view=months", kind: "dockyard-spending", view: "months", title: "Dockyard Spending by Month", category: "Economy", choices: &[] },
    StaticPreset {
        id: "military-factory-spending:equipment=land",
        kind: "military-factory-spending",
        view: "parts",
        title: "Land Factory Spending",
        category: "Economy",
        choices: &[("equipment", "land")],
    },
    StaticPreset {
        id: "military-factory-spending:equipment=air,view=months",
        kind: "military-factory-spending",
        view: "months",
        title: "Air Factory Spending by Month",
        category: "Economy",
        choices: &[("equipment", "air")],
    },
    StaticPreset {
        id: "military-factory-spending:equipment=land,view=months",
        kind: "military-factory-spending",
        view: "months",
        title: "Land Factory Spending by Month",
        category: "Economy",
        choices: &[("equipment", "land")],
    },
    StaticPreset { id: "special-projects:view=history", kind: "special-projects", view: "history", title: "Special Project History", category: "Research", choices: &[] },
    StaticPreset { id: "nuclear-arsenal:view=lines", kind: "nuclear-arsenal", view: "lines", title: "Nuclear Arsenal Over Time", category: "Research", choices: &[] },
    StaticPreset { id: "nuclear-arsenal:view=mix", kind: "nuclear-arsenal", view: "mix", title: "Nuclear Arsenal: By Nuke Type", category: "Research", choices: &[] },
    StaticPreset { id: "army-size:view=lines", kind: "army-size", view: "lines", title: "Army Size Over Time", category: "Army", choices: &[] },
    StaticPreset { id: "army-size:view=mix", kind: "army-size", view: "mix", title: "Army Composition", category: "Army", choices: &[] },
    StaticPreset { id: "army-size:view=breakdown", kind: "army-size", view: "breakdown", title: "Army Breakdown", category: "Army", choices: &[] },
    StaticPreset { id: "general-career:view=dossier", kind: "general-career", view: "dossier", title: "General Career: Dossier", category: "Army", choices: &[] },
    StaticPreset { id: "division-equipment:view=template", kind: "division-equipment", view: "template", title: "Division Equipment by Template", category: "Army", choices: &[] },
    StaticPreset { id: "air-force-size:view=lines", kind: "air-force-size", view: "lines", title: "Air Force Size Over Time", category: "Air", choices: &[] },
    StaticPreset { id: "air-force-size:view=mix", kind: "air-force-size", view: "mix", title: "Air Force Size: By Type", category: "Air", choices: &[] },
    StaticPreset { id: "air-kills-losses:view=paired", kind: "air-kills-losses", view: "paired", title: "Air Kills & Losses: Paired Bars", category: "Air", choices: &[] },
    StaticPreset { id: "air-kills-losses:view=lines", kind: "air-kills-losses", view: "lines", title: "Air Kills & Losses Over Time", category: "Air", choices: &[] },
    StaticPreset { id: "air-kills-losses:view=breakdown", kind: "air-kills-losses", view: "breakdown", title: "Aircraft Loss Causes", category: "Air", choices: &[] },
    StaticPreset { id: "navy-size:view=lines", kind: "navy-size", view: "lines", title: "Navy Size Over Time", category: "Navy", choices: &[] },
    StaticPreset { id: "navy-size:view=mix", kind: "navy-size", view: "mix", title: "Navy Size: By Class", category: "Navy", choices: &[] },
    StaticPreset { id: "naval-losses:view=lines", kind: "naval-losses", view: "lines", title: "Naval Losses Over Time", category: "Navy", choices: &[] },
    StaticPreset { id: "naval-losses:view=mix", kind: "naval-losses", view: "mix", title: "Naval Losses: By Kind", category: "Navy", choices: &[] },
    StaticPreset { id: "generals:leaders=navy", kind: "generals", view: "default", title: "Admirals", category: "Navy", choices: &[("leaders", "navy")] },
    StaticPreset { id: "territory:view=lines", kind: "territory", view: "lines", title: "Territory Over Time", category: "Occupation", choices: &[] },
    StaticPreset { id: "territory:view=share", kind: "territory", view: "share", title: "Territory Share", category: "Occupation", choices: &[] },
    StaticPreset { id: "territory:rule=occupied", kind: "territory", view: "race", title: "Occupied Territory", category: "Occupation", choices: &[("rule", "occupied")] },
    StaticPreset { id: "territory:rule=occupied,view=lines", kind: "territory", view: "lines", title: "Occupied Territory Over Time", category: "Occupation", choices: &[("rule", "occupied")] },
    StaticPreset { id: "occupation-trend:view=race", kind: "occupation-trend", view: "race", title: "Occupation Trend Race", category: "Occupation", choices: &[] },
    StaticPreset { id: "occupation-trend:view=mix", kind: "occupation-trend", view: "mix", title: "Occupation Trend of One Country", category: "Occupation", choices: &[] },
    StaticPreset {
        id: "occupation-reserve-manpower:show=breakdown",
        kind: "occupation-reserve-manpower",
        view: "breakdown",
        title: "Occupation Reserve Manpower: Holder Breakdown",
        category: "Occupation",
        choices: &[],
    },
    StaticPreset { id: "decryption:who-reads-whom", kind: "decryption", view: "matrix", title: "Who Reads Whom", category: "Intelligence", choices: &[] },
    StaticPreset { id: "raid-tally:view=lines", kind: "raid-tally", view: "lines", title: "Raid Tally Over Time", category: "Intelligence", choices: &[] },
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
            _ => token.to_owned(),
        };
        presets.push(PresetEntry {
            id: PresetId(format!("idea-timeline:{token}")),
            view: ViewRef { kind: "idea-timeline".to_owned(), view: "default".to_owned() },
            title,
            category: "Politics".to_owned(),
            options: BTreeMap::from([("category".to_owned(), OptionValue::Row(Some(token.to_owned())))]),
        });
    }
    presets
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use app_state::layout::{OptionValue, PlacementId, PresetId};
    use app_state::pages::Pages;
    use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, IdeaCategories, IdeaCategory, IdeaSlot, LeaderTrait, Operation, TokenOf};

    use super::{STATIC_PRESETS, idea_category_presets};

    struct SyntheticIdeaDefs {
        categories: Vec<IdeaCategory>,
    }

    impl DefinitionSource for SyntheticIdeaDefs {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> {
            Ok(None)
        }

        fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }

        fn decision(&self, _: &str) -> Result<Option<Decision>, String> {
            Ok(None)
        }

        fn focus(&self, _: &str) -> Result<Option<Focus>, String> {
            Ok(None)
        }

        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> {
            Ok(None)
        }

        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> {
            Ok(None)
        }

        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> {
            Ok(None)
        }

        fn operation(&self, _: &str) -> Result<Option<Operation>, String> {
            Ok(None)
        }

        fn idea_categories(&self) -> Result<IdeaCategories, String> {
            Ok(IdeaCategories { categories: self.categories.clone(), gap: None })
        }

        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"synthetic-idea-presets");
        }
    }

    #[test]
    fn every_declared_preset_resolves_to_a_registered_view_and_valid_option_values() {
        let built = crate::catalogue::build();
        assert_eq!(built.presets.len(), STATIC_PRESETS.len());
        let mut seen = BTreeSet::new();
        for preset in &built.presets {
            assert!(seen.insert(preset.id.0.as_str()), "duplicate preset id {}", preset.id.0);
            assert!(!preset.title.trim().is_empty(), "preset {} has a title", preset.id.0);
            assert!(built.pages.iter().any(|page| page.label == preset.category), "preset {} targets a known category {}", preset.id.0, preset.category);

            let view = crate::catalogue::find(&preset.view).unwrap_or_else(|| panic!("preset {} targets registered view {}/{}", preset.id.0, preset.view.kind, preset.view.view));
            assert!(built.view(&preset.view).is_some(), "preset {} view is in the catalogue", preset.id.0);

            let placement = built.place_preset(preset, PlacementId(1), None).unwrap_or_else(|| panic!("preset {} options validate against {}/{}", preset.id.0, preset.view.kind, preset.view.view));
            assert_eq!(placement.title.as_deref(), Some(preset.title.as_str()));
            assert_eq!(built.unavailable(&placement), None, "preset {} placement is available", preset.id.0);
            assert!(preset.matches(&placement), "preset {} matches the placement it creates", preset.id.0);

            let resolved = crate::catalogue::options(view, &placement.options).unwrap_or_else(|why| panic!("preset {} options parse for view: {why}", preset.id.0));
            view.sources(&resolved).unwrap_or_else(|why| panic!("preset {} sources resolve: {why}", preset.id.0));
        }
    }

    #[test]
    fn idea_category_presets_read_from_the_recording_and_omit_missing_or_ineligible_categories() {
        assert!(idea_category_presets(&Definitions::default(), &dataset::Names::default()).is_empty(), "unopened definitions offer no vanilla idea presets");

        let slot = |token: &str| IdeaSlot { token: token.to_owned(), character: false, seats: 1 };
        let source = SyntheticIdeaDefs {
            categories: vec![
                IdeaCategory { token: "synth_statutes".to_owned(), kind: None, hidden: false, politics_tab: true, slots: vec![slot("synth_slot_a")] },
                IdeaCategory { token: "synth_hidden".to_owned(), kind: None, hidden: true, politics_tab: true, slots: vec![slot("synth_slot_b")] },
                IdeaCategory { token: "synth_off_tab".to_owned(), kind: None, hidden: false, politics_tab: false, slots: vec![slot("synth_slot_c")] },
                IdeaCategory { token: "synth_slotless".to_owned(), kind: None, hidden: false, politics_tab: true, slots: Vec::new() },
                IdeaCategory { token: "synth_council".to_owned(), kind: None, hidden: false, politics_tab: true, slots: vec![slot("synth_slot_d")] },
            ],
        };
        let definitions = Definitions::with_source(Arc::new(source));
        let mut names = dataset::Names::default();
        names.insert("synth_statutes", "Statutes & Charters");

        let presets = idea_category_presets(&definitions, &names);
        let ids: Vec<&str> = presets.iter().map(|preset| preset.id.0.as_str()).collect();
        assert_eq!(ids, ["idea-timeline:synth_statutes", "idea-timeline:synth_council"]);
        assert_eq!(presets[0].title, "Statutes & Charters");
        assert_eq!(presets[1].title, "synth_council", "an unlocalised category falls back to its token");
        assert!(presets.iter().all(|preset| preset.category == "Politics"));
        assert!(presets.iter().all(|preset| preset.id.0 != "idea-timeline:synth_absent"), "a category absent from the recording is not offered");

        let built = crate::catalogue::build();
        let view = crate::catalogue::find(&presets[0].view).expect("idea-timeline/default is registered");
        for preset in &presets {
            let placement = built.place_preset(preset, PlacementId(1), None).expect("dynamic idea preset validates");
            let token = preset.id.0.strip_prefix("idea-timeline:").unwrap();
            assert_eq!(placement.options.get("category"), Some(&OptionValue::Row(Some(token.to_owned()))));
            let resolved = crate::catalogue::options(view, &placement.options).expect("dynamic idea preset options parse");
            assert!(view.sources(&resolved).is_ok());
        }

        let mut pages = Pages::new(built, None);
        pages.set_recording_presets(presets);
        assert!(pages.catalogue().preset(&PresetId("idea-timeline:synth_statutes".into())).is_some());
        assert!(pages.catalogue().preset(&PresetId("idea-timeline:synth_absent".into())).is_none());

        let second_defs = Definitions::with_source(Arc::new(SyntheticIdeaDefs {
            categories: vec![IdeaCategory { token: "synth_council".to_owned(), kind: None, hidden: false, politics_tab: true, slots: vec![slot("synth_slot_d")] }],
        }));
        pages.set_recording_presets(idea_category_presets(&second_defs, &names));
        assert!(pages.catalogue().preset(&PresetId("idea-timeline:synth_statutes".into())).is_none(), "a category the new recording lacks is no longer offered");
        assert!(pages.catalogue().preset(&PresetId("idea-timeline:synth_council".into())).is_some());
    }
}
