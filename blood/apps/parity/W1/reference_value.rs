use crate::p::{Draws, p};
use std::cmp::Ordering;
use std::fmt::Write as _;
use std::sync::Arc;
use widget_data::fact::{Fact, Share, printed, printed_to_magnitude};
use widget_data::fixed::{Fixed, Ratio, Scale, decade_ends};
use widget_data::format::*;
use widget_data::missing;
use widget_data::value::{Bound, Direction, Reason, Text, TextValue, Value, ValueKind};
use widget_data::{Format, date};

const PIECES: [&str; 28] = ["", " ", "Div ", "9", "10", "009", "İ", "i", "I", "ß", "SS", "Ünterseeboot", "ünter", "Σ", "ς", "Жуков", "жуков", "第1軍", "a", "A", "b", "-", "\u{a0}", "1st", "ǅ", "ª", "É", "é"];
pub fn said(d: &mut Draws) -> String {
    let n = d.below(4);
    (0..n).map(|_| PIECES[d.below(28) as usize]).collect()
}
pub fn wide(d: &mut Draws) -> i128 {
    match d.below(6) {
        0 => d.long() as i128,
        1 => {
            let high = d.next();
            let low = d.next();
            ((high as i128) << 64) | low as i128
        }
        2 => i128::MAX - d.below(3) as i128,
        3 => i128::MIN + d.below(3) as i128,
        4 => {
            let a = d.long();
            let b = d.long();
            a as i128 * b as i128
        }
        _ => d.amount() as i128,
    }
}
pub fn figure(d: &mut Draws) -> Fixed {
    match d.below(8) {
        0 => Fixed::ZERO,
        1 => {
            let units = d.below(2001) as i64 - 1000;
            Fixed::from_i64(units, d.below(4) as u8).unwrap()
        }
        2 => {
            let units = d.below(20_000_001) as i64 - 10_000_000;
            Fixed::from_i64(units, d.below(6) as u8).unwrap()
        }
        3 => {
            let units = d.long();
            Fixed::from_i64(units, d.below(9) as u8).unwrap()
        }
        4 => {
            let units = wide(d);
            Fixed::new(units, d.below(31) as u8).unwrap()
        }
        5 => {
            let power = 10_i64.pow(d.below(16) as u32);
            Fixed::integer((power + d.below(3) as i64 - 1) as i128)
        }
        6 => {
            let units = d.below(100_000_000_000) as i64;
            Fixed::from_i64(units, 5).unwrap()
        }
        _ => Fixed::integer(d.below(200_000) as i128),
    }
}
fn small(d: &mut Draws) -> f64 {
    match d.below(6) {
        0 => 0.0,
        1 => d.below(2001) as f64 / 1000.0,
        2 => d.below(1_000_001) as f64 / 1e6,
        3 => d.below(100_000) as f64 / 7.0,
        4 => -(d.below(1000) as f64) / 3.0,
        _ => {
            let top = d.below(1 << 52);
            f64::from_bits(((1023 + d.below(120) - 60) << 52) | top)
        }
    }
}
fn o(order: Ordering) -> &'static str {
    match order {
        Ordering::Less => "<",
        Ordering::Equal => "=",
        Ordering::Greater => ">",
    }
}
fn r<T: std::fmt::Display, E: std::fmt::Display>(x: Result<T, E>) -> String {
    match x {
        Ok(x) => x.to_string(),
        Err(e) => format!("!{e}"),
    }
}
fn ratio(x: Option<Ratio>) -> String {
    x.map_or("-".to_owned(), |x| format!("{}/{}", x.numerator(), x.denominator()))
}

