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
        id: "world-tension:values=recorded",
        kind: "world-tension",
        view: "tension",
        title: "World Tension Contributions",
        category: "Diplomacy",
        choices: &[("values", "recorded")],
    },
    StaticPreset {
        id: "faction-strength:measure=territory",
        kind: "faction-strength",
        view: "race",
        title: "Faction Territory",
        category: "Diplomacy",
        choices: &[("measure", "territory")],
    },
    StaticPreset {
        id: "production-spending:factories=dockyards",
        kind: "production-spending",
        view: "default",
        title: "Naval Production Spending",
        category: "Economy",
        choices: &[("factories", "dockyards")],
    },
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
        title: "Air Factory Spending Over Time",
        category: "Economy",
        choices: &[("equipment", "air")],
    },
    StaticPreset {
        id: "military-factory-spending:equipment=land,view=months",
        kind: "military-factory-spending",
        view: "months",
        title: "Land Factory Spending Over Time",
        category: "Economy",
        choices: &[("equipment", "land")],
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
            options: BTreeMap::from([("categories".to_owned(), OptionValue::Rows(vec![token.to_owned()]))]),
        });
    }
    presets
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use app_state::layout::{OptionValue, PlacementId, PresetId, ViewRef};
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
            assert!(!preset.options.is_empty(), "ready-made {} sets an option, since choosing a view is the catalogue's own control", preset.id.0);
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
    fn a_page_saved_from_a_retired_view_only_preset_still_loads_as_that_widget() {
        let built = crate::catalogue::build();
        let view = ViewRef { kind: "army-size".to_owned(), view: "lines".to_owned() };
        let mut retired = built.placement(&view, PlacementId(900), None).expect("army size has a lines view");
        retired.title = Some("Army Size Over Time".to_owned());
        assert!(built.presets.iter().all(|preset| preset.title != "Army Size Over Time"), "the view-only preset is gone");
        let mut document = built.document();
        let placements = std::mem::take(&mut document.pages[0].layouts[0].placements);
        document.pages[0].layouts[0].placements = app_state::layout::add(placements, retired.clone());
        let saved: app_state::layout::PagesDocument = serde_json::from_value(serde_json::to_value(&document).unwrap()).unwrap();
        let pages = Pages::new(built, Some(saved));
        let loaded = pages.document().pages[0].layout().placements.iter().find(|placement| placement.id == retired.id).expect("the saved widget loads with its page");
        assert_eq!((&loaded.view, &loaded.title, &loaded.options), (&retired.view, &retired.title, &retired.options));
        assert_eq!(pages.catalogue().unavailable(loaded), None, "it is an ordinary widget the dashboard can host");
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
            assert_eq!(placement.options.get("categories"), Some(&OptionValue::Rows(vec![token.to_owned()])));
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
