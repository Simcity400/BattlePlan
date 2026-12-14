use std::hash::Hash;

use scene_marks::{Color, Key, Node, Point, Rect, RectStyle, Role, ShapedText};
use scene_style::{RadiusRole, TypeRole};

use crate::ctx::{Ctx, baseline};
use crate::out::Out;
use crate::tooltip::{PAIR, TipRow, Tone, Tooltip};

enum Mark {
    Text(ShapedText, Point, Color),
    Art(Rect, crate::Art),
    Swatch(Rect, crate::tooltip::Swatch),
    Rule(f32, Option<(f32, f32)>),
}

#[derive(Default)]
struct Laid {
    marks: Vec<Mark>,
    bottom: f32,
    right: f32,
}

fn lines(text: &str, role: TypeRole, width: f32, most: usize, cx: &Ctx<'_>) -> Vec<ShapedText> {
    let whole = cx.shape(text, role, None);
    if whole.width <= width {
        return vec![whole];
    }
    let wrapped = cx.wrap_within(text, role, width, most);
    if wrapped.is_empty() { vec![cx.shape(text, role, Some(width))] } else { wrapped }
}

fn column(laid: &mut Laid, shaped: Vec<ShapedText>, x: impl Fn(&ShapedText) -> f32, top: f32, role: TypeRole, ink: Color, cx: &Ctx<'_>) -> f32 {
    let line = cx.ty(role).line_height;
    let mut y = top;
    for text in shaped {
        let at = Point::new(x(&text).round(), baseline(y, line, &text));
        laid.marks.push(Mark::Text(text, at, ink));
        y += line;
    }
    y
}

fn row(laid: &mut Laid, tip: &Tooltip, row: &TipRow, (x0, x1): (f32, f32), top: f32, cx: &Ctx<'_>) -> f32 {
    let d = &cx.styles.details;
    let mut lead = x0 + if row.indent { d.indent } else { 0.0 };
    let line = cx.ty(d.label_font).line_height;
    if let Some(sample) = row.swatch {
        laid.marks.push(Mark::Swatch(Rect::from_size(lead, (top + f32::midpoint(line, -d.swatch_size)).round(), d.swatch_size, d.swatch_size), sample));
        lead += d.swatch_size + d.mark_gap;
    }
    let art_at = |x: f32| Rect::from_size(x, (top + f32::midpoint(line, -d.row_art_height)).round(), d.row_art_width, d.row_art_height);
    let pair = match (&row.art, &row.pair_art, &row.pair) {
        (Some(from), Some(to), Some(crate::tooltip::Pair { from: a, to: b })) => Some((from, cx.shape(a, d.label_font, None), cx.shape(PAIR.trim(), d.label_font, None), to, cx.shape(b, d.label_font, None))),
        _ => None,
    };
    let paired = pair.as_ref().map(|(_, a, arrow, _, b)| [d.row_art_width, a.width, arrow.width, d.row_art_width, b.width]).map(|widths| widths.iter().sum::<f32>() + d.mark_gap * (widths.len() - 1) as f32).filter(|&w| w <= x1 - lead);
    if let Some(art) = row.art.as_ref().filter(|_| paired.is_none()) {
        laid.marks.push(Mark::Art(art_at(lead), art.clone()));
        lead += d.row_art_width + d.mark_gap;
    }
    let room = (x1 - lead).max(0.0);
    let (text, missing) = row.value.printed();
    let (value_role, value_ink) = match row.tone {
        _ if missing => (d.label_font, d.label_ink),
        Tone::Muted => (d.label_font, d.label_ink),
        Tone::Positive => (d.value_font, d.positive_ink),
        Tone::Negative => (d.value_font, d.negative_ink),
        Tone::Default => (d.value_font, d.value_ink),
    };
    let label_ink = cx.ink(if row.strong { d.value_ink } else { d.label_ink });
    let hour = tip.row_hour(row).map(crate::date::format_date_time);
    let right = |t: &ShapedText| x1 - t.width;
    let mut bottom = if let (Some((from, a, arrow, to, b)), Some(width)) = (pair, paired) {
        let mut x = lead;
        laid.marks.push(Mark::Art(art_at(x), from.clone()));
        x += d.row_art_width + d.mark_gap;
        for (t, ink) in [(a, label_ink), (arrow, cx.ink(d.sub_ink))] {
            let (w, at) = (t.width, Point::new(x.round(), baseline(top, line, &t)));
            laid.marks.push(Mark::Text(t, at, ink));
            x += w + d.mark_gap;
        }
        laid.marks.push(Mark::Art(art_at(x), to.clone()));
        x += d.row_art_width + d.mark_gap;
        let at = Point::new(x.round(), baseline(top, line, &b));
        laid.marks.push(Mark::Text(b, at, label_ink));
        let value = cx.shape(&text, value_role, None);
        if text.is_empty() {
            top + line
        } else if width + d.value_gap + value.width <= room {
            column(laid, vec![value], right, top, value_role, cx.ink(value_ink), cx)
        } else {
            column(laid, lines(&text, value_role, room, d.value_lines_count as usize, cx), |_| lead, top + line, value_role, cx.ink(value_ink), cx)
        }
    } else if text.is_empty() {
        column(laid, lines(&row.label, d.label_font, room, d.label_lines_count as usize, cx), |_| lead, top, d.label_font, label_ink, cx)
    } else if row.label.is_empty() {
        column(laid, lines(&text, value_role, room, d.value_lines_count as usize, cx), |_| lead, top, value_role, cx.ink(value_ink), cx)
    } else {
        let label = cx.shape(&row.label, d.label_font, None);
        let value = cx.shape(&text, value_role, None);
        if label.width + d.value_gap + value.width <= room {
            let below = column(laid, vec![label], |_| lead, top, d.label_font, label_ink, cx);
            column(laid, vec![value], right, top, value_role, cx.ink(value_ink), cx).max(below)
        } else {
            let under = column(laid, lines(&row.label, d.label_font, room, d.label_above_lines_count as usize, cx), |_| lead, top, d.label_font, label_ink, cx);
            column(laid, lines(&text, value_role, room, d.value_lines_count as usize, cx), |_| lead, under, value_role, cx.ink(value_ink), cx)
        }
    };
    if let Some(hour) = hour {
        bottom = column(laid, vec![cx.shape(&hour, d.sub_font, None)], right, bottom, d.sub_font, cx.ink(d.sub_ink), cx);
    }
    bottom
}

