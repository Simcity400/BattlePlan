use std::fmt;
use std::sync::Arc;

use scene_marks::Color;
use scene_style::ColourRole;

use crate::art::Art;
use crate::fixed::Fixed;
use crate::format::{Format, NumberFormat, Percent};
use crate::model::codec::{Codec, CodecError, Reader, Writer};
use crate::value::{Bound, Reason, Text, TextValue, Value, ValueKind, Wording};

#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RowKey(pub Arc<str>);

impl RowKey {
    pub fn new(key: impl Into<Arc<str>>) -> Self {
        Self(key.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for RowKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.0, f)
    }
}

impl From<&str> for RowKey {
    fn from(s: &str) -> Self {
        Self(Arc::from(s))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Paint {
    Recorded(Color),
    Series(u8),
    Role(ColourRole),
    UnknownRole(UnknownRole),
}

impl Paint {
    pub fn rgb([r, g, b]: [u8; 3]) -> Self {
        Paint::Recorded(Color::rgba(r, g, b, u8::MAX))
    }

    pub(crate) fn decode_with(r: &mut Reader<'_>, known: &[ColourRole]) -> Result<Self, CodecError> {
        let tag = r.u8()?;
        Ok(match pick(PAINTS, tag)? {
            PaintTag::Recorded => Paint::Recorded(Color(u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?)),
            PaintTag::Series => Paint::Series(r.u8()?),
            PaintTag::Role => role_named(&r.str()?, known),
        })
    }
}

pub fn floored(c: Color, tokens: &scene_style::Tokens) -> Color {
    shown_on(c, &tokens.marks, &tokens.appearance)
}

pub fn shown_on(c: Color, marks: &scene_style::MarkGround, appearance: &scene_style::Appearance) -> Color {
    let vivid = scene_style::Srgb8::new(c.r(), c.g(), c.b()).with_chroma(appearance.saturation);
    let srgb = if appearance.raw_recorded { vivid } else { marks.floored(vivid) };
    Color::rgba(srgb.r, srgb.g, srgb.b, c.a())
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct UnknownRole {
    len: u8,
    name: [u8; UnknownRole::LONGEST],
}

impl UnknownRole {
    pub const LONGEST: usize = u32::BITS as usize - 1;

    pub fn named(name: &str) -> Self {
        let mut len = name.len().min(Self::LONGEST);
        while !name.is_char_boundary(len) {
            len -= 1;
        }
        let mut held = [0; Self::LONGEST];
        held[..len].copy_from_slice(&name.as_bytes()[..len]);
        Self { len: u8::try_from(len).unwrap_or(0), name: held }
    }

    pub fn name(&self) -> &str {
        std::str::from_utf8(&self.name[..usize::from(self.len)]).unwrap_or_default()
    }
}

impl fmt::Debug for UnknownRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "UnknownRole({:?})", self.name())
    }
}

