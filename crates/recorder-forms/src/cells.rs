use widget_data::model::{Cell, CodecError, Column, Reader, Writer};
use dataset::rows::Population;
use widget_data::value::Wording;
use widget_data::{Bound, Codec, Fixed, Reason, Value};

pub const NUMBER: u8 = 0;
pub const WORD: u8 = 1;

const KNOWN: u8 = 0;
const INT: u8 = 1;
const PARTIAL: u8 = 2;
const LABEL: u8 = 2;

pub fn bytes(cell: &Cell) -> Vec<u8> {
    let mut w = Writer::default();
    cell.encode(&mut w);
    w.bytes
}

pub fn cell(bytes: &[u8]) -> Result<Cell, CodecError> {
    let mut r = Reader::new(bytes);
    let cell = Cell::decode(&mut r)?;
    if r.is_done() { Ok(cell) } else { Err(CodecError::BadNumber) }
}

fn integer(fixed: Fixed) -> Option<i64> {
    (fixed.scale() == 0).then(|| i64::try_from(fixed.units()).ok()).flatten()
}

const KNOWN_STATUS: [u8; 2] = [NUMBER, KNOWN];
const INT_STATUS: [u8; 2] = [NUMBER, INT];

pub fn split(cell: &Cell) -> Option<(i64, std::borrow::Cow<'static, [u8]>)> {
    use std::borrow::Cow;
    match cell {
        Cell::Value(Value::Zero) => Some((0, Cow::Borrowed(&KNOWN_STATUS[..]))),
        Cell::Value(Value::Known(n)) => integer(n.get()).map(|n| (n, Cow::Borrowed(&KNOWN_STATUS[..]))),
        Cell::Value(Value::Partial { value, reason, bound }) => integer(*value).map(|n| {
            let mut w = Writer { bytes: vec![NUMBER, PARTIAL, u8::from(*bound == Bound::AtLeast) | if reason.wording() == Wording::Label { LABEL } else { 0 }] };
            w.str(reason.as_str());
            (n, Cow::Owned(w.bytes))
        }),
        Cell::Int(n) => Some((*n, Cow::Borrowed(&INT_STATUS[..]))),
        _ => None,
    }
}

pub fn word(cell: &Cell) -> Vec<u8> {
    let mut buf = Vec::new();
    word_into(cell, &mut buf);
    buf
}

pub(crate) fn word_into(cell: &Cell, out: &mut Vec<u8>) {
    out.clear();
    out.push(WORD);
    let mut w = Writer { bytes: std::mem::take(out) };
    cell.encode(&mut w);
    *out = w.bytes;
}

pub(crate) fn split_into<'a>(cell: &Cell, out: &'a mut Vec<u8>) -> Option<(i64, &'a [u8])> {
    match cell {
        Cell::Value(Value::Zero) => Some((0, &KNOWN_STATUS[..])),
        Cell::Value(Value::Known(n)) => integer(n.get()).map(|n| (n, &KNOWN_STATUS[..])),
        Cell::Value(Value::Partial { value, reason, bound }) => integer(*value).map(|n| {
            out.clear();
            out.push(NUMBER);
            out.push(PARTIAL);
            out.push(u8::from(*bound == Bound::AtLeast) | if reason.wording() == Wording::Label { LABEL } else { 0 });
            let mut w = Writer { bytes: std::mem::take(out) };
            w.str(reason.as_str());
            *out = w.bytes;
            (n, out.as_slice())
        }),
        Cell::Int(n) => Some((*n, &INT_STATUS[..])),
        _ => None,
    }
}

pub fn joined(number: Option<i64>, status: &[u8]) -> Result<Cell, CodecError> {
    match status {
        [WORD, rest @ ..] => cell(rest),
        [NUMBER, KNOWN] => Ok(Cell::Value(Value::known(Fixed::from(number.ok_or(CodecError::BadNumber)?)))),
        [NUMBER, INT] => Ok(Cell::Int(number.ok_or(CodecError::BadNumber)?)),
        [NUMBER, PARTIAL, bound, rest @ ..] => {
            let mut r = Reader::new(rest);
            let wording = if bound & LABEL == 0 { Wording::Explanation } else { Wording::Label };
            let reason = Reason::worded(r.str()?, wording).map_err(|_| CodecError::BadNumber)?;
            let bound = if bound & !LABEL == 1 { Bound::AtLeast } else { Bound::Partial };
            Ok(Cell::Value(Value::Partial { value: Fixed::from(number.ok_or(CodecError::BadNumber)?), reason, bound }))
        }
        _ => Err(CodecError::BadNumber),
    }
}

pub fn columns(columns: &[Column]) -> Vec<u8> {
    let mut w = Writer::default();
    w.list(columns, |w, column| column.encode(w));
    w.bytes
}

pub fn columns_of(bytes: &[u8]) -> Result<Vec<Column>, CodecError> {
    let mut r = Reader::new(bytes);
    r.list(Column::decode)
}

pub fn population(population: &Population) -> Vec<u8> {
    let mut w = Writer::default();
    w.opt(&population.refused, |w, why| w.str(why.as_str()));
    w.u64(u64::from(population.unplaced));
    w.opt(&population.breakdown, |w, why| w.str(why.as_str()));
    w.bytes
}

pub(crate) fn population_of(bytes: &[u8]) -> Result<Population, CodecError> {
    let mut r = Reader::new(bytes);
    let why = |r: &mut Reader<'_>| r.str().and_then(|text| Reason::new(text).map_err(|_| CodecError::BadNumber));
    let refused = r.opt(why)?;
    let unplaced = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
    Ok(Population { refused, unplaced, breakdown: r.opt(why)? })
}