pub fn numbers(d: &mut Draws, out: &mut String) {
    for _ in 0..6000 {
        let units = wide(d);
        let scale = d.below(34) as u8;
        writeln!(out, "new {}", r(Fixed::new(units, scale))).unwrap();
        let a = figure(d);
        let b = figure(d);
        writeln!(out, "one {a} {} {} {} {} {} {} {}", a.units(), a.scale(), a.signum(), a.trunc(), p(&a.to_f64()), p(&a.approx_f64()), p(&a.plotted())).unwrap();
        writeln!(out, "two {} {} {} {} {}", o(a.cmp(&b)), r(a.checked_add(b).map_err(|_| "overflow")), r(a.checked_sub(b).map_err(|_| "overflow")), r(a.checked_neg().map_err(|_| "overflow")), r(a.abs().map_err(|_| "overflow"))).unwrap();
        writeln!(out, "of {}", Ratio::of(a, b).map_or("overflow".to_owned(), ratio)).unwrap();
        let (n, m, k, l) = (wide(d), wide(d), wide(d), wide(d));
        let (x, y) = (Ratio::new(n, m), Ratio::new(k, l));
        writeln!(out, "ratio {} {} {}", ratio(x), ratio(y), x.zip(y).map_or("-", |(x, y)| o(x.cmp(&y)))).unwrap();
        if let Some(x) = x {
            writeln!(out, "quotient {} {}", p(&x.to_f64()), x.is_zero()).unwrap();
        }
        writeln!(out, "from {}", Fixed::from_ratio(n, m).map_or("-".to_owned(), |x| x.to_string())).unwrap();
        let (n, m) = (d.long() as i128, [1, 2, 5, 8, 10, 40, 125, 3, 7, 1000, 1 << 20, -4, 0][d.below(13) as usize]);
        writeln!(out, "ending {}", Fixed::from_ratio(n, m).map_or("-".to_owned(), |x| x.to_string())).unwrap();
        let raw = d.long();
        let places = d.below(33) as u8;
        for scale in [Scale::Decimal(places), Scale::Binary(places)] {
            let plotted = if scale.fixed(raw).is_ok() { p(&scale.plotted(raw)) } else { "-".to_owned() };
            let below = scale.denominator().filter(|x| i64::try_from(*x).is_ok());
            writeln!(out, "scale {} {} {}", r(scale.fixed(raw)), plotted, p(&below)).unwrap();
        }
        let float = small(d);
        writeln!(out, "float {}", r(Fixed::from_f64(float))).unwrap();
    }
    for x in [f64::NAN, f64::INFINITY, 1e300, 1e-300, 1e38, 1e39, 5e-324, -0.0, 0.1, 1.0 / 3.0] {
        writeln!(out, "float {}", r(Fixed::from_f64(x))).unwrap();
    }
    const MARKS: [&str; 12] = ["", "-", ".", "0", "1", "25", "000", "999999999999999999", " ", "+", "x", "50"];
    for _ in 0..6000 {
        let n = d.below(6);
        let text: String = (0..n).map(|_| MARKS[d.below(12) as usize]).collect();
        writeln!(out, "parse {text} {}", r(Fixed::parse(&text))).unwrap();
    }
    for _ in 0..400 {
        let n = d.below(40);
        let mut held = std::collections::BTreeMap::new();
        for _ in 0..n {
            held.insert(figure(d), ());
        }
        let sorted: Vec<String> = held.keys().map(|x| x.to_string()).collect();
        writeln!(out, "rising {}", sorted.join(" ")).unwrap();
        writeln!(out, "ends {}", decade_ends(&held).iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" ")).unwrap();
    }
}

