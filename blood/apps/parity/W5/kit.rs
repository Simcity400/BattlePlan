use crate::given::{arc, reason};
use crate::p::Draws;
use widget_core::model::{Cell, Paint, Table};
use widget_core::value::Text;
use widget_core::{Fixed, Format, TextValue, Value};

pub fn fixed(units: i64, scale: u8) -> Fixed {
    Fixed::new(i128::from(units), scale).unwrap()
}
pub fn plain(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason("blank")), TextValue::Known)
}
pub fn a_text(d: &mut Draws, words: &str) -> TextValue {
    match d.below(12) {
        0 => TextValue::NotRecorded(reason("no name")),
        1 => TextValue::NotApplicable(reason("none")),
        2 => TextValue::Pending(reason("soon")),
        _ => plain(words),
    }
}
pub fn a_figure(d: &mut Draws, most: i64, scale: u8, signed: bool) -> Value {
    let least = if signed { -most } else { 0 };
    let units = least + d.below((most - least + 1) as u64) as i64;
    let x = fixed(units, scale);
    match d.below(24) {
        0 => Value::NotRecorded(reason("lost")),
        1 => Value::NotApplicable(reason("nothing")),
        2 => Value::Pending(reason("later")),
        3 => Value::Partial { value: x, reason: reason("some"), bound: widget_core::Bound::AtLeast },
        4 => Value::Partial { value: x, reason: reason("half"), bound: widget_core::Bound::Partial },
        5 => Value::Zero,
        _ => Value::known(x),
    }
}
pub fn a_paint(d: &mut Draws) -> Paint {
    if d.one_in(2) { Paint::Series(d.below(9) as u8) } else { Paint::rgb([d.below(256) as u8, d.below(256) as u8, d.below(256) as u8]) }
}
pub fn a_format(d: &mut Draws) -> Format {
    match d.below(7) {
        0..=2 => Format::Integer,
        3 => Format::Decimal1,
        4 => Format::Amount,
        5 => Format::WholePercent,
        _ => Format::Number(widget_core::format::NumberFormat { decimals: d.below(3) as u8, fixed: d.one_in(2), signed: d.one_in(4), percent: widget_core::format::Percent::No, unit: d.one_in(3).then(|| arc("km")) }),
    }
}
pub fn cell<'a>(t: &'a Table, i: usize, key: &str) -> &'a Cell {
    static EMPTY: Cell = Cell::Empty;
    t.column(key).map_or(&EMPTY, |c| t.cell(i, c))
}
