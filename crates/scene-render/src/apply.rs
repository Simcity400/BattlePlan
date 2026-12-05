use scene_marks::record::{Record, flag, glass, kind};
use scene_marks::{Patch, Presented, Run};

pub(crate) const BLANK: u32 = 0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Buffer {
    Records,
    Order,
    Slots,
    Clips,
    GlyphTable,
    WidgetTable,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PatchError {
    RunOutsideLength { buffer: Buffer, first: u32, count: u32, len: usize },
    PayloadLength { buffer: Buffer, runs: u64, payload: usize },
    BlankRecordWritten,
    OrderEntryOutsidePool { position: u32, entry: u32, pool: usize },
    SlotOutsideSlots { record: u32, slot: u16, slots: usize },
    UnknownGlyph { record: u32, glyph: u32 },
    UnknownArt { record: u32, art: u32 },
    UnknownRamp { record: u32, ramp: u8 },
    UnknownLens { record: u32, lens: u8 },
    BeyondDevice { buffer: Buffer, required: u64, limit: u64 },
}

impl std::fmt::Display for Buffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Buffer::Records => "marks",
            Buffer::Order => "draw order",
            Buffer::Slots => "transforms",
            Buffer::Clips => "clip areas",
            Buffer::GlyphTable => "glyph table",
            Buffer::WidgetTable => "widget table",
        })
    }
}

pub(crate) fn beyond_device(f: &mut std::fmt::Formatter<'_>, buffer: Buffer, required: u64, limit: u64) -> std::fmt::Result {
    write!(f, "the {buffer} would take {required} bytes, more than the graphics device allows ({limit})")
}

impl std::fmt::Display for PatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            PatchError::RunOutsideLength { buffer, len, .. } => write!(f, "an update wrote past the end of its {buffer} ({len} held)"),
            PatchError::PayloadLength { buffer, runs, payload } => write!(f, "an update named {runs} entries of its {buffer} but carried {payload}"),
            PatchError::BlankRecordWritten => f.write_str("an update wrote over its blank mark"),
            PatchError::OrderEntryOutsidePool { entry, pool, .. } => write!(f, "its draw order names mark {entry}, past the marks it holds ({pool})"),
            PatchError::SlotOutsideSlots { record, slot, slots } => write!(f, "mark {record} uses transform {slot}, past the transforms it holds ({slots})"),
            PatchError::UnknownGlyph { record, glyph } => write!(f, "mark {record} uses a glyph that isn't loaded ({glyph})"),
            PatchError::UnknownArt { record, art } => write!(f, "mark {record} uses a picture that isn't loaded ({art})"),
            PatchError::UnknownRamp { record, ramp } => write!(f, "mark {record} uses a colour ramp that isn't loaded ({ramp})"),
            PatchError::UnknownLens { record, lens } => write!(f, "mark {record} uses a glass lens that isn't set ({lens})"),
            PatchError::BeyondDevice { buffer, required, limit } => beyond_device(f, buffer, required, limit),
        }
    }
}

pub(crate) struct Known<'a> {
    pub glyphs: &'a scene_text::GlyphIds<'a>,
    pub glyph_limit: u64,
    pub art: &'a dyn Fn(u32) -> bool,
    pub ramps: &'a [bool; 256],
    pub lenses: &'a [bool; crate::gpu::LENSES],
}

fn check_runs(buffer: Buffer, runs: &[Run], payload: usize, len: usize) -> Result<(), PatchError> {
    let mut total = 0u64;
    for r in runs {
        if u64::from(r.first) + u64::from(r.count) > len as u64 {
            return Err(PatchError::RunOutsideLength { buffer, first: r.first, count: r.count, len });
        }
        total += u64::from(r.count);
    }
    if total != payload as u64 {
        return Err(PatchError::PayloadLength { buffer, runs: total, payload });
    }
    Ok(())
}

pub(crate) fn written<'p, T>(runs: &'p [Run], payload: &'p [T]) -> impl Iterator<Item = (u32, &'p T)> {
    runs.iter()
        .scan(0usize, |k, r| {
            let part = &payload[*k..*k + r.count as usize];
            *k += r.count as usize;
            Some((r.first, part))
        })
        .flat_map(|(first, part)| (first..).zip(part))
}

fn covered(runs: &[Run], p: u32) -> bool {
    runs.iter().any(|r| p >= r.first && p - r.first < r.count)
}