pub fn reason(d: &mut Draws) -> Reason {
    const WHY: [&str; 6] = ["", " ", "Not read yet", "The country is not recorded", "x", "\u{a0}y"];
    let text = WHY[d.below(6) as usize];
    if d.one_in(3) { Reason::label(text).unwrap_or_else(|_| Reason::from("z")) } else { Reason::from(text) }
}
pub fn recorded(d: &mut Draws) -> Value {
    let x = figure(d);
    let why = reason(d);
    match d.below(8) {
        0 => Value::partial(x, why, Bound::Partial),
        1 => Value::partial(x, why, Bound::AtLeast),
        2 => Value::NotRecorded(why),
        3 => Value::NotApplicable(why),
        4 => if d.one_in(4) { Value::Pending(why) } else { Value::known(x) },
        _ => Value::known(x),
    }
}
fn kind(k: ValueKind) -> usize {
    [ValueKind::Known, ValueKind::Zero, ValueKind::Partial, ValueKind::AtLeast, ValueKind::NotRecorded, ValueKind::NotApplicable, ValueKind::Pending].iter().position(|x| *x == k).unwrap()
}
fn why(x: Option<&Reason>) -> String {
    x.map_or("-".to_owned(), |r| format!("{}{}", r.as_str(), if r.wording() == widget_data::value::Wording::Label { "L" } else { "E" }))
}
pub fn v(x: &Value) -> String {
    format!("{}:{}:{}", kind(x.kind()), x.measured().map_or("-".to_owned(), |x| x.to_string()), why(x.reason()))
}
fn vr(x: &Value<Ratio>) -> String {
    format!("{}:{}:{}", kind(x.kind()), ratio(x.measured()), why(x.reason()))
}
fn vt(x: &TextValue) -> String {
    let (k, reason) = match x {
        TextValue::Known(_) => (0, None),
        TextValue::Partial { reason, bound: Bound::Partial, .. } => (2, Some(reason)),
        TextValue::Partial { reason, bound: Bound::AtLeast, .. } => (3, Some(reason)),
        TextValue::NotRecorded(r) => (4, Some(r)),
        TextValue::NotApplicable(r) => (5, Some(r)),
        TextValue::Pending(r) => (6, Some(r)),
    };
    format!("{k}:{}:{}", x.text().map_or("", |t| t.as_str()), why(reason))
}
pub fn text(d: &mut Draws) -> TextValue {
    let words = said(d);
    let why = reason(d);
    let Ok(held) = Text::new(words.as_str()) else { return TextValue::from_option(Some(&words), why) };
    match d.below(6) {
        0 => TextValue::Partial { text: held, reason: why, bound: Bound::Partial },
        1 => TextValue::Partial { text: held, reason: why, bound: Bound::AtLeast },
        2 => TextValue::NotApplicable(why),
        3 => TextValue::Pending(why),
        _ => TextValue::Known(held),
    }
}
fn way(d: &mut Draws) -> Direction {
    if d.one_in(2) { Direction::Ascending } else { Direction::Descending }
}

pub fn figures(d: &mut Draws, out: &mut String) {
    for _ in 0..8000 {
        let a = recorded(d);
        let b = recorded(d);
        let direction = way(d);
        writeln!(out, "value {} {} {} {} {} {}", v(&a), a.is_absent(), a.is_zero(), a.is_nothing(), a.is_below_zero(), a.exact().map_or("-".to_owned(), |x| x.to_string())).unwrap();
        writeln!(out, "two {} {} {} {}", o(a.compare(&b, direction)), a.difference(&b).map_or("overflow".to_owned(), |x| v(&x)), a.share(&b).map_or("overflow".to_owned(), |x| vr(&x)), a.ratio(&b).map_or("overflow".to_owned(), |x| vr(&x))).unwrap();
        let n = d.below(6);
        let many: Vec<Value> = (0..n).map(|_| recorded(d)).collect();
        writeln!(out, "sum {}", Value::sum(&many).map_or("overflow".to_owned(), |x| v(&x))).unwrap();
        writeln!(out, "most {}", Value::max_of(&many).map_or("-".to_owned(), |x| v(&x))).unwrap();
        writeln!(out, "place {} {}", widget_data::value::ranks_zero(direction, &many), widget_data::value::holds_place(&many)).unwrap();
        let mut rows: Vec<(usize, Value)> = many.into_iter().enumerate().collect();
        let followed = d.below(6) as usize;
        let empty = widget_data::value::keep_places(&mut rows, "own", |row| row.0 == followed, |row| widget_data::value::Place::of([&row.1]));
        writeln!(out, "kept {} {}", rows.iter().map(|row| row.0.to_string()).collect::<Vec<_>>().join(","), empty.is_some()).unwrap();
        let t = text(d);
        let words = said(d);
        writeln!(out, "text {} {}", vt(&t), vt(&t.relabelled(words))).unwrap();
        writeln!(out, "none {}", vt(&TextValue::from_option(None, reason(d)))).unwrap();
    }
}

