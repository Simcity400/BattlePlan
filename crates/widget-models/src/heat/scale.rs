use std::collections::HashSet;
use std::sync::Arc;

use widget_data::model::{Codec, CodecError, Paint, Reader, Refusal, Writer};
use widget_data::{Fixed, Format, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ramp {
    Sequential,
    Diverging,
    Status,
}

const RAMPS: &[Ramp] = &[Ramp::Sequential, Ramp::Diverging, Ramp::Status];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Range {
    Data,
    Fixed { low: Fixed, high: Fixed },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RangeTag {
    Data,
    Fixed,
}

const RANGES: &[RangeTag] = &[RangeTag::Data, RangeTag::Fixed];

#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    pub ramp: Ramp,
    pub range: Range,
    pub midpoint: Fixed,
    pub format: Format,
    pub unit: Option<Arc<str>>,
    pub reversed: bool,
}

pub const OUTSIDE_RANGE: &str = "a cell lies outside the range the view declares, so its colour would not show its figure";
pub const NEGATIVE_SEQUENTIAL: &str = "a sequential ramp drawn from the data starts at zero, so a figure below zero cannot be coloured";
pub const EMPTY_RANGE: &str = "the declared range is empty: its low end is not below its high end";
pub const MIDPOINT_OUTSIDE: &str = "the diverging ramp's midpoint lies outside its declared range";
pub const ROLE_PAINT: &str = "a model holds data colours only; a colour role is chosen by the presentation";
pub const DUPLICATE_CATEGORY: &str = "two categories share one key";
pub const BLANK_CATEGORY: &str = "a category has a blank key or label";

impl Scale {
    pub fn sequential(format: Format) -> Self {
        Self { ramp: Ramp::Sequential, range: Range::Data, midpoint: Fixed::ZERO, format, unit: None, reversed: false }
    }

    pub fn diverging(format: Format) -> Self {
        Self { ramp: Ramp::Diverging, ..Self::sequential(format) }
    }

    pub fn status(format: Format) -> Self {
        Self { ramp: Ramp::Status, ..Self::sequential(format) }
    }

    pub fn fixed(self, low: Fixed, high: Fixed) -> Self {
        Self { range: Range::Fixed { low, high }, ..self }
    }

    pub fn around(self, midpoint: Fixed) -> Self {
        Self { midpoint, ..self }
    }

    pub fn reversed(self) -> Self {
        Self { reversed: true, ..self }
    }

    pub fn unit(self, unit: &str) -> Self {
        Self { unit: Some(unit.into()), ..self }
    }

    pub fn check(&self) -> Result<(), Refusal> {
        match self.range {
            Range::Fixed { low, high } if low >= high => Err(Refusal::new(EMPTY_RANGE)),
            Range::Fixed { low, high } if self.ramp == Ramp::Diverging && (self.midpoint < low || self.midpoint > high) => Err(Refusal::new(MIDPOINT_OUTSIDE)),
            _ => Ok(()),
        }
    }

    pub fn admits(&self, value: &Value) -> Result<(), &'static str> {
        let Some(v) = value.measured() else { return Ok(()) };
        match self.range {
            Range::Fixed { low, high } if v < low || v > high => Err(OUTSIDE_RANGE),
            Range::Data if self.ramp == Ramp::Sequential && v.is_negative() => Err(NEGATIVE_SEQUENTIAL),
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Category {
    pub key: Arc<str>,
    pub label: Arc<str>,
    pub paint: Option<Paint>,
    pub ramp: Option<(Ramp, Fixed)>,
    pub short: Option<Arc<str>>,
}

impl Category {
    pub fn new(key: &str, label: &str, paint: Option<Paint>) -> Self {
        Self { key: key.into(), label: label.into(), paint, ramp: None, short: None }
    }

    pub fn shortened(self, short: &str) -> Self {
        Self { short: Some(short.into()), ..self }
    }

    pub fn printed(&self) -> &str {
        self.short.as_deref().unwrap_or(&self.label)
    }

    pub fn on_ramp(key: &str, label: &str, ramp: Ramp, at: Fixed) -> Self {
        Self { key: key.into(), label: label.into(), paint: None, ramp: Some((ramp, at.max(Fixed::ZERO).min(Fixed::integer(1)))), short: None }
    }

    pub fn ramp_at(&self) -> Option<(Ramp, f32)> {
        self.ramp.map(|(r, at)| (r, at.approx_f64().clamp(0.0, 1.0) as f32))
    }
}

pub fn check_paint(paint: Option<Paint>) -> Result<(), &'static str> {
    match paint {
        Some(Paint::Role(_)) => Err(ROLE_PAINT),
        _ => Ok(()),
    }
}

pub fn check_categories(all: &[Category]) -> Result<(), Refusal> {
    let mut seen = HashSet::with_capacity(all.len());
    for c in all {
        if c.key.trim().is_empty() || c.label.trim().is_empty() {
            return Err(Refusal::new(BLANK_CATEGORY).column(c.key.clone()));
        }
        if !seen.insert(&*c.key) {
            return Err(Refusal::new(DUPLICATE_CATEGORY).column(c.key.clone()));
        }
        check_paint(c.paint).map_err(|rule| Refusal::new(rule).column(c.key.clone()))?;
    }
    Ok(())
}

pub fn tag<T: PartialEq>(all: &[T], v: &T) -> u8 {
    all.iter().position(|x| x == v).and_then(|i| u8::try_from(i).ok()).unwrap_or(u8::MAX)
}

pub fn pick<T: Clone>(all: &[T], t: u8) -> Result<T, CodecError> {
    all.get(usize::from(t)).cloned().ok_or(CodecError::BadTag(t))
}

pub fn i32_of(v: i64) -> Result<i32, CodecError> {
    i32::try_from(v).map_err(|_| CodecError::BadNumber)
}

impl Codec for Scale {
    fn encode(&self, w: &mut Writer) {
        w.u8(tag(RAMPS, &self.ramp));
        match self.range {
            Range::Data => w.u8(tag(RANGES, &RangeTag::Data)),
            Range::Fixed { low, high } => {
                w.u8(tag(RANGES, &RangeTag::Fixed));
                low.encode(w);
                high.encode(w);
            }
        }
        self.midpoint.encode(w);
        self.format.encode(w);
        w.opt(&self.unit, |w, u| w.str(u));
        w.bool(self.reversed);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let ramp = pick(RAMPS, r.u8()?)?;
        let range = match pick(RANGES, r.u8()?)? {
            RangeTag::Data => Range::Data,
            RangeTag::Fixed => Range::Fixed { low: Fixed::decode(r)?, high: Fixed::decode(r)? },
        };
        Ok(Scale { ramp, range, midpoint: Fixed::decode(r)?, format: Format::decode(r)?, unit: r.opt(Reader::str)?, reversed: r.bool()? })
    }
}

impl Codec for Category {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.key);
        w.str(&self.label);
        w.opt(&self.paint, |w, p| p.encode(w));
        w.opt(&self.ramp, |w, (r, at)| {
            w.u8(tag(RAMPS, r));
            at.encode(w);
        });
        w.opt(&self.short, |w, t| w.str(t));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let (key, label, paint) = (r.str()?, r.str()?, r.opt(Paint::decode)?);
        let ramp = r.opt(|r| Ok((pick(RAMPS, r.u8()?)?, Fixed::decode(r)?)))?;
        let short = r.opt(Reader::str)?;
        Ok(Category { key, label, paint, ramp, short })
    }
}