fn lay(tip: &Tooltip, band: Rect, cx: &Ctx<'_>) -> Laid {
    let d = &cx.styles.details;
    let width = band.width().min(d.pane_width).floor();
    let columns = ((band.width() + d.value_gap) / (width + d.value_gap)).floor().max(1.0) as usize;
    let span = |at: usize| {
        let left = band.x0 + at as f32 * (width + d.value_gap);
        (left + d.pad_x, left + width - d.pad_x)
    };
    let right = |at: usize| band.x0 + (at + 1) as f32 * width + at as f32 * d.value_gap;
    let (x0, x1) = span(0);
    let floor = band.y1 - d.pad_y;
    let mut laid = Laid { marks: Vec::new(), bottom: band.y0 + d.pad_y, right: right(0) };
    let (title, sub, dated) = tip.heading();
    let title = if tip.title_seen { String::new() } else { title };
    let mut x = x0;
    for art in tip.art.iter().chain(&tip.pair_art).filter(|_| !tip.title_seen) {
        laid.marks.push(Mark::Art(Rect::from_size(x, laid.bottom, d.art_width, d.art_height), art.clone()));
        x += d.art_width + d.head_gap;
    }
    let head = (x1 - x).max(0.0);
    let top = laid.bottom;
    let mut y = column(&mut laid, lines(&title, d.title_font, head, d.title_lines_count as usize, cx), |_| x, top, d.title_font, cx.ink(d.title_ink), cx);
    for said in [sub, dated].into_iter().flatten() {
        y = column(&mut laid, lines(&said, d.sub_font, head, d.sub_lines_count as usize, cx), |_| x, y, d.sub_font, cx.ink(d.sub_ink), cx);
    }
    if tip.art.is_some() && !tip.title_seen {
        y = y.max(top + d.art_height);
    }
    let rows = tip.lines();
    if !rows.is_empty() || tip.click.is_some() {
        laid.marks.push(Mark::Rule(y + d.rule_gap, None));
        y += d.rule_gap + d.rule_gap;
    }
    let line = cx.ty(d.label_font).line_height;
    let (rows_top, mut deepest, mut at, mut used) = (y, y, 0, 0);
    while at < rows.len() {
        let (each, fresh, last) = (&rows[at], y == rows_top, used + 1 >= columns);
        let ruled = each.divider && !fresh;
        let top = if fresh { y } else { y + d.row_gap } + if ruled { d.rule_gap } else { 0.0 };
        let mut trial = Laid::default();
        let bottom = row(&mut trial, tip, each, span(used), top, cx);
        let left = rows[at..].iter().filter(|row| !row.indent).count().max(1);
        if !fresh && bottom > floor - if last && left > 1 { line + d.row_gap } else { 0.0 } {
            if !last {
                used += 1;
                y = rows_top;
                continue;
            }
            let more = cx.shape(&crate::tooltip::more(left), d.sub_font, None);
            deepest = deepest.max(column(&mut laid, vec![more], |_| span(used).0, y + d.row_gap, d.sub_font, cx.ink(d.sub_ink), cx));
            laid.bottom = deepest;
            laid.right = right(used);
            return laid;
        }
        if ruled {
            laid.marks.push(Mark::Rule(y + d.row_gap + f32::midpoint(d.rule_gap, 0.0), Some(span(used))));
        }
        laid.marks.extend(trial.marks);
        y = bottom;
        deepest = deepest.max(y);
        at += 1;
    }
    let (x0, x1) = span(used);
    if rows.is_empty()
        && let Some(note) = tip.shown_note()
    {
        y = column(&mut laid, note.lines().flat_map(|said| lines(said, d.sub_font, x1 - x0, d.note_lines_count as usize, cx)).collect(), |_| x0, y, d.sub_font, cx.ink(d.sub_ink), cx);
    }
    if let Some(click) = tip.click {
        laid.marks.push(Mark::Rule(y + d.rule_gap, Some((x0, x1))));
        y += d.rule_gap + d.rule_gap;
        let words = cx.shape(click.words(), d.sub_font, None);
        column(&mut laid, vec![words], |t| x1 - t.width, y, d.sub_font, cx.ink(d.value_ink), cx);
        y = column(&mut laid, vec![cx.shape(crate::tooltip::CLICK, d.sub_font, None)], |_| x0, y, d.sub_font, cx.ink(d.sub_ink), cx);
    }
    laid.bottom = deepest.max(y);
    laid.right = right(used);
    laid
}