pub fn order(d: &mut Draws, out: &mut String) {
    for _ in 0..40000 {
        let a = said(d);
        let b = said(d);
        let (k, l) = (d.below(3), d.below(3));
        writeln!(out, "natural {a} {b} {} {}", o(widget_data::value::natural_cmp(&a, &b)), o(widget_data::value::compare_tie(&a, &k, &b, &l))).unwrap();
    }
    for _ in 0..4000 {
        let (x, y) = (recorded(d), recorded(d));
        let (s, t) = (recorded(d), recorded(d));
        let a = said(d);
        let b = said(d);
        let direction = way(d);
        let rows = widget_data::value::compare_rows((&x, &a, &1), (&y, &b, &2), direction);
        let shown = widget_data::value::compare_shown(([&x, &s], a.as_str(), &1), ([&y, &t], b.as_str(), &2), direction);
        let (g, h) = (text(d), text(d));
        writeln!(out, "rows {} {} {}", o(rows), o(shown), o(g.compare(&h, direction))).unwrap();
    }
    for c in 0x41..0x2ff0u32 {
        let (Some(c), Some(near)) = (char::from_u32(c), char::from_u32(c + 1)) else { continue };
        let (a, b) = (c.to_string(), near.to_string());
        writeln!(out, "letter {} {}", o(widget_data::value::natural_cmp(&a, &b)), o(widget_data::value::natural_cmp(&format!("{a}{a}"), &format!("{a}{}", c.to_lowercase())))).unwrap();
    }
}

pub fn form(d: &mut Draws) -> Format {
    match d.below(15) {
        0 => Format::Integer,
        1 => Format::Decimal1,
        2 => Format::Percent2,
        3 => Format::Progress,
        4 => Format::RecordedPercent(d.below(4) as u8),
        5 => Format::Share,
        6 => Format::WholePercent,
        7 => Format::Amount,
        8 => Format::Width,
        9 => Format::ClockSeconds,
        10 => Format::Date,
        _ => Format::Number(number(d)),
    }
}
fn number(d: &mut Draws) -> NumberFormat {
    let decimals = d.below(5) as u8;
    let fixed = d.one_in(4);
    let signed = d.one_in(3);
    let percent = [Percent::No, Percent::No, Percent::Fraction, Percent::Points][d.below(4) as usize];
    let unit = d.one_in(3).then(|| Arc::from("kt"));
    NumberFormat { decimals, fixed, signed, percent, unit }
}
fn list(x: impl IntoIterator<Item = String>) -> String {
    x.into_iter().collect::<Vec<_>>().join("|")
}

pub fn formats(d: &mut Draws, out: &mut String) {
    for _ in 0..40000 {
        let x = if d.one_in(8) {
            Fixed::integer(d.hour() as i128)
        } else if d.one_in(6) {
            Fixed::from_i64(d.below(100_001) as i64, 5).unwrap()
        } else {
            figure(d)
        };
        let f = form(d);
        writeln!(out, "shown {} {} {}", r(format_shown(x, &f)), r(format_exact(x, &f)), format_compact(x, &f).map_or_else(|e| format!("!{e}"), |c| format!("{} {} {}", c.text, c.exact, c.compacted))).unwrap();
        writeln!(out, "forms {} {} {} {}", list(shorter_forms(x, &f)), r(format_points(x, &f)), r(format_padded(x, d.below(4) as u8)), narrow_count(x).unwrap_or_default()).unwrap();
        writeln!(out, "about {} {} {} {}", widest_sample(&f), f.is_percent(), f.full().map_or("-".to_owned(), |x| x.to_string()), p(&shown_decimals(x, &f))).unwrap();
    }
    for _ in 0..12000 {
        let f = form(d);
        let n = d.below(5) + 1;
        let set: Vec<Fixed> = (0..n).map(|_| figure(d)).collect();
        for shared in set_forms(&set, &f).into_iter().chain([shared_form(&f, true), shared_form(&f, false)]) {
            writeln!(out, "set {} {}", list(set.iter().map(|x| r(format_shared(*x, &f, &shared)))), shared.compacted()).unwrap();
            writeln!(out, "at {} {}", p(&shared_decimals(set[0], &f, &shared)), shared.fewer().map_or("-".to_owned(), |fewer| r(format_shared(set[0], &f, &fewer)))).unwrap();
        }
    }
    for _ in 0..4000 {
        let a = d.long();
        let few = d.below(4) as i64;
        writeln!(out, "words {} {} {} {}", grouped(a.unsigned_abs()), grouped_signed(a), counted(few, "Day", "Days"), percent_text(few)).unwrap();
        const FIGURES: [&str; 14] = ["1", "1.0", "1.50", "+1", "\u{2212}1", "-1", "1,000", "1000", "1000.0 kt", "1,000 kt", "1..", " 1 ", "x1", "1.5%"];
        let (x, y) = (FIGURES[d.below(14) as usize], FIGURES[d.below(14) as usize]);
        writeln!(out, "same {x} {y} {}", same_figure(x, y)).unwrap();
        let names: Vec<String> = (0..d.below(5)).map(|_| said(d)).collect();
        writeln!(out, "listed {}", listed(&names).unwrap_or_default()).unwrap();
        let bound = small(d) * [1.0, 1e3, 1e9, 1e20, 1e25][d.below(5) as usize];
        writeln!(out, "samples {}", list(compact_samples(bound).map(|x| p(&x)))).unwrap();
    }
}

