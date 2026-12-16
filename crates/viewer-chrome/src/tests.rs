use egui::{Color32, Pos2, Rect, Vec2};
use viewer_runtime::map_frame::{Card, Diagnostics, Hud, Key, Look, Notices, Pill, Row};

fn painted(rect: Rect, paint: impl FnMut(&mut egui::Ui)) -> Vec<egui::epaint::ClippedShape> {
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, paint);
    output.textures_delta.clear();
    output.shapes
}

fn text_colour(shapes: &[egui::epaint::ClippedShape], wanted: &str) -> Option<Color32> {
    shapes.iter().find_map(|clipped| match &clipped.shape {
        egui::Shape::Text(text) if text.galley.job.text == wanted => text.galley.job.sections.first().map(|section| section.format.color),
        _ => None,
    })
}

fn warning_hud() -> Hud {
    Hud {
        marker: None,
        pill: Some(Pill { text: "Third Person · Figure Not Drawn".into(), warning: true, alpha: 1.0 }),
        card: Some(Card {
            title: "Walk".into(),
            subtitle: "· Third Person · Figure Not Drawn".into(),
            metric: Some("Size ×1.0".into()),
            warn: true,
            rows: vec![Row { keys: vec![Key::Cap("W".into()), Key::Note("Hold".into())], label: "Move".into() }],
        }),
    }
}

#[test]
fn the_warning_list_and_notices_read_the_looks_warning_ink() {
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 360.0));
    let look = Look::default();
    let notices = Notices {
        loading: false,
        diagnostics: Some(Diagnostics {
            warned: vec![("Partial recording:".into(), "synthetic gap".into())],
            software: None,
            lines: Vec::new(),
            warnings: vec!["synthetic warning".into()],
            open: true,
        }),
    };
    let shapes = painted(rect, |ui| {
        crate::notices::show(ui, rect, 1.0, &look, &notices);
    });
    assert_eq!(text_colour(&shapes, "Partial recording:"), Some(look.warning_ink));
    assert_eq!(text_colour(&shapes, "synthetic warning"), Some(look.warning_ink), "the opened list shows each warning");
}

#[test]
fn hud_warning_pill_and_card_read_semantic_roles_and_stay_legible_over_land_and_water() {
    let composite = |fg: Color32, bg: [u8; 3]| -> scene_style::Srgb8 {
        let [r, g, b, a] = fg.to_srgba_unmultiplied();
        let alpha = f32::from(a) / 255.0;
        let mix = |f: u8, back: u8| (f32::from(f) * alpha + f32::from(back) * (1.0 - alpha)).round().clamp(0.0, 255.0) as u8;
        scene_style::Srgb8::new(mix(r, bg[0]), mix(g, bg[1]), mix(b, bg[2]))
    };
    let to_srgb = |c: Color32| {
        let [r, g, b, _] = c.to_srgba_unmultiplied();
        scene_style::Srgb8::new(r, g, b)
    };
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 360.0));
    let scale = scene_style::Scale::new(1.0).unwrap();
    let styles = scene_style::FamilyStyles::at(scale);
    let hud = warning_hud();
    for (mode, suffix) in [(scene_style::Mode::Dark, "dark"), (scene_style::Mode::Light, "light")] {
        let tokens = scene_style::Tokens::resolve(scene_style::Theme::built_in(mode), scale);
        let look = Look::from_theme(&tokens, &styles, false);
        let notices = Notices { loading: false, diagnostics: Some(Diagnostics { warned: vec![("Partial recording:".into(), String::new())], software: None, lines: Vec::new(), warnings: Vec::new(), open: false }) };
        let shapes = painted(rect, |ui| {
            crate::notices::show(ui, rect, 1.0, &look, &notices);
            crate::hud::paint(ui, rect, 1.0, &hud, &look);
        });
        let dots: Vec<Color32> = shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Circle(circle) if circle.fill != Color32::TRANSPARENT => Some(circle.fill),
                _ => None,
            })
            .collect();
        assert_eq!(dots.len(), 2, "{suffix}: both the warning pill and card draw a warning dot: {dots:?}");
        assert!(dots.iter().all(|&col| col == look.warning_mark), "{suffix}: warning dots use the warning role {:?}, got {dots:?}", look.warning_mark);
        let plates = shapes.iter().filter(|clipped| matches!(&clipped.shape, egui::Shape::Rect(shape) if shape.fill == look.plate)).count();
        assert!(plates >= 3, "{suffix}: overlay, pill and card plates use the overlay plate {:?}", look.plate);
        assert_eq!(text_colour(&shapes, "Partial recording:"), Some(look.warning_ink), "{suffix}: map overlay warning text follows text-warning");
        for (surface, bg) in [("land", [255, 255, 255]), ("water", [0, 0, 0])] {
            let plate = composite(look.plate, bg);
            let primary = scene_style::contrast_ratio(to_srgb(look.ink), plate);
            let quiet = scene_style::contrast_ratio(to_srgb(look.quiet_ink), plate);
            let warn_text = scene_style::contrast_ratio(to_srgb(look.warning_ink), plate);
            let warn_dot = scene_style::contrast_ratio(to_srgb(look.warning_mark), plate);
            assert!(primary >= 4.5, "{suffix}/{surface}: primary ink contrast {primary:.2} < 4.5");
            assert!(quiet >= 4.5, "{suffix}/{surface}: quiet ink contrast {quiet:.2} < 4.5");
            assert!(warn_text >= 4.5, "{suffix}/{surface}: warning text contrast {warn_text:.2} < 4.5");
            assert!(warn_dot >= 3.0, "{suffix}/{surface}: warning dot contrast {warn_dot:.2} < 3.0");
        }
    }
}

#[test]
fn an_exported_frames_date_stamp_rests_below_its_unverified_banner() {
    let look = viewer_runtime::export_marks::Look::default();
    let size = [1920, 1080];
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
    let ctx = egui::Context::default();
    let fills = |unverified: Option<&str>| {
        let marks = viewer_runtime::export_marks::Marks::Plates { look: &look, size, scale: 1.0, unverified, date: Some("01 September 1939 · 12:00"), cut: None };
        let mut output = crate::export::paint(&ctx, egui::RawInput { screen_rect: Some(rect), ..Default::default() }, &marks);
        output.textures_delta.clear();
        let fill = |colour: Color32| output.shapes.iter().find_map(|clipped| match &clipped.shape {
            egui::Shape::Rect(shape) if shape.fill == colour => Some(shape.rect),
            _ => None,
        });
        (fill(look.banner), fill(look.plate).expect("the date stamp's plate is drawn"))
    };
    let (banner, stamp) = fills(Some("synthetic mod"));
    let banner = banner.expect("the banner is drawn");
    assert!(stamp.top() > banner.bottom(), "the stamp {stamp:?} clears the banner {banner:?}");
    let (none, alone) = fills(None);
    assert!(none.is_none());
    assert!(alone.top() < banner.bottom(), "without a banner the stamp keeps its corner");
}
