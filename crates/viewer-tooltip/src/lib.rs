use std::collections::BTreeMap;

use viewer_native_gui::gui_resources::{self as gui_windows, GuiAssets};
use viewer_native_gui::native_gui;
use viewer_native_gui::sprites::Batch;

pub use viewer_native_gui::tooltip_state::{Explicit, HoverState, TooltipDefines, TooltipPosition};

fn authored_wrap_width(resources: &impl native_gui::Resources) -> Result<f32, native_gui::Refusal> {
    let element = resources
        .gui_type(native_gui::text_sprites::TOOLTIP)
        .or_else(|| resources.gui_type(b"defaultTextBox"))
        .ok_or_else(|| native_gui::Refusal {
            path: "ToolTip".into(),
            kind: native_gui::RefusalKind::NullRead,
            detail:
                "authored tooltip wrap width is unavailable: ToolTip and defaultTextBox are absent"
                    .into(),
        })?;
    match &element.fields {
        content_reader_gui::gui::native::Fields::TextSprite(text) => Ok(text.max_width as f32),
        _ => Err(native_gui::Refusal {
            path: element.path.clone(),
            kind: native_gui::RefusalKind::TypeConfusion,
            detail:
                "authored tooltip wrap width is unavailable: tooltip template is not a textBoxType"
                    .into(),
        }),
    }
}

pub fn draw<R: native_gui::Resources + native_gui::Sheets>(
    resources: &R,
    batch: &mut Batch,
    value: &str,
    point: TooltipPosition,
    extent: [f32; 2],
    defines: &TooltipDefines,
    time: f32,
) -> BTreeMap<String, usize> {
    let mut refused = BTreeMap::new();
    let wrap_width = match authored_wrap_width(resources) {
        Ok(width) => width,
        Err(why) => {
            gui_windows::count_refused(&mut refused, "ToolTip", &[why]);
            return refused;
        }
    };
    let layout = match native_gui::text_sprites::tooltip(resources, value, time, true) {
        Ok(layout) => layout,
        Err(why) => {
            gui_windows::count_refused(&mut refused, "ToolTip", &why);
            return refused;
        }
    };
    gui_windows::count_noted(&mut refused, "ToolTip", &layout.diagnostics);
    let at = point.placed(layout.size.map(|v| v as f32), extent, defines.offsets, wrap_width).map(|v| v as i32);
    batch.at_layer(viewer_native_gui::sprites::TOOLTIP_LAYER);
    if let Err(why) = native_gui::draw(&layout, at, resources, batch) {
        gui_windows::count_refused(&mut refused, "ToolTip", &[why]);
    }
    refused
}

fn draw_assets(
    resources: &GuiAssets<'_>,
    batch: &mut Batch,
    value: &str,
    point: TooltipPosition,
    extent: [f32; 2],
    defines: &TooltipDefines,
    time: f32,
) -> BTreeMap<String, usize> {
    draw(resources, batch, value, point, extent, defines, time)
}

pub fn install() {
    viewer_native_gui::tooltip_state::register_painter(draw_assets);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn naval_tooltip_width_uses_authored_fallback_and_counts_missing_or_wrong_types() {
        content_reader_script::test_game::enter();
        use viewer_native_gui::test_support::gui::{fixture, fixture_with};
        let read = content_reader_gui::gui::native::read;
        let fallback = fixture_with(read(
            br#"guiTypes={textBoxType={name=defaultTextBox maxWidth=375}}"#,
        ));
        assert_eq!(authored_wrap_width(&fallback).unwrap(), 375.);
        let preferred = fixture_with(read(
            br#"guiTypes={textBoxType={name=ToolTip maxWidth=500}
                textBoxType={name=defaultTextBox maxWidth=375}}"#,
        ));
        assert_eq!(authored_wrap_width(&preferred).unwrap(), 500.);
        let zero = fixture_with(read(br#"guiTypes={textBoxType={name=ToolTip maxWidth=0}}"#));
        assert_eq!(authored_wrap_width(&zero).unwrap(), 0.);

        let wrong = fixture_with(read(
            br#"guiTypes={containerWindowType={name=ToolTip size={width=500 height=20}}
                textBoxType={name=defaultTextBox maxWidth=375}}"#,
        ));
        for (resources, reason) in [
            (fixture(), "ToolTip and defaultTextBox are absent"),
            (wrong, "tooltip template is not a textBoxType"),
        ] {
            let mut batch = Batch::default();
            let refused = draw(
                &resources,
                &mut batch,
                "ship",
                TooltipPosition {
                    point: [700., 300.],
                    anchor: Some(Explicit::NavalWindow([600., 100., 900., 650.])),
                },
                [2400., 900.],
                &TooltipDefines {
                    offsets: [0; 4],
                    timing: [0.; 3],
                },
                0.,
            );
            assert_eq!(refused.len(), 1, "{refused:?}");
            let (text, count) = refused.first_key_value().unwrap();
            assert!(
                text.contains("authored tooltip wrap width is unavailable"),
                "{text}"
            );
            assert!(text.contains(reason), "{text}");
            assert_eq!(*count, 1);
            assert!(batch.quads.is_empty());
        }
    }
}