fn formatted(x: &Formatted) -> String {
    let look = [Look::Figure, Look::Zero, Look::NotRecorded, Look::NotApplicable, Look::Pending].iter().position(|l| *l == x.look).unwrap();
    format!("{look}:{}:{}:{}:{}:{}", x.look.is_missing(), x.drawn, x.unabbreviated, x.exact, x.spoken)
}
fn plain(x: Result<Formatted, FormatError>) -> String {
    x.map_or_else(|e| format!("!{e}"), |x| formatted(&x))
}
pub fn shares(d: &mut Draws, out: &mut String) {
    for _ in 0..20000 {
        let (n, m) = if d.one_in(3) {
            (wide(d), wide(d))
        } else {
            let whole = d.below(2000);
            (d.below(whole + 2) as i128, whole as i128)
        };
        let f = number(d);
        let options = RationalOptions { max_decimals: f.decimals, signed: f.signed, percent: f.percent != Percent::No, unit: f.unit.as_deref() };
        writeln!(out, "share {}", r(format_share_ratio(n, m))).unwrap();
        writeln!(out, "rational {} {}", r(format_rational(n, m, options)), r(format_rational_nearest(n, m, options))).unwrap();
        writeln!(out, "padded {}", r(format_ratio_padded(n, m, f.decimals))).unwrap();
        let x = small(d);
        writeln!(out, "percent {} {} {}", format_part_share(x), format_whole_percent(x), format_tenth_percent(x)).unwrap();
        let why = reason(d);
        let is_part = d.one_in(4);
        if let Some(x) = Ratio::new(n, m) {
            let held = Share::new(if is_part { Value::partial(x, why, Bound::AtLeast) } else { Value::known(x) });
            writeln!(out, "whole {} {} {}", formatted(held.text()), held.prints_whole(), p(&held.fraction())).unwrap();
        }
    }
    for _ in 0..4000 {
        let n = d.below(7);
        let raw: Vec<f64> = (0..n).map(|_| d.below(1000) as f64).collect();
        let sum: f64 = raw.iter().fold(0.0, |sum, x| sum + x);
        let mut parts: Vec<f64> = raw.iter().map(|x| x / sum).collect();
        if d.one_in(9) {
            parts.push(0.25);
        }
        writeln!(out, "percents {}", p(&whole_percents(&parts))).unwrap();
    }
}

