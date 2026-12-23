use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::sync::Arc;

use dataset::history::{self, Declared, Said};
use dataset::stream::{Dark, Decoder, Reading, Record};
use dataset::stream_out::Light;
use dataset::stream_replay::{SeriesEvent, SeriesReplay};
use recording_format::forms::{SPAN_BEGAN, SPAN_FROM, SPAN_VALUES};
use recording_format::{Cell as FileCell, Class, ColumnKind, Key, Refresh, Standing, StringId, TableId, TableSpec};
use recording_writer::FormTables;
use widget_data::model::{CodecError, Reader, Writer};

pub const LANE: u16 = SPAN_VALUES;
pub const ID: u16 = SPAN_VALUES + 1;
pub const HELD_BEFORE: u16 = SPAN_VALUES + 2;

pub const NUMBER: u16 = 0;
pub const MARK: u16 = 1;
pub const EXACT: i64 = 0;

pub(crate) fn series_spec(table: TableId) -> TableSpec {
    TableSpec::state(table, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly), (ColumnKind::Number, Class::Rare)])
}

fn invalid(what: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

pub fn standing(tables: &mut FormTables<'_>, light: &Light) -> Option<Standing> {
    match light {
        Light::Never => None,
        Light::Lit => Some(Standing::Complete),
        Light::Dark(Dark::Gap(why)) => Some(Standing::NotRecorded(tables.intern(why))),
        Light::Dark(Dark::Blind(why)) => Some(Standing::Unavailable(tables.intern(why))),
    }
}

pub(crate) fn reading_cells(tables: &mut FormTables<'_>, reading: &Reading) -> [FileCell<'static>; 2] {
    match reading {
        Reading::Value(value) => [FileCell::number(*value), FileCell::number(EXACT)],
        Reading::AtLeast(value, why) => [FileCell::number(*value), FileCell::Missing(tables.intern(why))],
        Reading::Missing(why) => [FileCell::Missing(tables.intern(why)), FileCell::number(EXACT)],
    }
}

pub enum Held {
    Number(i64),
    Missing(StringId),
    Other,
}

pub enum Mark {
    Exact,
    AtLeast(StringId),
    Other,
}

pub fn held(row: &[recording::Cell<'_>]) -> (Held, Mark) {
    let number = |cell: Option<&recording::Cell<'_>>| match cell {
        Some(recording::Cell::Value(recording::Scalar::Int(value))) => Some(*value),
        Some(recording::Cell::Value(recording::Scalar::Uint(value))) => i64::try_from(*value).ok(),
        _ => None,
    };
    let at = |field: u16| row.get(usize::from(field));
    let value = match (at(NUMBER), number(at(NUMBER))) {
        (_, Some(value)) => Held::Number(value),
        (Some(recording::Cell::Missing(id)), None) => Held::Missing(*id),
        _ => Held::Other,
    };
    let mark = match (at(MARK), number(at(MARK))) {
        (_, Some(EXACT)) => Mark::Exact,
        (Some(recording::Cell::Missing(id)), None) => Mark::AtLeast(*id),
        _ => Mark::Other,
    };
    (value, mark)
}

pub fn reading_of(number: Held, mark: Mark, text: &dyn Fn(StringId) -> Option<Arc<str>>) -> Result<Reading, String> {
    let why = |id: StringId| text(id).ok_or_else(|| format!("reason {} is not in the session's strings", id.0));
    match (number, mark) {
        (Held::Number(value), Mark::Exact) => Ok(Reading::Value(value)),
        (Held::Number(value), Mark::AtLeast(id)) => Ok(Reading::AtLeast(value, why(id)?)),
        (Held::Missing(id), Mark::Exact) => Ok(Reading::Missing(why(id)?)),
        (Held::Missing(_), Mark::AtLeast(id)) => Err(format!("a missing reading carries a mark {}", id.0)),
        (Held::Other, _) | (_, Mark::Other) => Err("a line holds no reading".to_owned()),
    }
}

pub(crate) struct Inherited {
    pub(crate) lines: BTreeMap<u64, Reading>,
    pub(crate) dark: Option<Dark>,
    pub(crate) read: i32,
    pub(crate) gap: Option<i32>,
    pub(crate) gone: u32,
}

struct Inherit {
    gone: u32,
    keys: BTreeSet<u64>,
    baseline: Option<BTreeMap<u64, Reading>>,
}

pub struct SeriesWriter {
    table: u32,
    decoder: Decoder,
    replay: SeriesReplay,
    light: Light,
    inherit: Option<Inherit>,
    set_buf: BTreeMap<u64, Option<Reading>>,
}

impl SeriesWriter {
    pub(crate) fn new(table: u32) -> SeriesWriter {
        SeriesWriter { table, decoder: Decoder::default(), replay: SeriesReplay::default(), light: Light::Never, inherit: None, set_buf: BTreeMap::new() }
    }

    pub(crate) fn inherit(&mut self, inherited: Inherited) {
        let lines = inherited.lines.iter().map(|(&key, reading)| (key, (reading.clone(), inherited.read))).collect();
        self.replay = SeriesReplay::resume(lines, inherited.dark);
        if let Some(hour) = inherited.gap {
            self.replay.hour(hour, &[Record::Dark(Dark::Gap(Arc::from(crate::drive::GAP)))], |_| {});
        }
        self.inherit = Some(Inherit { gone: inherited.gone, keys: inherited.lines.keys().copied().collect(), baseline: Some(inherited.lines) });
    }

    pub(crate) fn restart(&mut self) {
        self.decoder.reset();
    }

    pub(crate) fn snapshot_lines(&self) -> (BTreeMap<u64, Reading>, Option<Dark>) {
        (self.replay.lines.iter().map(|(&key, (reading, _))| (key, reading.clone())).collect(), self.replay.dark().cloned())
    }

    pub(crate) fn hour(&mut self, tables: &mut FormTables<'_>, hour: i32, bytes: &[u8], name: &str) -> io::Result<()> {
        if bytes.is_empty() && !dataset::stream::segment_starts(hour) && self.inherit.as_ref().is_none_or(|inherit| inherit.baseline.is_none()) {
            return Ok(());
        }
        let records = self.decoder.hour(hour, bytes).map_err(|why| invalid(format!("{name}: the series hour does not read: {why:?}")))?;
        if records.is_empty() && self.inherit.as_ref().is_none_or(|inherit| inherit.baseline.is_none()) {
            return Ok(());
        }
        let mut set = std::mem::take(&mut self.set_buf);
        set.clear();
        let mut gap: Option<Arc<str>> = None;
        self.replay.hour(hour, &records, |event| match event {
            SeriesEvent::Reading { key, reading, .. } => _ = set.insert(key, Some(reading.clone())),
            SeriesEvent::Gone { key, .. } => _ = set.insert(key, None),
            SeriesEvent::GapBegins { reason, .. } => gap = Some(Arc::clone(reason)),
            SeriesEvent::GapEnds { .. } => {}
        });
        if let Some(why) = gap {
            for &key in self.replay.lines.keys() {
                set.entry(key).or_insert_with(|| Some(Reading::Missing(Arc::clone(&why))));
            }
        }
        let light = match (self.replay.dark(), self.replay.is_lit()) {
            (Some(dark), _) => Light::Dark(dark.clone()),
            (None, true) => Light::Lit,
            (None, false) => Light::Never,
        };
        let standing = (light != self.light).then(|| standing(tables, &light)).flatten();
        self.light = light;
        if let Some(baseline) = self.inherit.as_mut().and_then(|inherit| inherit.baseline.take()) {
            set.clear();
            for (&key, (reading, _)) in &self.replay.lines {
                if baseline.get(&key) != Some(reading) || !matches!(reading, Reading::Value(_)) {
                    set.insert(key, Some(reading.clone()));
                }
            }
            for &key in baseline.keys().filter(|key| !self.replay.lines.contains_key(key)) {
                set.insert(key, None);
            }
        }
        if let Some(inherit) = &self.inherit {
            let gone = tables.state(inherit.gone);
            for (&key, reading) in set.iter().filter(|(key, _)| inherit.keys.contains(key)) {
                match reading {
                    Some(_) => {
                        if let Some(ordinal) = gone.ordinal(Key::from(key)).filter(|&ordinal| gone.is_alive(ordinal)) {
                            gone.died(ordinal);
                        }
                    }
                    None => {
                        let ordinal = gone.born(Key::from(key));
                        gone.set(ordinal, 0, FileCell::number(i64::from(hour)));
                    }
                }
            }
        }
        if let Some(standing) = standing {
            tables.state(self.table).standing(standing);
        }
        for (key, reading) in set.iter() {
            let key = Key::from(*key);
            match reading {
                Some(reading) => {
                    let [number, mark] = reading_cells(tables, reading);
                    let table = tables.state(self.table);
                    let ordinal = table.born(key);
                    table.set(ordinal, NUMBER, number);
                    table.set(ordinal, MARK, mark);
                }
                None => {
                    let table = tables.state(self.table);
                    if let Some(ordinal) = table.ordinal(key).filter(|&ordinal| table.is_alive(ordinal)) {
                        table.died(ordinal);
                    }
                }
            }
        }
        set.clear();
        self.set_buf = set;
        Ok(())
    }

    pub(crate) fn save(&self, w: &mut Writer) {
        crate::save::series(w, &self.replay, &self.light);
        self.decoder.put(w);
        w.opt(&self.inherit, |w, inherit| {
            w.u64(u64::from(inherit.gone));
            w.list(&inherit.keys.iter().copied().collect::<Vec<u64>>(), |w, &key| w.u64(key));
        });
    }

    pub(crate) fn load(&mut self, r: &mut widget_data::model::Reader<'_>) -> Result<(), widget_data::model::CodecError> {
        let (replay, light) = crate::save::series_of(r)?;
        self.replay = replay;
        self.light = light;
        self.decoder = Decoder::take(r)?;
        self.inherit = r.opt(|r| {
            let gone = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
            let keys = r.list(Reader::u64)?.into_iter().collect();
            Ok(Inherit { gone, keys, baseline: None })
        })?;
        Ok(())
    }
}

pub struct HistoryWriter {
    table: u32,
    decoder: Decoder,
    declared: Declared,
    began_last: Vec<u64>,
    carried: HashMap<u64, (i32, u64, i64, bool)>,
    open_spans: HashMap<u64, (i32, u64, i64, bool)>,
}

impl HistoryWriter {
    pub(crate) fn new(table: u32) -> HistoryWriter {
        HistoryWriter { table, decoder: Decoder::default(), declared: Declared::default(), began_last: Vec::new(), carried: HashMap::new(), open_spans: HashMap::new() }
    }

    pub(crate) fn carry_spans(&mut self, spans: HashMap<u64, (i32, u64, i64, bool)>) {
        self.carried = spans;
    }

    pub(crate) fn snapshot_spans(&self) -> HashMap<u64, (i32, u64, i64, bool)> {
        self.open_spans.clone()
    }

    pub(crate) fn has_began_last(&self) -> bool {
        !self.began_last.is_empty()
    }

    pub(crate) fn hour(&mut self, tables: &mut FormTables<'_>, hour: i32, bytes: &[u8], name: &str) -> io::Result<()> {
        let records = self.decoder.hour(hour, bytes).map_err(|why| invalid(format!("{name}: the history hour does not read: {why:?}")))?;
        if records.is_empty() {
            for key in self.began_last.drain(..) {
                if let Some(presence) = self.declared.open.get_mut(&key) {
                    presence.began = false;
                }
            }
            self.carried.clear();
            return Ok(());
        }
        let (said, seed) = Said::of(&records);
        let next_light = said.light.clone().unwrap_or_else(|| self.declared.light.clone());
        let light_changed = next_light != self.declared.light;
        let standing = light_changed.then(|| standing(tables, &next_light)).flatten();
        if !seed && next_light == Light::Lit {
            for key in self.began_last.drain(..) {
                if let Some(presence) = self.declared.open.get_mut(&key) {
                    presence.began = false;
                }
            }
            let table = tables.state(self.table);
            if let Some(standing) = standing {
                table.standing(standing);
            }
            for &key in &said.absent {
                if said.presented.contains_key(&key) {
                    continue;
                }
                if self.declared.open.remove(&key).is_some()
                    && let Some(ordinal) = table.ordinal(Key::from(key)).filter(|&ordinal| table.is_alive(ordinal))
                {
                    table.died(ordinal);
                }
                self.open_spans.remove(&key);
            }
            for (key, presence) in said.presented {
                let continues = self.declared.open.get(&key).is_some_and(|before| !presence.began && presence.lane == before.lane && presence.id == before.id);
                if !continues {
                    let ordinal = table.born(Key::from(key));
                    let carried = self.carried.get(&key).filter(|&&(_, lane, id, _)| !presence.began && lane == presence.lane && id == presence.id);
                    let (from, held_before) = carried.map_or((hour, !presence.began), |&(from, _, _, held_before)| (from, held_before));
                    table.set(ordinal, SPAN_FROM, FileCell::number(i64::from(from)));
                    table.set(ordinal, SPAN_BEGAN, FileCell::number(i64::from(presence.began)));
                    table.set(ordinal, LANE, FileCell::number(presence.lane as i64));
                    table.set(ordinal, ID, FileCell::number(presence.id));
                    table.set(ordinal, HELD_BEFORE, FileCell::number(i64::from(held_before)));
                    self.open_spans.insert(key, (from, presence.lane, presence.id, held_before));
                }
                if presence.began {
                    self.began_last.push(key);
                }
                self.declared.open.insert(key, presence);
            }
            self.declared.light = next_light;
            self.carried.clear();
            return Ok(());
        }
        let now = if seed { said.declare(&Declared { light: self.declared.light.clone(), open: BTreeMap::new() }) } else { said.declare(&self.declared) };
        let ended: Vec<u64> = history::ends(&self.declared, &now).collect();
        let opened: Vec<(u64, history::Presence)> = history::opens(&self.declared, &now).collect();
        let table = tables.state(self.table);
        if let Some(standing) = standing {
            table.standing(standing);
        }
        let reopened: HashSet<u64> = opened.iter().map(|(key, _)| *key).collect();
        for key in ended.into_iter().filter(|key| !reopened.contains(key)) {
            if let Some(ordinal) = table.ordinal(Key::from(key)).filter(|&ordinal| table.is_alive(ordinal)) {
                table.died(ordinal);
            }
            self.open_spans.remove(&key);
        }
        self.began_last.clear();
        for (key, presence) in opened {
            let ordinal = table.born(Key::from(key));
            let carried = self.carried.get(&key).filter(|&&(_, lane, id, _)| !presence.began && lane == presence.lane && id == presence.id);
            let (from, held_before) = carried.map_or((hour, !presence.began), |&(from, _, _, held_before)| (from, held_before));
            table.set(ordinal, SPAN_FROM, FileCell::number(i64::from(from)));
            table.set(ordinal, SPAN_BEGAN, FileCell::number(i64::from(presence.began)));
            table.set(ordinal, LANE, FileCell::number(presence.lane as i64));
            table.set(ordinal, ID, FileCell::number(presence.id));
            table.set(ordinal, HELD_BEFORE, FileCell::number(i64::from(held_before)));
            self.open_spans.insert(key, (from, presence.lane, presence.id, held_before));
            if presence.began {
                self.began_last.push(key);
            }
        }
        self.declared = now;
        self.carried.clear();
        Ok(())
    }

    pub(crate) fn save(&self, w: &mut Writer) {
        crate::save::declared(w, &self.declared);
        for key in self.declared.open.keys() {
            w.opt(&self.open_spans.get(key), |w, span| {
                crate::save::hour(w, span.0);
                w.bool(span.3);
            });
        }
        self.decoder.put(w);
    }

    pub(crate) fn load(&mut self, r: &mut widget_data::model::Reader<'_>) -> Result<(), widget_data::model::CodecError> {
        self.declared = crate::save::declared_of(r)?;
        self.open_spans.clear();
        for (&key, presence) in &self.declared.open {
            if let Some((from, held_before)) = r.opt(|r| Ok((crate::save::hour_of(r)?, r.bool()?)))? {
                self.open_spans.insert(key, (from, presence.lane, presence.id, held_before));
            }
        }
        self.began_last = self.declared.open.iter().filter(|(_, p)| p.began).map(|(&k, _)| k).collect();
        self.decoder = Decoder::take(r)?;
        Ok(())
    }
}
