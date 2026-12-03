use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::sync::Arc;

use dataset::history::{self, Declared, Said};
use dataset::stream::{Dark, Decoder, Reading};
use dataset::stream_out::Light;
use dataset::stream_replay::{SeriesEvent, SeriesReplay};
use recording_format::forms::{SPAN_BEGAN, SPAN_FROM, SPAN_VALUES, total_number, total_status};
use recording_format::{Cell as FileCell, Key, Standing};
use recording_writer::FormTables;
use widget_core::model::Writer;

pub const LANE: u16 = SPAN_VALUES;
pub const ID: u16 = SPAN_VALUES + 1;
pub const HELD_BEFORE: u16 = SPAN_VALUES + 2;

pub const VALUE: u8 = 0;
pub const AT_LEAST: u8 = 1;
pub const MISSING: u8 = 2;

fn invalid(what: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

pub fn standing(tables: &mut FormTables<'_>, light: &Light) -> Option<Standing> {
    match light {
        Light::Never => None,
        Light::Lit => Some(Standing::Complete),
        Light::Dark(Dark::Gap(why)) => Some(Standing::NotRecorded(tables.lexicon().id(why))),
        Light::Dark(Dark::Blind(why)) => Some(Standing::Unavailable(tables.lexicon().id(why))),
    }
}

pub fn reading_status(reading: &Reading) -> (Option<i64>, Vec<u8>) {
    let mut w = Writer::default();
    let number = match reading {
        Reading::Value(value) => {
            w.u8(VALUE);
            Some(*value)
        }
        Reading::AtLeast(value, why) => {
            w.u8(AT_LEAST);
            w.str(why);
            Some(*value)
        }
        Reading::Missing(why) => {
            w.u8(MISSING);
            w.str(why);
            None
        }
    };
    (number, w.bytes)
}

pub(crate) struct SeriesWriter {
    table: u32,
    decoder: Decoder,
    replay: SeriesReplay,
    light: Light,
}

impl SeriesWriter {
    pub(crate) fn new(table: u32) -> SeriesWriter {
        SeriesWriter { table, decoder: Decoder::default(), replay: SeriesReplay::default(), light: Light::Never }
    }

    pub(crate) fn hour(&mut self, tables: &mut FormTables<'_>, hour: i32, bytes: &[u8], name: &str) -> io::Result<()> {
        let records = self.decoder.hour(hour, bytes).map_err(|why| invalid(format!("{name}: the series hour does not read: {why:?}")))?;
        let mut set: BTreeMap<u64, Option<Reading>> = BTreeMap::new();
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
        let table = tables.state(self.table);
        if let Some(standing) = standing {
            table.standing(standing);
        }
        for (key, reading) in set {
            let key = Key::from(key);
            match reading {
                Some(reading) => {
                    let ordinal = table.born(key);
                    let (number, status) = reading_status(&reading);
                    if let Some(number) = number {
                        table.set(ordinal, total_number(0), FileCell::number(number));
                    }
                    table.set(ordinal, total_status(0), FileCell::bytes(&status));
                }
                None => {
                    if let Some(ordinal) = table.ordinal(key).filter(|&ordinal| table.is_alive(ordinal)) {
                        table.died(ordinal);
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) fn save(&self, w: &mut Writer) {
        crate::save::series(w, &self.replay, &self.light);
        self.decoder.put(w);
    }

    pub(crate) fn load(&mut self, r: &mut widget_core::model::Reader<'_>) -> Result<(), widget_core::model::CodecError> {
        let (replay, light) = crate::save::series_of(r)?;
        self.replay = replay;
        self.light = light;
        self.decoder = Decoder::take(r)?;
        Ok(())
    }
}

pub(crate) struct HistoryWriter {
    table: u32,
    decoder: Decoder,
    declared: Declared,
    carried: HashMap<u64, (i32, u64, i64)>,
}

impl HistoryWriter {
    pub(crate) fn new(table: u32) -> HistoryWriter {
        HistoryWriter { table, decoder: Decoder::default(), declared: Declared::default(), carried: HashMap::new() }
    }

    pub(crate) fn carry_spans(&mut self, spans: HashMap<u64, (i32, u64, i64)>) {
        self.carried = spans;
    }

    pub(crate) fn hour(&mut self, tables: &mut FormTables<'_>, hour: i32, bytes: &[u8], name: &str) -> io::Result<()> {
        let records = self.decoder.hour(hour, bytes).map_err(|why| invalid(format!("{name}: the history hour does not read: {why:?}")))?;
        let (said, seed) = Said::of(&records);
        let now = if seed { said.declare(&Declared { light: self.declared.light.clone(), open: BTreeMap::new() }) } else { said.declare(&self.declared) };
        let ended: Vec<u64> = history::ends(&self.declared, &now).collect();
        let opened: Vec<(u64, history::Presence)> = history::opens(&self.declared, &now).collect();
        let standing = (now.light != self.declared.light).then(|| standing(tables, &now.light)).flatten();
        let table = tables.state(self.table);
        if let Some(standing) = standing {
            table.standing(standing);
        }
        let reopened: HashSet<u64> = opened.iter().map(|(key, _)| *key).collect();
        for key in ended.into_iter().filter(|key| !reopened.contains(key)) {
            if let Some(ordinal) = table.ordinal(Key::from(key)).filter(|&ordinal| table.is_alive(ordinal)) {
                table.died(ordinal);
            }
        }
        for (key, presence) in opened {
            let ordinal = table.born(Key::from(key));
            let from = self.carried.get(&key).filter(|&&(_, lane, id)| !presence.began && lane == presence.lane && id == presence.id).map_or(hour, |&(from, ..)| from);
            table.set(ordinal, SPAN_FROM, FileCell::number(i64::from(from)));
            table.set(ordinal, SPAN_BEGAN, FileCell::number(i64::from(presence.began)));
            table.set(ordinal, LANE, FileCell::number(presence.lane as i64));
            table.set(ordinal, ID, FileCell::number(presence.id));
            table.set(ordinal, HELD_BEFORE, FileCell::number(i64::from(!presence.began)));
        }
        self.declared = now;
        self.carried.clear();
        Ok(())
    }

    pub(crate) fn save(&self, w: &mut Writer) {
        crate::save::declared(w, &self.declared);
        self.decoder.put(w);
    }

    pub(crate) fn load(&mut self, r: &mut widget_core::model::Reader<'_>) -> Result<(), widget_core::model::CodecError> {
        self.declared = crate::save::declared_of(r)?;
        self.decoder = Decoder::take(r)?;
        Ok(())
    }
}
