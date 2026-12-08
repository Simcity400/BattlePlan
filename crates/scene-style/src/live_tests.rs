use crate::*;

fn hex(text: &str) -> Srgb8 {
    Srgb8::from_hex(text).unwrap()
}

const DESIGN_TOKENS: &str = include_str!("../../../design/tokens.json");
const DESIGN_STYLES: &str = include_str!("../../../design/family-styles.json");

#[test]
fn the_design_read_at_run_time_from_the_committed_sources_is_the_compiled_design() {
    use crate::generated::{
        BLUR, BUILT_IN_THEMES, COLOUR_SOURCES, CONTROL_DENSITY_SCALE, DIVERGING, ELEVATIONS, FOCUS_RING, FOLLOWERS, GLASS_FINISH, GLASS_SPECS, GRID, LENS, MOTIONS, RESOLVE_ORDER, SEQUENTIAL,
        SEQUENTIAL_KEEP, SERIES, SPACE, SPRING_OMEGA_SETTLE, STROKE, TYPE_MIN_SIZE, TYPE_SPECS,
    };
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
    assert_eq!((design.spring, design.followers, design.type_min_size, design.grid, design.control_density), (SPRING_OMEGA_SETTLE, FOLLOWERS, TYPE_MIN_SIZE, GRID, CONTROL_DENSITY_SCALE));
    assert_eq!((design.focus_ring, design.glass, design.glass_finish, design.lens), (FOCUS_RING, GLASS_SPECS, GLASS_FINISH, LENS));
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
    styles["frame"]["showIcon"] = false.into();
    styles["frame"]["controlsOrder"] = "time-view-country".into();
    styles["bars"]["valuePlacement"] = "inside".into();
    styles["chrome"]["tooltipAlign"] = "below".into();
    let design = crate::live::read(&tokens.to_string(), &styles.to_string()).unwrap();
    assert_eq!(design.inputs[0].accent, hex("#f0a05a"));
    assert_ne!(design.built[0].colour().get(ColourRole::Accent), Theme::dark().colour().get(ColourRole::Accent), "the accent derives again");
    assert_eq!(design.themes[0].style.corners.radii.panel, 24.0);
    assert_eq!(design.families.frame.header_height, 50.0);
    assert!(!design.families.frame.show_icon);
    assert_eq!(design.families.frame.controls_order, crate::FrameControlsOrder::TimeViewCountry);
    assert_eq!(design.families.bars.value_placement, crate::BarsValuePlacement::Inside);
    assert_eq!(design.families.chrome.tooltip_align, crate::ChromeTooltipAlign::Below);
    assert_eq!(design.themes[1].name, "Renamed");
    assert_eq!(design.stale(), ["glass.saturation"], "the gate measures with the compiled glass saturation, so its change is named rather than lost");
    let refused = |styles: &serde_json::Value| crate::live::read(DESIGN_TOKENS, &styles.to_string()).err().unwrap_or_default();
    assert!(crate::live::read("{", DESIGN_STYLES).is_err_and(|why| why.starts_with("tokens.json:")));
    styles["frame"]["headerHeight"] = "tall".into();
    assert!(refused(&styles).contains("frame.headerHeight"), "{}", refused(&styles));
    styles["frame"]["headerHeight"] = 44.into();
    styles["frame"]["showIcon"] = "yes".into();
    assert!(refused(&styles).contains("frame.showIcon"), "{}", refused(&styles));
    styles["frame"]["showIcon"] = true.into();
    styles["frame"]["controlsOrder"] = "sideways".into();
    assert!(refused(&styles).contains("frame.controlsOrder"), "{}", refused(&styles));
    styles["frame"]["controlsOrder"] = "country-view-time".into();
    styles["frame"]["headerDepth"] = 2.into();
    assert!(refused(&styles).contains(crate::live::REBUILD), "{}", refused(&styles));
}

#[test]
fn the_sections_read_live_follow_an_edit_and_what_the_gate_measures_stays_compiled() {
    let parse = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
    let mut tokens = parse(DESIGN_TOKENS);
    tokens["grid"]["row"] = 30.into();
    tokens["typeMinSize"] = 11.into();
    tokens["controlDensity"]["choice"] = "compact".into();
    tokens["focusRing"]["offset"] = 3.into();
    tokens["focusRing"]["colour"] = "accent".into();
    tokens["spring"]["omegaSettle"] = 6.5.into();
    tokens["followers"][3]["settleMs"] = 260.into();
    tokens["glass"]["surfaces"]["overlay"]["rim"] = 0.4.into();
    tokens["glass"]["surfaces"]["panel"]["tint"] = "glass-overlay".into();
    tokens["glass"]["grain"] = 1.into();
    tokens["lens"]["bevel"]["min"] = 6.into();
    tokens["lens"]["faces"]["plain"]["fill"] = "lens-tint".into();
    tokens["themes"][0]["style"]["fonts"]["titles"] = "Source Serif 4".into();
    let design = crate::live::read(&tokens.to_string(), DESIGN_STYLES).unwrap();
    assert_eq!((design.grid.row, design.type_min_size, design.control_density, design.focus_ring.offset, design.spring), (30.0, 11.0, 0.85, 3.0, 6.5));
    assert_eq!((design.followers.bar_follower.settle_ms, design.glass[GlassSurface::Overlay as usize].rim, design.glass_finish.grain, design.lens.bevel.min), (260, 0.4, 1.0, 6.0));
    assert_eq!(design.themes[0].fonts.titles, "Source Serif 4");
    assert_eq!((design.focus_ring.colour, design.glass[GlassSurface::Panel as usize].tint, design.lens.faces[0].fill), (ColourRole::FocusRing, ColourRole::GlassPanel, ColourRole::LensFill), "the gate's inputs keep their compiled roles");
    assert_eq!(design.stale(), ["focusRing.colour", "glass.surfaces.panel.tint", "lens.faces.plain.fill"]);
    tokens["glass"]["surfaces"]["frosted"] = tokens["glass"]["surfaces"]["overlay"].clone();
    assert!(crate::live::read(&tokens.to_string(), DESIGN_STYLES).is_err_and(|why| why.contains("frosted") && why.contains(crate::live::REBUILD)));
    let mut tokens = parse(DESIGN_TOKENS);
    tokens["followers"][0]["minMs"] = "slow".into();
    assert!(crate::live::read(&tokens.to_string(), DESIGN_STYLES).is_err_and(|why| why.contains("followers.rank-follower.minMs")));
}
