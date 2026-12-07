use crate::*;

fn hex(text: &str) -> Srgb8 {
    Srgb8::from_hex(text).unwrap()
}

const DESIGN_TOKENS: &str = include_str!("../../../design/tokens.json");
const DESIGN_STYLES: &str = include_str!("../../../design/family-styles.json");

#[test]
fn the_design_read_at_run_time_from_the_committed_sources_is_the_compiled_design() {
    use crate::generated::{BLUR, BUILT_IN_THEMES, COLOUR_SOURCES, DIVERGING, ELEVATIONS, MOTIONS, RESOLVE_ORDER, SEQUENTIAL, SEQUENTIAL_KEEP, SERIES, SPACE, STROKE, TYPE_SPECS};
    let design = crate::live::read(DESIGN_TOKENS, DESIGN_STYLES).unwrap();
    assert_eq!(design.stale(), &[] as &[String]);
    for mode in [Mode::Dark, Mode::Light] {
        let i = mode.index();
        assert_eq!(design.inputs[i], if mode == Mode::Dark { ThemeInputs::DARK } else { ThemeInputs::LIGHT });
        assert_eq!(design.sources[i], COLOUR_SOURCES[i], "{mode:?}");
        assert_eq!(design.order[i], RESOLVE_ORDER[i], "{mode:?}");
        assert_eq!((&design.series[i][..], &design.sequential[i][..], &design.diverging[i][..]), (&SERIES[i][..], &SEQUENTIAL[i][..], &DIVERGING[i][..]));
        assert_eq!(&design.built[i], Theme::built_in(mode), "{mode:?}");
    }
    assert_eq!(design.sequential_keep, SEQUENTIAL_KEEP);
    assert_eq!((design.type_specs, design.space, design.blur, design.stroke, design.elevations, design.motions), (TYPE_SPECS, SPACE, BLUR, STROKE, ELEVATIONS, MOTIONS));
    let sorted = |themes: &[BuiltInTheme]| -> Vec<(BuiltInTheme, [Vec<(ColourRole, Colour)>; 2])> {
        themes.iter().map(|theme| (BuiltInTheme { halves: theme.halves.map(|half| ThemeHalf { colours: &[], ..half }), ..*theme }, theme.halves.map(|half| {
            let mut colours = half.colours.to_vec();
            colours.sort_by_key(|&(role, _)| role as usize);
            colours
        }))).collect()
    };
    assert_eq!(sorted(design.themes), sorted(&BUILT_IN_THEMES), "a theme's colours are keyed by role, so only their order may differ");
    assert_eq!(design.appearance, Appearance::REFERENCE);
    assert_eq!(design.families, FamilyStyles::DESIGN);
}

#[test]
fn an_edited_design_reads_its_new_values_and_a_change_that_needs_a_rebuild_is_named() {
    let parse = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
    let (mut tokens, mut styles) = (parse(DESIGN_TOKENS), parse(DESIGN_STYLES));
    tokens["themeInputs"]["dark"]["accent"] = "#f0a05a".into();
    let radius = tokens["radius"].as_array_mut().unwrap().iter_mut().find(|entry| entry["role"] == "radius-panel").unwrap();
    radius["value"] = 24.into();
    tokens["glass"]["saturation"] = 1.5.into();
    tokens["themes"][1]["name"] = "Renamed".into();
    styles["frame"]["headerHeight"] = 50.into();
    let design = crate::live::read(&tokens.to_string(), &styles.to_string()).unwrap();
    assert_eq!(design.inputs[0].accent, hex("#f0a05a"));
    assert_ne!(design.built[0].colour().get(ColourRole::Accent), Theme::dark().colour().get(ColourRole::Accent), "the accent derives again");
    assert_eq!(design.themes[0].style.corners.radii.panel, 24.0);
    assert_eq!(design.families.frame.header_height, 50.0);
    assert_eq!(design.stale(), ["glass".to_owned(), format!("tokens.json themes.{}.name", BuiltInTheme::all()[1].id)], "glass and a theme's text are compiled in, so their change is named rather than lost");
    let refused = |styles: &serde_json::Value| crate::live::read(DESIGN_TOKENS, &styles.to_string()).err().unwrap_or_default();
    assert!(crate::live::read("{", DESIGN_STYLES).is_err_and(|why| why.starts_with("tokens.json:")));
    styles["frame"]["headerHeight"] = "tall".into();
    assert!(refused(&styles).contains("frame.headerHeight"), "{}", refused(&styles));
    styles["frame"]["headerHeight"] = 44.into();
    styles["frame"]["headerDepth"] = 2.into();
    assert!(refused(&styles).contains(crate::live::REBUILD), "{}", refused(&styles));
}