pub fn unheld(held: &unheld::Unheld) -> String {
    let cause = |cause: &unheld::Cause| match cause {
        unheld::Cause::CaptureMode => "mode".to_owned(),
        unheld::Cause::OlderFormat => "older".to_owned(),
        unheld::Cause::FormatChanged => "changed".to_owned(),
        unheld::Cause::Mod { name } => format!("mod {name}"),
        unheld::Cause::Dlc { name } => format!("dlc {name}"),
        unheld::Cause::GameBuild { version } => format!("build {version}"),
        unheld::Cause::Damage => "damage".to_owned(),
    };
    held.groups().iter().map(|g| format!("[{} {} {}]", g.cause.as_ref().map_or("-".to_owned(), cause), g.reason, g.data.iter().map(|(data, hour)| format!("{data}{}", p(hour))).collect::<Vec<_>>().join(","))).collect()
}
pub fn written(d: &mut Draws, out: &mut String) {
    for _ in 0..20000 {
        let held = Arc::new(unheld::Unheld::default());
        let _entered = held.enter();
        let title = said(d);
        let _within = missing::within(&title);
        let x = recorded(d);
        let whole = recorded(d);
        let f = form(d);
        let figure = d.one_in(3).then_some("Fuel");
        let options = FormatOptions { figure, compact: d.one_in(2) };
        writeln!(out, "value {}", plain(format_value(&x, &f, &options))).unwrap();
        writeln!(out, "printed {} {}", formatted(&printed(&x, &f)), formatted(&printed_to_magnitude(&x, &f))).unwrap();
        let fact = Fact::new("label", std::borrow::Cow::Borrowed(&x), &f);
        writeln!(out, "amount {}", p(&fact.amount())).unwrap();
        let share = Share::of(&x, &whole);
        writeln!(out, "share {} {} {}", formatted(share.text()), share.prints_whole(), p(&share.fraction())).unwrap();
        if let Ok(share) = x.share(&whole) {
            writeln!(out, "of {}", plain(format_share_value(&share, &options))).unwrap();
        }
        let t = text(d);
        let tag = [None, Some(""), Some(" GER ")][d.below(3) as usize];
        writeln!(out, "text {}", formatted(&name_or_tag(format_text(&t, &options), tag))).unwrap();
        writeln!(out, "unheld {}", unheld(&held)).unwrap();
    }
}

fn slots(x: Option<date::DateSlots>) -> String {
    x.map_or("-".to_owned(), |x| format!("{} {}", x.parts.iter().map(|part| format!("{}{}:{}", part.part as u8, part.text, p(&part.x))).collect::<Vec<_>>().join(" "), p(&x.width)))
}
pub fn dates(d: &mut Draws, out: &mut String) {
    let width = |part: date::Part, text: &str| text.chars().fold(part as u8 as f32, |sum, c| sum + if c == '1' { 3.25 } else { 7.1 });
    for _ in 0..30000 {
        let a = if d.one_in(6) { d.int() } else { d.hour() };
        let b = match d.below(4) {
            0 => a.saturating_add(d.below(60) as i32),
            1 => a.saturating_add(d.below(2000) as i32),
            2 => a,
            _ => d.int(),
        };
        writeln!(out, "one {} {} {} {} {}", date::format_day(a), date::format_date_time(a), date::format_hour_of_day(a).unwrap_or_default(), p(&date::quarter_of(a)), date::lasted(b)).unwrap();
        writeln!(out, "two {} {} {} {}", date::same_day(a, b), date::format_date_range(a, b), date::format_within(a, b), date::format_hour_span(a, b)).unwrap();
        writeln!(out, "parts {}", date::date_parts(a).map_or("-".to_owned(), |x| format!("{} {} {} {}", x.day_month, x.year, x.full, x.hover))).unwrap();
        let (year, time) = (d.one_in(2), d.one_in(2));
        writeln!(out, "slots {}", slots(date::date_slots(a, year, time, 4.5, width))).unwrap();
        writeln!(out, "ticks {} {} {}", date::short_year(b), date::month_tick(d.below(14) as u8, if year { Some(b) } else { None }).unwrap_or_default(), date::game_date(a).map_or("-".to_owned(), |x| date::day_tick(x, time))).unwrap();
        let span = d.below(40_000) as f64 / 3.0;
        writeln!(out, "span {} {}", date::span_label(span), date::missing_time(d.long())).unwrap();
    }
    let widths = date::SlotWidths::measure(4.5, width);
    writeln!(out, "widths {} {} {}", p(&widths.day), p(&widths.month), p(&widths.gap)).unwrap();
}
