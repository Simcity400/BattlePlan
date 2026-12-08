use std::collections::BTreeMap;

use viewer_native_gui::gui_resources::{self as gui_windows, GuiAssets};
use viewer_native_gui::native_gui;
use viewer_native_gui::sprites::Batch;

pub use viewer_native_gui::tooltip_state::{Explicit, HoverState, TooltipDefines, TooltipPosition};

fn position(point: [f32; 2], size: [f32; 2], extent: [f32; 2], offsets: [i32; 4]) -> [f32; 2] {
    let point = point.map(f32::trunc);
    let mut x = (point[0] + 21.0).max(offsets[0] as f32);
    let mut y = (point[1] + 24.0).max(offsets[1] as f32);
    if x > extent[0] - size[0] - offsets[2] as f32 {
        x = point[0] - size[0] - 20.0;
    }
    if y > extent[1] - size[1] - offsets[3] as f32 {
        y = point[1] - size[1] - 20.0;
    }
    [x.max(0.0), y.max(0.0)]
}

fn naval_ship_anchor(window: [f32; 4], pointer_x: f32, width: f32, screen_width: f32) -> [f32; 2] {
    let [x, y, w, _] = window.map(f32::trunc);
    let left = x - width;
    let right = x + w;
    let use_left =
        (pointer_x.trunc() < x + (w / 2.0).trunc() || screen_width <= right + width) && left > 0.0;
    [
        if use_left { left } else { right }.max(0.0),
        (y + 250.0).max(0.0),
    ]
}

fn placed(
    at: TooltipPosition,
    size: [f32; 2],
    extent: [f32; 2],
    offsets: [i32; 4],
    wrap_width: f32,
) -> [f32; 2] {
    let (mut at, below) = match at.anchor {
        None => return position(at.point, size, extent, offsets),
        Some(Explicit::NavalWindow(window)) => {
            (naval_ship_anchor(window, at.point[0], wrap_width, extent[0]), true)
        }
        Some(Explicit::At { at, below }) => (at, below),
    };
    if !below {
        at[1] -= size[1];
    }
    for axis in 0..2 {
        at[axis] = at[axis].max(offsets[axis] as f32);
        if at[axis] > extent[axis] - size[axis] - offsets[axis + 2] as f32 {
            at[axis] -= size[axis] + 20.0;
        }
        at[axis] = at[axis].max(0.0);
    }
    at
}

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
    let at = placed(
        point,
        layout.size.map(|v| v as f32),
        extent,
        defines.offsets,
        wrap_width,
    )
    .map(|v| v as i32);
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
    fn tooltip_edge_reversal_uses_the_pointer_and_twenty_pixel_gap() {
        assert_eq!(
            position([100.9, 200.1], [300.0, 80.0], [1000.0, 600.0], [0; 4]),
            [121.0, 224.0]
        );
        assert_eq!(
            position([900.0, 550.0], [300.0, 80.0], [1000.0, 600.0], [0; 4]),
            [580.0, 450.0]
        );
        assert_eq!(
            position([5.0, 5.0], [300.0, 80.0], [100.0, 50.0], [0; 4]),
            [0.0, 0.0]
        );
    }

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

    #[test]
    fn naval_ship_tooltip_anchors_to_the_free_window_side_at_y_plus_250() {
        let window = [600., 100., 900., 650.];
        assert_eq!(naval_ship_anchor(window, 700., 500., 2400.), [100., 350.]);
        assert_eq!(naval_ship_anchor(window, 1200., 500., 2400.), [1500., 350.]);
        assert_eq!(naval_ship_anchor(window, 1200., 500., 1800.), [100., 350.]);
        assert_eq!(
            naval_ship_anchor([500., -300., 900., 600.], 600., 500., 2400.),
            [1400., 0.]
        );
        let at = TooltipPosition {
            point: [700., 500.],
            anchor: Some(Explicit::NavalWindow(window)),
        };
        assert_eq!(
            placed(at, [420., 100.], [2400., 900.], [0; 4], 500.),
            [100., 350.]
        );
        assert_eq!(
            placed(at, [420., 700.], [2400., 900.], [0; 4], 500.),
            [100., 0.]
        );
        let right = TooltipPosition {
            point: [1200., 500.],
            ..at
        };
        assert_eq!(
            placed(right, [500., 100.], [2400., 900.], [0; 4], 500.),
            [1500., 350.]
        );
    }

    #[test]
    fn authored_anchor_takes_no_pointer_offset_and_flips_by_size_plus_twenty() {
        let at = |below| TooltipPosition {
            point: [1750., 1010.],
            anchor: Some(Explicit::At { at: [1542., 1000.], below }),
        };
        assert_eq!(placed(at(true), [300., 60.], [2400., 1100.], [0; 4], 500.), [1542., 1000.]);
        assert_eq!(placed(at(true), [300., 200.], [2400., 1100.], [0; 4], 500.), [1542., 780.]);
        assert_eq!(placed(at(true), [900., 60.], [2400., 1100.], [0; 4], 500.), [622., 1000.]);
        assert_eq!(placed(at(false), [300., 60.], [2400., 1100.], [0; 4], 500.), [1542., 940.]);
        assert_eq!(placed(at(false), [300., 60.], [2400., 1100.], [1600, 0, 0, 0], 500.), [1600., 940.]);
    }
}