pub fn docks(tip: &Tooltip, least: usize) -> bool {
    tip.lines().len() + tip.shown_note().map_or(0, |note| note.lines().count()) >= least
}

pub fn selected<T: Hash + Clone>(anchor: Rect, cx: &Ctx<'_>, out: &mut Out<T>) {
    let key = Key::of("details selected");
    out.group(key, crate::paint::drawn_stamp(crate::paint::rect_bits(anchor)), |out| {
        out.b.rect(key.child("band"), anchor, &RectStyle::fill(cx.ink(cx.styles.chrome.row_selected_band)).radius(cx.radius(RadiusRole::Control)));
    });
}

pub fn marks<T: Hash + Clone>(tip: &Tooltip, band: Rect, cx: &Ctx<'_>, out: &mut Out<T>) {
    let d = &cx.styles.details;
    if band.width().min(d.pane_width) <= d.pad_x + d.pad_x || band.height() <= d.pad_y + d.pad_y {
        return;
    }
    let laid = lay(tip, band, cx);
    let plate = Rect::new(band.x0, band.y0, laid.right.floor(), (laid.bottom + d.pad_y).min(band.y1).ceil());
    let key = Key::of("details pane");
    let stamp = crate::paint::drawn_stamp((format!("{tip:?}"), crate::paint::rect_bits(plate)));
    out.group(key, stamp, |out| {
        out.b.rect(key.child("plate"), plate, &RectStyle::fill(cx.ink(d.pane_plate)).radius(cx.radius(RadiusRole::Control)));
        for (at, mark) in laid.marks.into_iter().enumerate() {
            let part = key.child(("mark", at));
            match mark {
                Mark::Text(text, origin, ink) => out.b.text(part, origin, &text, ink),
                Mark::Art(rect, art) => crate::art::flag(out, part, rect, &art, cx),
                Mark::Swatch(rect, sample) => crate::paint::draw_swatch(&mut out.b, part, rect, sample, cx.radius(RadiusRole::Mark), cx),
                Mark::Rule(y, across) => {
                    let (x0, x1) = across.unwrap_or((plate.x0 + d.pad_x, plate.x1 - d.pad_x));
                    out.b.rect(part, Rect::new(x0, y.round(), x1, y.round() + cx.hairline()), &RectStyle::fill(cx.ink(d.head_rule)));
                }
            }
        }
        let spoken = tip.lines().iter().map(|row| format!("{} {}", row.label, row.value.printed().0).trim().to_owned()).collect::<Vec<_>>().join(", ");
        out.node(Node::new(key, Role::Region, plate).name(tip.heading().0).value(spoken.clone(), spoken));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tooltip::TipValue;

    fn figure(label: &str, value: &str) -> TipRow {
        TipRow::new(label, TipValue::Figure(value.to_owned()))
    }

    #[test]
    fn a_reading_docks_only_with_enough_the_row_does_not_show() {
        let least = scene_style::FamilyStyles::at(scene_style::Scale::ONE).details.pane_least_lines_count as usize;
        let at = Rect::new(0.0, 0.0, 1.0, 1.0);
        let rows = |n: usize| (0..n).map(|i| figure(&format!("Row {i}"), &i.to_string()).about(crate::tooltip::Of::field("row").part(i.to_string()))).collect::<Vec<_>>();
        assert!(!docks(&Tooltip::new("German Reich", None, rows(least - 1), at), least), "fewer lines than the least dock nothing, so the room goes to the content");
        assert!(docks(&Tooltip::new("German Reich", None, rows(least), at), least));
        let seen = Tooltip::new("German Reich", None, rows(least), at).beyond(&crate::tooltip::Seen::new().with(crate::tooltip::Of::field("row").part("0"), "0").with(crate::tooltip::Of::field("row").part("1"), "1"));
        assert!(!docks(&seen, least), "a line the row already shows in full does not count toward it");
        let noted = Tooltip::new("German Reich", None, rows(least - 1), at).note(Some("Joined the Axis".to_owned()));
        assert!(docks(&noted, least), "a note the card would say counts as its lines");
    }

    #[test]
    fn a_docked_reading_shows_every_row_its_room_holds_and_counts_only_what_falls_below() {
        use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
        let (tokens, styles, text) = (Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), FamilyStyles::at(Scale::ONE), crate::testing::MonoMeasure { em: 0.55 });
        let cx = Ctx::new(&tokens, &styles, &text, 0);
        let rows: Vec<TipRow> = (0..14).map(|n| figure(&format!("Row {n}"), &n.to_string())).collect();
        let tip = Tooltip::new("German Reich", None, rows, Rect::new(0.0, 0.0, 1.0, 1.0));
        let texts = |laid: &Laid| laid.marks.iter().filter_map(|mark| if let Mark::Text(t, ..) = mark { Some(t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()) } else { None }).collect::<Vec<_>>();
        let tall = lay(&tip, Rect::new(0.0, 0.0, 360.0, 900.0), &cx);
        assert!(texts(&tall).iter().any(|t| t == "Row 13"), "a pane its rows fit draws them all, past the hover card's eight: {:?}", texts(&tall));
        assert!(!texts(&tall).iter().any(|t| t.starts_with('+')), "and counts nothing");
        let short = lay(&tip, Rect::new(0.0, 0.0, 360.0, 200.0), &cx);
        let said = texts(&short);
        let more = said.iter().find(|t| t.starts_with('+')).expect("the rows that fall below the room are counted");
        let drawn = said.iter().filter(|t| t.starts_with("Row ")).count();
        assert_eq!(more, &crate::tooltip::more(14 - drawn), "every row is either drawn or counted: {said:?}");
        assert!(short.bottom <= 200.0, "nothing is drawn below the pane: {}", short.bottom);
        let wide = lay(&tip, Rect::new(0.0, 0.0, 800.0, 200.0), &cx);
        let said = texts(&wide);
        let flowed = said.iter().filter(|t| t.starts_with("Row ")).count();
        assert!(flowed > drawn && wide.right > 360.0, "a band wider than one reading flows the rows that fall below into the next column: {said:?}");
        assert_eq!(said.iter().find(|t| t.starts_with('+')).cloned(), (flowed < 14).then(|| crate::tooltip::more(14 - flowed)), "and still draws or counts each row once");
    }

    #[test]
    fn a_docked_pair_names_each_country_after_its_flag_beside_its_value() {
        use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
        let (tokens, styles, text) = (Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), FamilyStyles::at(Scale::ONE), crate::testing::MonoMeasure { em: 0.55 });
        let cx = Ctx::new(&tokens, &styles, &text, 0);
        let flag = |tag: &str| crate::Art::new(format!("{}{tag}", crate::art::FLAG_PREFIX), tag);
        let mut back = figure("", "17,351").paired(crate::tooltip::Pair::new("Imperial Japan", "United States")).art(Some(flag("JAP")));
        back.pair_art = Some(flag("USA"));
        let tip = Tooltip::new("United States \u{2192} Imperial Japan", None, vec![figure("Casualties", "73,653"), back], Rect::new(0.0, 0.0, 1.0, 1.0));
        let laid = lay(&tip, Rect::new(0.0, 0.0, 360.0, 400.0), &cx);
        let said = |t: &ShapedText| t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>();
        let at = |words: &str| laid.marks.iter().find_map(|mark| if let Mark::Text(t, p, _) = mark && said(t) == words { Some((p.x, p.y, t.width)) } else { None }).unwrap_or_else(|| panic!("{words} is drawn"));
        let (from, to, value) = (at("Imperial Japan"), at("United States"), at("17,351"));
        assert!(from.1 == to.1 && to.1 == value.1 && to.0 > from.0 + from.2 && value.0 >= to.0 + to.2, "the pair reads on one line before its value: {from:?} {to:?} {value:?}");
        let row_arts: Vec<Rect> = laid.marks.iter().filter_map(|mark| if let Mark::Art(r, _) = mark { Some(*r) } else { None }).collect();
        assert!(row_arts.len() == 2 && row_arts[0].x1 <= from.0 && row_arts[1].x0 >= from.0 + from.2 && row_arts[1].x1 <= to.0, "a flag stands before each name: {row_arts:?}");
    }
}
