use crate::fit::Ruled;
use crate::p::{Draws, p};
use std::fmt::Write as _;
use scene_marks::Rect;
use widget_core::date_axis::*;
use widget_core::fit::{Priority, Slot, allocate, label_beside, sample_widest};
use widget_core::natural::{Grow, Natural, Room, column, page, plate, tall, wide};
use widget_core::size::Size;

fn length(d: &mut Draws) -> f32 {
    d.below(900) as f32 / 1.5
}
fn a_natural(d: &mut Draws) -> Natural {
    let width = d.maybe(length);
    let height = d.maybe(length);
    let every = d.maybe(length);
    let aspect = Natural::chart(d.below(5) as f32 / 2.0).aspect;
    Natural { width, height, every, aspect, grows: d.one_in(2), stretches: d.one_in(4) }
}
fn natural(x: &Natural) -> String {
    format!("{}{}{}{}", p(&x.width), p(&x.height), p(&x.every), p(&x.aspect))
}
pub fn rooms(d: &mut Draws, out: &mut String) {
    let looks = crate::fit::looks();
    for _ in 0..20000 {
        let (tokens, styles) = &looks[d.below(2) as usize];
        let cx = widget_core::Ctx::new(tokens, styles, &Ruled, 0);
        let own = a_natural(d);
        let (w, h) = (length(d) * 2.0, length(d) * 2.0);
        let body = Rect::new(3.0, 4.0, 3.0 + w, 4.0 + h);
        let grow = Grow::of(&styles.frame, (w, h));
        let by = grow.by(own, (w, h));
        writeln!(out, "grow {}{}{}{} {} {} {}", p(&grow.most), p(&grow.list), p(&grow.chart), p(&grow.step), p(&by), natural(&own.at(by)), p(&own.held(body).y1)).unwrap();
        let chrome = (d.below(30) as f32, d.below(60) as f32);
        let given = if d.one_in(6) { None } else { Some(own) };
        writeln!(out, "plate {} {}", p(&plate(given, chrome, Room::of((w, h), styles)).column()), p(&column(&styles.frame, w, given))).unwrap();
        writeln!(out, "page {} {} {}", wide(&styles.frame, w), tall(&styles.frame, h), page(&styles.frame, (w, h))).unwrap();
        writeln!(out, "size {} {} {}", Size::card(body, &cx) as u8, Size::breakdown(body, &cx) as u8, Size::lanes(body, &cx) as u8).unwrap();
        let slots: Vec<Slot> = d.many(6, |d| {
            let min = length(d) / 4.0;
            let desired = length(d) / 3.0;
            let max = length(d) / 2.0;
            let priority = [Priority::Primary, Priority::Secondary, Priority::Tertiary][d.below(3) as usize];
            Slot { min, desired, max, priority, grow: d.one_in(2) }
        });
        writeln!(out, "allocate {}", p(&allocate(w, &slots))).unwrap();
        writeln!(out, "beside {}", p(&label_beside(w, h, chrome.0))).unwrap();
        let names: Vec<String> = d.many(6, crate::fit::a_name);
        writeln!(out, "sample {}", p(&sample_widest(names.iter().map(String::as_str), d.below(5) as usize, scene_style::TypeRole::Body, &cx))).unwrap();
    }
}

const UNITS: [Unit; 4] = [Unit::Hour, Unit::Day, Unit::Month, Unit::Year];
fn step(x: Step) -> String {
    format!("{}x{}", x.unit as u8, x.every)
}
fn ticks_text(x: &[DateTick], chip: i32) -> String {
    x.iter().map(|t| format!("{}{}{}{}{}{} ", t.hour, p(&t.label), p(&t.major), p(&t.names.map(|u| u as u8)), p(&t.year), p(&hidden_by(chip, t)))).collect()
}
pub fn axis(d: &mut Draws, out: &mut String) {
    let looks = crate::fit::looks();
    for _ in 0..6000 {
        let (_, styles) = &looks[d.below(2) as usize];
        let st = &styles.date_axis;
        let all = ladder(st);
        let from = d.hour();
        let to = from + match d.below(5) { 0 => d.below(30), 1 => d.below(400), 2 => d.below(5000), 3 => d.below(60_000), _ => d.below(3) } as i32;
        let width = d.below(900) as f32;
        let finest = UNITS[d.below(4) as usize];
        let short = d.one_in(3);
        let measure = |text: &str| text.chars().fold(0.0f32, |sum, c| sum + if c == ' ' { 3.0 } else { 6.5 });
        let own = all[d.below(all.len() as u64) as usize];
        writeln!(out, "step {} {} {}", step(own), p(&own.hours()), own.parent(&all).map_or("-".to_owned(), step)).unwrap();
        let near = if own.hours() < 100.0 { from + (to - from).min(3000) } else { to };
        writeln!(out, "bounds {}", p(&boundaries(own, f64::from(from) - 0.5, f64::from(near)))).unwrap();
        let mark = mark_step(own, d.below(1000) as f64 / 700.0, &all, st.min_mark_spacing);
        writeln!(out, "mark {}", mark.map_or("-".to_owned(), step)).unwrap();
        let start = d.below(900) as f32;
        let span = (start, start + 70.0);
        let chip = Chip { span, hour: from + (d.below((to - from) as u64 + 1)) as i32 };
        let clear = [span];
        let plain = Axis { from, to, width, finest, short, clear: if d.one_in(3) { &clear } else { &[] }, chip: None };
        writeln!(out, "ticks {}", ticks_text(&ticks(plain, &measure, st), chip.hour)).unwrap();
        writeln!(out, "sliding {}", ticks_text(&sliding_ticks(plain, &measure, st), chip.hour)).unwrap();
        writeln!(out, "chip {}", ticks_text(&ticks(Axis { chip: Some(chip), ..plain }, &measure, st), chip.hour)).unwrap();
    }
}