fn role_named(name: &str, known: &[ColourRole]) -> Paint {
    known.iter().find(|role| role.name() == name).map_or_else(|| Paint::UnknownRole(UnknownRole::named(name)), |role| Paint::Role(*role))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum Cell {
    #[default]
    Empty,
    Value(Value),
    Text(TextValue),
    Art(Art),
    Paint(Paint),
    Key(RowKey),
    Int(i64),
    List(Arc<[TextValue]>),
}

impl Cell {
    pub fn same_storage(&self, other: &Cell) -> bool {
        match (self, other) {
            (Cell::Text(a), Cell::Text(b)) => a.same_storage(b),
            (Cell::Art(a), Cell::Art(b)) => Arc::ptr_eq(&a.handle, &b.handle) && Arc::ptr_eq(&a.short, &b.short),
            (Cell::Key(a), Cell::Key(b)) => Arc::ptr_eq(&a.0, &b.0),
            (Cell::Empty, Cell::Empty) => true,
            (Cell::Value(a), Cell::Value(b)) => a == b,
            (Cell::Paint(a), Cell::Paint(b)) => a == b,
            (Cell::Int(a), Cell::Int(b)) => a == b,
            (Cell::List(a), Cell::List(b)) => Arc::ptr_eq(a, b) || (a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| a.same_storage(b))),
            _ => false,
        }
    }

    pub fn value(&self) -> Option<&Value> {
        match self {
            Cell::Value(v) => Some(v),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&TextValue> {
        match self {
            Cell::Text(t) => Some(t),
            _ => None,
        }
    }

    pub fn art(&self) -> Option<&Art> {
        match self {
            Cell::Art(a) => Some(a),
            _ => None,
        }
    }

    pub fn paint(&self) -> Option<Paint> {
        match self {
            Cell::Paint(p) => Some(*p),
            _ => None,
        }
    }

    pub fn key(&self) -> Option<&RowKey> {
        match self {
            Cell::Key(k) => Some(k),
            _ => None,
        }
    }

    pub fn int(&self) -> Option<i64> {
        match self {
            Cell::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn list(&self) -> Option<&[TextValue]> {
        match self {
            Cell::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn heap_bytes(&self) -> usize {
        match self {
            Cell::Empty | Cell::Paint(_) | Cell::Int(_) => 0,
            Cell::Key(k) => k.as_str().len(),
            Cell::Art(a) => a.handle.len().saturating_add(a.short.len()),
            Cell::Text(t) => text_bytes(t),
            Cell::List(items) => items.iter().map(|t| text_bytes(t).saturating_add(size_of::<TextValue>())).fold(0, usize::saturating_add),
            Cell::Value(v) => v.reason().map_or(0, |r| r.as_str().len()),
        }
    }
}

fn text_bytes(t: &TextValue) -> usize {
    match t {
        TextValue::Known(s) => s.as_str().len(),
        TextValue::Partial { text, reason, .. } => text.as_str().len().saturating_add(reason.as_str().len()),
        TextValue::NotRecorded(r) | TextValue::NotApplicable(r) | TextValue::Pending(r) => r.as_str().len(),
    }
}

fn index_of<T: PartialEq>(all: &[T], v: &T) -> u8 {
    all.iter().position(|x| x == v).and_then(|i| u8::try_from(i).ok()).unwrap_or(u8::MAX)
}

fn pick<T: Clone>(all: &[T], tag: u8) -> Result<T, CodecError> {
    all.get(usize::from(tag)).cloned().ok_or(CodecError::BadTag(tag))
}

const VALUE_KINDS: &[ValueKind] = &[
    ValueKind::Known,
    ValueKind::Zero,
    ValueKind::Partial,
    ValueKind::AtLeast,
    ValueKind::NotRecorded,
    ValueKind::NotApplicable,
    ValueKind::Pending,
];

impl Codec for Fixed {
    fn encode(&self, w: &mut Writer) {
        w.i128(self.units());
        w.u8(self.scale());
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let units = r.i128()?;
        Fixed::new(units, r.u8()?).map_err(|_| CodecError::BadNumber)
    }
}

impl Codec for Reason {
    fn encode(&self, w: &mut Writer) {
        if self.wording() == Wording::Label {
            w.str("");
        }
        w.str(self.as_str());
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let text = r.str()?;
        let made = if text.is_empty() { Reason::label(r.str()?) } else { Reason::new(text) };
        made.map_err(|_| CodecError::BadText)
    }
}

impl Codec for Value {
    fn encode(&self, w: &mut Writer) {
        w.u8(index_of(VALUE_KINDS, &self.kind()));
        match self {
            Value::Known(v) => v.get().encode(w),
            Value::Zero => {}
            Value::Partial { value, reason, .. } => {
                value.encode(w);
                reason.encode(w);
            }
            Value::NotRecorded(r) | Value::NotApplicable(r) | Value::Pending(r) => r.encode(w),
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let tag = r.u8()?;
        Ok(match pick(VALUE_KINDS, tag)? {
            ValueKind::Known => Value::known(Fixed::decode(r)?),
            ValueKind::Zero => Value::Zero,
            ValueKind::Partial => Value::partial(Fixed::decode(r)?, Reason::decode(r)?, Bound::Partial),
            ValueKind::AtLeast => Value::partial(Fixed::decode(r)?, Reason::decode(r)?, Bound::AtLeast),
            ValueKind::NotRecorded => Value::NotRecorded(Reason::decode(r)?),
            ValueKind::NotApplicable => Value::NotApplicable(Reason::decode(r)?),
            ValueKind::Pending => Value::Pending(Reason::decode(r)?),
        })
    }
}

impl Codec for TextValue {
    fn encode(&self, w: &mut Writer) {
        let (kind, text) = match self {
            TextValue::Known(t) => (ValueKind::Known, Some(t)),
            TextValue::Partial { text, bound: Bound::Partial, .. } => (ValueKind::Partial, Some(text)),
            TextValue::Partial { text, bound: Bound::AtLeast, .. } => (ValueKind::AtLeast, Some(text)),
            TextValue::NotRecorded(_) => (ValueKind::NotRecorded, None),
            TextValue::NotApplicable(_) => (ValueKind::NotApplicable, None),
            TextValue::Pending(_) => (ValueKind::Pending, None),
        };
        w.u8(index_of(VALUE_KINDS, &kind));
        if let Some(t) = text {
            w.str(t.as_str());
        }
        match self {
            TextValue::Known(_) => {}
            TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason) => {
                reason.encode(w);
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let tag = r.u8()?;
        let text = |r: &mut Reader<'_>| Text::new(r.str()?).map_err(|_| CodecError::BadText);
        Ok(match pick(VALUE_KINDS, tag)? {
            ValueKind::Known => TextValue::Known(text(r)?),
            ValueKind::Partial => TextValue::Partial { text: text(r)?, reason: Reason::decode(r)?, bound: Bound::Partial },
            ValueKind::AtLeast => TextValue::Partial { text: text(r)?, reason: Reason::decode(r)?, bound: Bound::AtLeast },
            ValueKind::NotRecorded => TextValue::NotRecorded(Reason::decode(r)?),
            ValueKind::NotApplicable => TextValue::NotApplicable(Reason::decode(r)?),
            ValueKind::Pending => TextValue::Pending(Reason::decode(r)?),
            ValueKind::Zero => return Err(CodecError::BadTag(tag)),
        })
    }
}

const PERCENTS: &[Percent] = &[Percent::No, Percent::Fraction, Percent::Points];

const FORMATS: &[Format] = &[
    Format::Integer,
    Format::Decimal1,
    Format::Percent2,
    Format::Progress,
    Format::RecordedPercent(crate::format::DEFAULT_PERCENT_DECIMALS),
    Format::Share,
    Format::WholePercent,
    Format::Amount,
    Format::Width,
    Format::ClockSeconds,
];

const DATE_TAG: u8 = FORMATS.len() as u8 + 1;
const PERCENT_TAG: u8 = DATE_TAG + 1;

impl Codec for Format {
    fn encode(&self, w: &mut Writer) {
        match self {
            Format::Number(n) => {
                w.u8(u8::try_from(FORMATS.len()).unwrap_or(u8::MAX));
                w.u8(n.decimals);
                w.bool(n.fixed);
                w.bool(n.signed);
                w.u8(index_of(PERCENTS, &n.percent));
                w.opt(&n.unit, |w, u| w.str(u));
            }
            Format::Date => w.u8(DATE_TAG),
            Format::RecordedPercent(decimals) if *decimals != crate::format::DEFAULT_PERCENT_DECIMALS => {
                w.u8(PERCENT_TAG);
                w.u8(*decimals);
            }
            other => w.u8(index_of(FORMATS, other)),
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let tag = r.u8()?;
        if tag == DATE_TAG {
            return Ok(Format::Date);
        }
        if tag == PERCENT_TAG {
            return Ok(Format::RecordedPercent(r.u8()?));
        }
        if usize::from(tag) == FORMATS.len() {
            let decimals = r.u8()?;
            let fixed = r.bool()?;
            let signed = r.bool()?;
            let percent = pick(PERCENTS, r.u8()?)?;
            let unit = r.opt(Reader::str)?;
            return Ok(Format::Number(NumberFormat { decimals, fixed, signed, percent, unit }));
        }
        pick(FORMATS, tag)
    }
}

impl Codec for RowKey {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.0);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(RowKey(r.str()?))
    }
}

impl Codec for Art {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.handle);
        w.str(&self.short);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let handle = r.str()?;
        Ok(Art { handle, short: r.str()? })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PaintTag {
    Recorded,
    Series,
    Role,
}

const PAINTS: &[PaintTag] = &[PaintTag::Recorded, PaintTag::Series, PaintTag::Role];

impl Codec for Paint {
    fn encode(&self, w: &mut Writer) {
        match self {
            Paint::Recorded(c) => {
                w.u8(index_of(PAINTS, &PaintTag::Recorded));
                w.u64(u64::from(c.0));
            }
            Paint::Series(s) => {
                w.u8(index_of(PAINTS, &PaintTag::Series));
                w.u8(*s);
            }
            Paint::Role(role) => {
                w.u8(index_of(PAINTS, &PaintTag::Role));
                w.str(role.name());
            }
            Paint::UnknownRole(role) => {
                w.u8(index_of(PAINTS, &PaintTag::Role));
                w.str(role.name());
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Paint::decode_with(r, &ColourRole::ALL)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CellTag {
    Empty,
    Value,
    Text,
    Art,
    Paint,
    Key,
    Int,
    List,
}

const CELLS: &[CellTag] = &[CellTag::Empty, CellTag::Value, CellTag::Text, CellTag::Art, CellTag::Paint, CellTag::Key, CellTag::Int, CellTag::List];

impl Codec for Cell {
    fn encode(&self, w: &mut Writer) {
        let tag = match self {
            Cell::Empty => CellTag::Empty,
            Cell::Value(_) => CellTag::Value,
            Cell::Text(_) => CellTag::Text,
            Cell::Art(_) => CellTag::Art,
            Cell::Paint(_) => CellTag::Paint,
            Cell::Key(_) => CellTag::Key,
            Cell::Int(_) => CellTag::Int,
            Cell::List(_) => CellTag::List,
        };
        w.u8(index_of(CELLS, &tag));
        match self {
            Cell::Empty => {}
            Cell::Value(v) => v.encode(w),
            Cell::Text(t) => t.encode(w),
            Cell::Art(a) => a.encode(w),
            Cell::Paint(p) => p.encode(w),
            Cell::Key(k) => k.encode(w),
            Cell::Int(i) => w.i64(*i),
            Cell::List(items) => w.list(items, |w, t| t.encode(w)),
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let tag = r.u8()?;
        Ok(match pick(CELLS, tag)? {
            CellTag::Empty => Cell::Empty,
            CellTag::Value => Cell::Value(Value::decode(r)?),
            CellTag::Text => Cell::Text(TextValue::decode(r)?),
            CellTag::Art => Cell::Art(Art::decode(r)?),
            CellTag::Paint => Cell::Paint(Paint::decode(r)?),
            CellTag::Key => Cell::Key(RowKey::decode(r)?),
            CellTag::Int => Cell::Int(r.i64()?),
            CellTag::List => Cell::List(r.list(TextValue::decode)?.into()),
        })
    }
}

impl Codec for Arc<str> {
    fn encode(&self, w: &mut Writer) {
        w.str(self);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        r.str()
    }
}

impl Codec for String {
    fn encode(&self, w: &mut Writer) {
        w.str(self);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(r.str()?.to_string())
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;

    #[test]
    fn value_and_cell_stay_compact() {
        assert!(std::mem::size_of::<Value>() <= 32);
        assert!(std::mem::size_of::<Cell>() <= 40);
    }
}
