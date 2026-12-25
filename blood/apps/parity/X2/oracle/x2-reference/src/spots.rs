use std::fmt::Write as _;

use app_base::chrome_host::CardPlace;
use app_base::x2::bits;
use app_ui::components::{AnchorRect, PopoverAlign, card_origin, outside_ring, popover_placement, tooltip_origin};
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use scene_style::{ChromeTooltipAlign, Mode, Scale, Theme, Tokens};

use crate::random::Random;

fn rect(r: &mut Random, x: f32, y: f32, most: f32) -> Rect {
    let high = if r.one_in(2) { most } else { 30.0 };
    Rect::from_min_size(pos2(r.length(x), r.length(y)), vec2(r.length(most), r.length(high)))
}

fn told(r: Rect) -> String {
    format!("{} {} {} {}", bits(r.min.x), bits(r.min.y), bits(r.max.x), bits(r.max.y))
}

pub fn spots(r: &mut Random, count: usize, out: &mut String) {
    let styles = [1.0, 1.25, 2.0].map(|scale| Tokens::resolve(Theme::built_in(Mode::Dark), Scale::new(scale).unwrap()).styles().chrome);
    for _ in 0..count {
        let which = r.below(3);
        let mut c = styles[which];
        let align = r.below(3);
        c.tooltip_align = [ChromeTooltipAlign::Cursor, ChromeTooltipAlign::Above, ChromeTooltipAlign::Below][align];
        let window = Rect::from_min_size(Pos2::ZERO, vec2(200.0 + r.length(1800.0), 150.0 + r.length(1000.0)));
        let size = vec2(r.length(420.0), r.length(300.0));
        let anchor = if r.one_in(12) { Rect::from_min_size(pos2(r.length(900.0), r.length(700.0)), Vec2::ZERO) } else { rect(r, window.width(), window.height(), 220.0) };
        let within = rect(r, window.width(), window.height(), 900.0).union(if r.one_in(3) { anchor } else { rect(r, 900.0, 600.0, 200.0) });
        let kind = r.below(5);
        let _ = write!(out, "a {kind} {which} {align} {} {} {} {}", told(window), bits(size.x), bits(size.y), told(anchor));
        let at = match kind {
            0 => {
                let side = r.below(3);
                let aside = r.one_in(2).then(|| r.length(window.width()));
                let _ = writeln!(out, " {side} {}", aside.map_or_else(|| "-".to_owned(), bits));
                popover_placement(&c, AnchorRect { rect: anchor, aside }, size, window, [PopoverAlign::Start, PopoverAlign::Centre, PopoverAlign::End][side])
            }
            1 => {
                let menu = r.one_in(2).then_some(within);
                let _ = writeln!(out, " {}", menu.map_or_else(|| "-".to_owned(), told));
                tooltip_origin(&c, anchor, menu, size, window)
            }
            _ => {
                let pointer = (!r.one_in(4)).then(|| if r.one_in(3) { pos2(r.length(window.width()), r.length(window.height())) } else { anchor.lerp_inside(vec2(r.between(-0.1, 1.1), r.between(-0.1, 1.1))) });
                let (band, beside) = (r.length(60.0), r.one_in(2));
                let label = r.one_in(2).then(|| rect(r, window.width(), window.height(), 90.0));
                let hole = rect(r, window.width(), window.height(), 200.0);
                let _ = write!(out, " {} {} {} ", told(within), bits(band), u8::from(beside));
                let _ = match pointer {
                    Some(p) => write!(out, "{} {}", bits(p.x), bits(p.y)),
                    None => write!(out, "- -"),
                };
                if kind == 4 {
                    let _ = writeln!(out, " {} {}", told(hole), label.map_or_else(|| "-".to_owned(), told));
                    outside_ring(&c, pointer, CardPlace { anchor, within, hole: Some(hole), label }, hole, size, window)
                } else {
                    let _ = writeln!(out, " -");
                    card_origin(&c, pointer, anchor, within, band, size, window, beside)
                }
            }
        };
        let _ = writeln!(out, "> {} {}", bits(at.x), bits(at.y));
    }
}