fn check_record(i: u32, r: &Record, slots: usize, known: &Known<'_>) -> Result<(), PatchError> {
    if *r == Record::default() {
        return Ok(());
    }
    if i == 0 {
        return Err(PatchError::BlankRecordWritten);
    }
    if usize::from(r.slot) >= slots {
        return Err(PatchError::SlotOutsideSlots { record: i, slot: r.slot, slots });
    }
    match r.kind {
        kind::GLYPH if !known.glyphs.contains(scene_marks::GlyphId(r.color2)) => Err(PatchError::UnknownGlyph { record: i, glyph: r.color2 }),
        kind::GLYPH if u64::from(r.color2) >= known.glyph_limit => {
            Err(PatchError::BeyondDevice { buffer: Buffer::GlyphTable, required: (u64::from(r.color2) + 1) * 32, limit: known.glyph_limit * 32 })
        }
        kind::ART if !(known.art)(r.color2) => Err(PatchError::UnknownArt { record: i, art: r.color2 }),
        kind::RECT if r.flags & flag::RAMP != 0 && !known.ramps[(r.color & 0xff) as usize] => {
            Err(PatchError::UnknownRamp { record: i, ramp: (r.color & 0xff) as u8 })
        }
        kind::GLASS => match glass::lens_of(r.b[3].to_bits()) {
            Some(lens) if !known.lenses[usize::from(lens)] => Err(PatchError::UnknownLens { record: i, lens }),
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}

pub(crate) fn validate(m: &Presented, p: &Patch, known: &Known<'_>) -> Result<(), PatchError> {
    let pool = p.pool_len.map_or(m.pool.len(), |n| n as usize);
    let order = p.order_len.map_or(m.order.len(), |n| n as usize);
    let slots = p.slot_len.map_or(m.slots.len(), |n| n as usize);
    check_runs(Buffer::Records, &p.record_runs, p.records.len(), pool)?;
    check_runs(Buffer::Order, &p.order_runs, p.order.len(), order)?;
    check_runs(Buffer::Slots, &p.slot_runs, p.slots.len(), slots)?;
    for (i, r) in written(&p.record_runs, &p.records) {
        check_record(i, r, slots, known)?;
    }
    if slots < m.slots.len() {
        for (i, r) in (0u32..).zip(&m.pool[..m.pool.len().min(pool)]) {
            if !covered(&p.record_runs, i) {
                check_record(i, r, slots, known)?;
            }
        }
    }
    for (position, &entry) in written(&p.order_runs, &p.order) {
        if entry != BLANK && entry as usize >= pool {
            return Err(PatchError::OrderEntryOutsidePool { position, entry, pool });
        }
    }
    if pool < m.pool.len() {
        for (position, &entry) in (0u32..).zip(&m.order[..m.order.len().min(order)]) {
            if entry != BLANK && entry as usize >= pool && !covered(&p.order_runs, position) {
                return Err(PatchError::OrderEntryOutsidePool { position, entry, pool });
            }
        }
    }
    Ok(())
}

pub(crate) struct Lengths {
    pub pool: (usize, usize),
    pub order: (usize, usize),
    pub slots: (usize, usize),
    pub waved: i64,
}

fn waving(s: &scene_marks::record::SlotRecord) -> i64 {
    i64::from(s.wave().is_some())
}

fn turning(r: &Record) -> i64 {
    i64::from(r.kind == kind::SECTOR && r.b[3] > 0.0)
}

pub(crate) fn commit(m: &mut Presented, drawn: &mut Vec<u32>, touched: &mut Vec<u32>, p: &Patch) -> Lengths {
    let old = (m.pool.len(), m.order.len(), m.slots.len());
    let pool = p.pool_len.map_or(old.0, |n| n as usize);
    drawn.resize(drawn.len().max(old.0.max(pool)), 0);
    let mut turned = 0i64;
    let records = &m.pool;
    let mut count = |o: u32, up: bool| {
        if o != BLANK {
            let n = &mut drawn[o as usize];
            *n = if up { *n + 1 } else { *n - 1 };
            let turns = records.get(o as usize).map_or(0, turning);
            turned += if up { turns } else { -turns };
            touched.push(o);
        }
    };
    if let Some(n) = p.order_len {
        for &o in m.order.get(n as usize..).unwrap_or_default() {
            count(o, false);
        }
        m.order.resize(n as usize, BLANK);
    }
    for (position, &new) in written(&p.order_runs, &p.order) {
        let o = std::mem::replace(&mut m.order[position as usize], new);
        if o != new {
            count(o, false);
            count(new, true);
        }
    }
    if let Some(n) = p.pool_len {
        m.pool.resize(n as usize, Record::default());
    }
    for (i, r) in written(&p.record_runs, &p.records) {
        let before = std::mem::replace(&mut m.pool[i as usize], *r);
        turned += (turning(r) - turning(&before)) * i64::from(drawn[i as usize]);
        touched.push(i);
    }
    let mut waved = turned;
    if let Some(n) = p.slot_len {
        waved -= m.slots.get(n as usize..).unwrap_or_default().iter().map(waving).sum::<i64>();
        m.slots.resize(n as usize, scene_marks::record::SlotRecord::IDENTITY);
    }
    for (i, s) in written(&p.slot_runs, &p.slots) {
        let old = std::mem::replace(&mut m.slots[i as usize], *s);
        waved += waving(s) - waving(&old);
    }
    if let Some(c) = &p.clips {
        m.clips.clone_from(c);
    }
    if let Some(w) = p.widget {
        m.fraction = w.fraction;
        m.opacity = w.opacity;
    }
    drawn.truncate(pool);
    Lengths { pool: (old.0, pool), order: (old.1, m.order.len()), slots: (old.2, m.slots.len()), waved }
}

pub(crate) fn grown((old, new): (usize, usize)) -> Option<(u32, u32)> {
    (new > old).then(|| (old as u32, (new - old) as u32))
}
