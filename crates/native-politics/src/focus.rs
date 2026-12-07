use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::{Definitions, NOT_OPENED};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_core::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_core::{Art, Fixed, Format, TextValue, Value};

pub const UNDATED: &str = "The focus was already complete when the list was first read, or was completed while the list was not recorded";
pub const NO_ROW: &str = "No focus row was recorded for this country";
pub const INCOMPLETE: &str = "The country's completed focus list was not recorded whole";
pub const UNREAD: &str = "The country's focus row was not recorded at this hour";
pub const NONE_IN_PROGRESS: &str = "No focus is in progress";
pub const NO_DURATION: &str = game_model::focus::NO_DURATION;
pub const NO_GAIN: &str = game_model::focus::NO_GAIN;

pub const COMPLETED: i64 = 0;
pub const CURRENT: i64 = 1;
pub const CONTINUOUS: i64 = 2;

pub static FOCUS: Descriptor = Descriptor {
    name: "politics.focus",
    version: 1,
    title: "National focus",
    shape: Shape::Table,
    key: "The holder's TAG#slot, then /current for the focus in progress (or the continuous focus, or none) and /done/<ordinal> for each completed focus in the order the recording lists them; a country with no focus row has no rows",
    columns: &[
        ColumnSpec::new("name", CellKind::Text, "The focus's name from the recording's own focus definitions and localisation, else its token as a localisation key, and the key itself where the localisation has no entry for it, as the game shows it; partial with the key where the localisation needs scripted text; not applicable on /current while no focus is in progress").label("Focus"),
        ColumnSpec::new("role", CellKind::Value, "0 for a completed focus, 1 for the national focus in progress (or none), 2 for a continuous focus").label("Role"),
        ColumnSpec::new("progress", CellKind::Value, "Days of progress on the focus in progress, as recorded; not recorded naming why; empty on a completed or continuous focus").label("Progress").unit("days").decimals(5),
        ColumnSpec::new("paused", CellKind::Value, "1 where the focus in progress is paused, else 0; empty on a completed focus").label("Paused"),
        ColumnSpec::new("completed", CellKind::Value, "The game hour a completed focus was first seen in the completed list after the list was read at the hour before: the hour by which it was completed; not recorded naming why when its completion was not seen").label("Completed"),
        ColumnSpec::new("listed", CellKind::Value, "On /current, the number of completed focuses; not recorded naming why where the completed list was not recorded whole, and then no /done rows are given").label("Completed focuses"),
        ColumnSpec::new("duration", CellKind::Value, "Duration of the national focus in progress in days from the recording's own focus cost and defines; not recorded naming why where absent; empty on a completed, continuous or empty focus").label("Duration").unit("days").decimals(5),
        ColumnSpec::new("gain", CellKind::Value, "Observed daily progress gain of the focus in progress in days from its last contiguous positive progress step; not recorded naming why before the first step; empty on a completed, continuous or empty focus").label("Daily gain").unit("days").decimals(5),
        ColumnSpec::new("art", CellKind::Art, "The focus's sprite from the recording's own content; empty where no sprite is declared").label("Icon"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, Focus or CompletedFocuses is not complete; a country whose completed list does not match its recorded count keeps its /current row with listed not recorded and no /done rows; completion hours are known only for focuses completed after the stretch's first hour while the list was read hour by hour, others are not recorded naming why",
};

pub const NAME_AT: usize = 0;
pub const ROLE_AT: usize = 1;
pub const PROGRESS_AT: usize = 2;
pub const PAUSED_AT: usize = 3;
pub const COMPLETED_AT: usize = 4;
pub const LISTED_AT: usize = 5;
pub const DURATION_AT: usize = 6;
pub const GAIN_AT: usize = 7;
pub const ART_AT: usize = 8;

const FOCUS_FIELDS: [&str; 5] = ["current", "continuous", "progress", "paused", "completed_count"];
const DONE_FIELDS: [&str; 1] = ["token"];

pub static DATASET: Dataset = Dataset {
    descriptor: &FOCUS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::Focus, columns: &FOCUS_FIELDS, keyed: false },
        Input { table: TableId::CompletedFocuses, columns: &DONE_FIELDS, keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: false,
    open: |_, facts| fold::lent(Focuses::new(facts), facts, DATASET.inputs),
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    current: Option<Option<String>>,
    continuous: Option<Option<String>>,
    progress: Option<i64>,
    paused: Option<i64>,
    count: Option<i64>,
}

#[derive(Clone, Default, PartialEq)]
struct Dated {
    list: Vec<(String, Option<i32>)>,
    whole: bool,
    contiguous: bool,
}

#[derive(Clone, Default, PartialEq)]
struct ProgressTrack {
    token: Option<String>,
    raw: Option<i64>,
    gain: Option<i64>,
    contiguous: bool,
}

#[derive(Clone)]
struct FocusLook {
    name: TextValue,
    duration: Result<Option<i64>, String>,
    art: Option<Art>,
}

pub struct Focuses {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<(u32, u32)>,
    fields: [usize; 6],
    rows: HashMap<u32, Row>,
    done: BTreeMap<u128, String>,
    dated: Kept<u32, Dated>,
    track: Kept<u32, ProgressTrack>,
    emitted: BTreeMap<u32, BTreeSet<u32>>,
    looked: HashMap<u64, Vec<(String, bool, Option<String>, FocusLook)>>,
    stale: bool,
    refused: Option<String>,
    seen: u64,
    told: Scalars,
    keyed: Keyed,
}

const SCALARS: u8 = handover::OWN;
const FOCUS_KEY: u8 = 0;
const NONE_KEY: u8 = 1;
const UNREAD_KEY: u8 = 2;
const NO_TAG: u8 = 0;

fn focus_look(names: &Names, definitions: &Definitions, token: &str, continuous: bool, tag: Option<&str>) -> FocusLook {
    match definitions.focus_details(token, continuous, tag) {
        Ok(Some(details)) => {
            let name = names.text(&details.name_key);
            let short = name.text().map(|t| t.as_str()).unwrap_or(token);
            let art = details.icon.ok().flatten().map(|sprite| dataset::art::sprite(&sprite, short));
            FocusLook { name, duration: details.duration_fixed5, art }
        }
        Ok(None) => FocusLook { name: names.text(token), duration: Ok(None), art: None },
        Err(why) if !continuous && why == NOT_OPENED => {
            let name = match definitions.focus(token) {
                Ok(Some(focus)) => names.text(&focus.name_key),
                Ok(None) | Err(_) => names.text(token),
            };
            FocusLook { name, duration: Ok(None), art: None }
        }
        Err(why) => FocusLook { name: names.text(token), duration: Err(why), art: None },
    }
}

fn focus_key(token: &str, continuous: bool, tag: Option<&str>) -> NameKey {
    NameKey::List(vec![
        NameKey::Code(FOCUS_KEY),
        NameKey::Spelling(Arc::from(token)),
        NameKey::Code(u8::from(continuous)),
        tag.map_or(NameKey::Code(NO_TAG), |tag| NameKey::Recorded(Arc::from(tag))),
    ])
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let (name, art) = match key?.list() {
        [NameKey::Code(FOCUS_KEY), NameKey::Spelling(token), NameKey::Code(continuous), tag] => {
            let look = focus_look(&facts.names, &facts.definitions, token, *continuous != 0, tag.text());
            (look.name, look.art.map_or(Cell::Empty, Cell::Art))
        }
        [NameKey::Code(NONE_KEY)] => (TextValue::NotApplicable(reason(NONE_IN_PROGRESS)), Cell::Empty),
        [NameKey::Code(UNREAD_KEY)] => (TextValue::NotRecorded(reason(UNREAD)), Cell::Empty),
        _ => return None,
    };
    Some(Named::Cells(vec![Cell::Text(name), art]))
}
const DATED: u8 = handover::OWN + 1;
const TRACK: u8 = handover::OWN + 2;

fn put_dated(dated: &Dated, w: &mut Writer) {
    w.list(&dated.list, |w, (token, completed)| {
        w.str(token);
        w.opt(completed, |w, hour| w.i64(i64::from(*hour)));
    });
    w.bool(dated.whole);
    w.bool(dated.contiguous);
}

fn dated_of(r: &mut Reader<'_>) -> Result<Dated, CodecError> {
    let list = r.list(|r| Ok((r.str()?.to_string(), r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?)))?;
    Ok(Dated { list, whole: r.bool()?, contiguous: r.bool()? })
}

fn put_track(track: &ProgressTrack, w: &mut Writer) {
    w.opt(&track.token, |w, token| w.str(token));
    w.opt(&track.raw, |w, raw| w.i64(*raw));
    w.opt(&track.gain, |w, gain| w.i64(*gain));
    w.bool(track.contiguous);
}

fn track_of(r: &mut Reader<'_>) -> Result<ProgressTrack, CodecError> {
    Ok(ProgressTrack { token: r.opt(|r| Ok(r.str()?.to_string()))?, raw: r.opt(|r| r.i64())?, gain: r.opt(|r| r.i64())?, contiguous: r.bool()? })
}

fn columns() -> Vec<Column> {
    FOCUS
        .columns
        .iter()
        .map(|c| match c.kind {
            CellKind::Value if c.decimals > 0 => Column::new(c.key, c.label).format(Format::Decimal1),
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

fn text_of(rows: &In<'_>, column: usize, slot: u32) -> Option<Option<String>> {
    let bytes = rows.opaque::<Option<Vec<u8>>>(column, slot)?.ok()?;
    Some(bytes.filter(|bytes| !bytes.is_empty()).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
}

fn value(raw: Option<i64>, why: &str) -> Cell {
    Cell::Value(raw.map_or_else(|| Value::NotRecorded(reason(why)), |raw| Value::known(Fixed::from(raw))))
}

fn fixed5(raw: Option<i64>, why: &str) -> Cell {
    Cell::Value(match raw.map(|raw| Fixed::from_i64(raw, 5)) {
        Some(Ok(days)) => Value::known(days),
        _ => Value::NotRecorded(reason(why)),
    })
}

fn duration_cell(duration: &Result<Option<i64>, String>) -> Cell {
    match duration {
        Ok(Some(raw)) => fixed5(Some(*raw), NO_DURATION),
        Ok(None) => Cell::Value(Value::NotRecorded(reason(NO_DURATION))),
        Err(why) => Cell::Value(Value::NotRecorded(reason(why))),
    }
}

impl Focuses {
    pub fn new(facts: &Facts) -> Self {
        let focus = |name| fold::column(TableId::Focus, name);
        Self {
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            shown: Shown::new(columns()),
            fields: [focus("current"), focus("continuous"), focus("progress"), focus("paused"), focus("completed_count"), fold::column(TableId::CompletedFocuses, "token")],
            rows: HashMap::new(),
            done: BTreeMap::new(),
            dated: Kept::new(),
            track: Kept::new(),
            emitted: BTreeMap::new(),
            looked: HashMap::new(),
            stale: true,
            refused: None,
            seen: u64::MAX,
            told: Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.opt(&self.refused, |w, why| w.str(why)))
    }

    fn reset(&mut self) {
        self.shown.clear();
        self.shown.refuse(None);
        self.rows.clear();
        self.done.clear();
        self.dated.clear();
        self.track.clear();
        self.emitted.clear();
        self.stale = true;
        self.refused = None;
        self.seen = u64::MAX;
    }

    fn refuse(&mut self, why: String) {
        self.stale = true;
        let dated: Vec<u32> = self.dated.iter().filter(|(_, dated)| dated.contiguous).map(|(&id, _)| id).collect();
        for id in dated {
            if let Some(dated) = self.dated.get_mut(&id) {
                dated.contiguous = false;
            }
        }
        let tracked: Vec<u32> = self.track.iter().filter(|(_, track)| track.contiguous).map(|(&id, _)| id).collect();
        for id in tracked {
            if let Some(track) = self.track.get_mut(&id) {
                track.contiguous = false;
            }
        }
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.emitted.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.refused = Some(why);
    }

    fn details(&mut self, token: &str, continuous: bool, tag: Option<&str>) -> FocusLook {
        let key_hash = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            token.hash(&mut h);
            continuous.hash(&mut h);
            tag.hash(&mut h);
            h.finish()
        };
        if let Some(entries) = self.looked.get(&key_hash)
            && let Some((_, _, _, found)) = entries.iter().find(|(t, c, tg, _)| t == token && *c == continuous && tg.as_deref() == tag)
        {
            return found.clone();
        }
        let found = focus_look(&self.names, &self.definitions, token, continuous, tag);
        self.looked.entry(key_hash).or_default().push((token.to_owned(), continuous, tag.map(str::to_owned), found.clone()));
        found
    }

    fn track_progress(&mut self, id: u32) {
        let Some(row) = self.rows.get(&id) else {
            self.track.remove(&id);
            return;
        };
        let token = row.current.as_ref().and_then(Option::as_deref);
        let raw = row.progress;
        let entry = self.track.get_or_insert_with(id, ProgressTrack::default);
        let same_focus = token.is_some() && entry.token.as_deref() == token;
        if !same_focus || !entry.contiguous {
            entry.token = token.map(str::to_owned);
            entry.raw = raw;
            entry.gain = None;
            entry.contiguous = token.is_some() && raw.is_some();
            return;
        }
        if let (Some(prev), Some(now)) = (entry.raw, raw) {
            if now != prev {
                entry.gain = (now > prev).then_some(now - prev);
            }
        } else {
            entry.gain = None;
        }
        entry.raw = raw;
        entry.contiguous = raw.is_some();
    }

    fn read_row(&self, rows: &In<'_>, slot: u32) -> Row {
        let [current, continuous, progress, paused, count, _] = self.fields;
        Row { current: text_of(rows, current, slot), continuous: text_of(rows, continuous, slot), progress: rows.number(progress, slot), paused: rows.number(paused, slot), count: rows.number(count, slot) }
    }

    fn read(&mut self, focus: &In<'_>, done: &In<'_>) -> (bool, BTreeSet<u32>, BTreeSet<u32>) {
        let mut dirty_current = BTreeSet::new();
        let mut dirty_done = BTreeSet::new();
        let all = self.stale || focus.whole || done.whole;
        if self.stale || focus.whole {
            self.rows = focus.rows().into_iter().map(|(at, key)| (key as u32, self.read_row(focus, at))).collect();
        } else {
            for &(_, key) in focus.deleted() {
                let id = key as u32;
                if self.rows.remove(&id).is_some() {
                    dirty_current.insert(id);
                    dirty_done.insert(id);
                }
            }
            for (at, key) in focus.touched() {
                let id = key as u32;
                let row = self.read_row(focus, at);
                let prev = self.rows.insert(id, row.clone());
                if prev.as_ref() != Some(&row) {
                    dirty_current.insert(id);
                    if prev.as_ref().map(|r| r.count) != Some(row.count) {
                        dirty_done.insert(id);
                    }
                }
            }
        }
        let token = self.fields[5];
        let read = |at: u32| done.text(token, at).map(|bytes| String::from_utf8_lossy(bytes).into_owned());
        if self.stale || done.whole {
            self.done = done.rows().into_iter().filter_map(|(at, key)| Some((key, read(at)?))).collect();
        } else {
            for &(_, key) in done.deleted() {
                if self.done.remove(&key).is_some() {
                    let id = (key >> 32) as u32;
                    dirty_current.insert(id);
                    dirty_done.insert(id);
                }
            }
            for (at, key) in done.touched() {
                let next = read(at);
                let same = match next {
                    Some(next) => self.done.insert(key, next.clone()).is_some_and(|was| was == next),
                    None => self.done.remove(&key).is_none(),
                };
                if !same {
                    let id = (key >> 32) as u32;
                    dirty_current.insert(id);
                    dirty_done.insert(id);
                }
            }
        }
        self.stale = false;
        (all, dirty_current, dirty_done)
    }

    fn date(&mut self, id: u32, hour: i32) {
        let row = self.rows.get(&id);
        let range = (u128::from(id) << 32)..(u128::from(id) + 1) << 32;
        let listed: Vec<(u32, &String)> = self.done.range(range).map(|(&key, token)| (key as u32, token)).collect();
        let whole = row.and_then(|row| row.count).is_some_and(|count| usize::try_from(count).ok() == Some(listed.len())) && listed.iter().enumerate().all(|(at, (ordinal, token))| *ordinal as usize == at && !token.is_empty());
        let dated = self.dated.get_or_insert_with(id, Dated::default);
        if !whole {
            dated.whole = false;
            dated.contiguous = false;
            return;
        }
        let tokens: Vec<String> = listed.into_iter().map(|(_, token)| token.clone()).collect();
        let extends = dated.contiguous && dated.list.len() <= tokens.len() && dated.list.iter().zip(&tokens).all(|((was, _), now)| was == now);
        let list = if extends {
            let mut list = std::mem::take(&mut dated.list);
            list.extend(tokens[list.len()..].iter().map(|token| (token.clone(), Some(hour))));
            list
        } else {
            let mut count: HashMap<&str, usize> = HashMap::new();
            for token in tokens.iter().chain(dated.list.iter().map(|(token, _)| token)) {
                *count.entry(token.as_str()).or_default() += 1;
            }
            let before: HashMap<&str, Option<i32>> = dated.list.iter().map(|(token, at)| (token.as_str(), *at)).collect();
            tokens.iter().map(|token| (token.clone(), if count.get(token.as_str()) == Some(&2) { before.get(token.as_str()).copied().flatten() } else { None })).collect()
        };
        dated.list = list;
        dated.whole = true;
        dated.contiguous = true;
    }

    fn emit(&mut self, holders: &Holders, slot: u32, emit_done: bool) {
        let holding = holders.holding();
        let country = holders.country(slot).filter(|_| holding.held(slot)).map(|c| c.key.as_str().to_owned());
        let id = holding.ids_of_slot(slot).find(|id| self.rows.contains_key(id));
        if !emit_done
            && let (Some(country), Some(id)) = (country.as_ref(), id)
            && self.emitted.get(&slot).is_some_and(|before| before.contains(&u32::MAX))
        {
            let tag = country.split('#').next().filter(|t| !t.is_empty());
            let row = self.rows[&id].clone();
            let (whole, done_len) = self.dated.get(&id).map_or((false, 0), |dated| (dated.whole, dated.list.len()));
            let gain = self.track.get(&id).and_then(|track| track.gain);
            let (name, role, duration, gain_cell, art, name_key) = match (&row.current, &row.continuous) {
                (Some(Some(token)), _) => {
                    let look = self.details(token, false, tag);
                    (look.name, CURRENT, duration_cell(&look.duration), fixed5(gain, NO_GAIN), look.art.map_or(Cell::Empty, Cell::Art), focus_key(token, false, tag))
                }
                (Some(None), Some(Some(token))) => {
                    let look = self.details(token, true, tag);
                    (look.name, CONTINUOUS, Cell::Empty, Cell::Empty, look.art.map_or(Cell::Empty, Cell::Art), focus_key(token, true, tag))
                }
                (Some(None), Some(None)) => (TextValue::NotApplicable(reason(NONE_IN_PROGRESS)), CURRENT, Cell::Empty, Cell::Empty, Cell::Empty, NameKey::Code(NONE_KEY)),
                _ => (TextValue::NotRecorded(reason(UNREAD)), CURRENT, Cell::Empty, Cell::Empty, Cell::Empty, NameKey::Code(UNREAD_KEY)),
            };
            let cells = vec![
                Cell::Text(name),
                Cell::Value(Value::known(Fixed::from(role))),
                if role == CURRENT { fixed5(row.progress, UNREAD) } else { Cell::Empty },
                value(row.paused.map(|p| i64::from(p != 0)), UNREAD),
                Cell::Empty,
                if whole { Cell::Value(Value::known(Fixed::from(i64::try_from(done_len).unwrap_or(i64::MAX)))) } else { Cell::Value(Value::NotRecorded(reason(INCOMPLETE))) },
                duration,
                gain_cell,
                art,
            ];
            let current = RowKey::new(format!("{country}/current"));
            self.keyed.set(&current, name_key);
            self.shown.set((slot, u32::MAX), current, cells);
            return;
        }
        let mut next: BTreeSet<u32> = BTreeSet::new();
        if let (Some(country), Some(id)) = (country, id) {
            let tag = country.split('#').next().filter(|t| !t.is_empty());
            let row = self.rows[&id].clone();
            let (whole, list) = self.dated.get(&id).map_or((false, Vec::new()), |dated| (dated.whole, dated.list.clone()));
            let gain = self.track.get(&id).and_then(|track| track.gain);
            let (name, role, duration, gain_cell, art, name_key) = match (&row.current, &row.continuous) {
                (Some(Some(token)), _) => {
                    let look = self.details(token, false, tag);
                    (look.name, CURRENT, duration_cell(&look.duration), fixed5(gain, NO_GAIN), look.art.map_or(Cell::Empty, Cell::Art), focus_key(token, false, tag))
                }
                (Some(None), Some(Some(token))) => {
                    let look = self.details(token, true, tag);
                    (look.name, CONTINUOUS, Cell::Empty, Cell::Empty, look.art.map_or(Cell::Empty, Cell::Art), focus_key(token, true, tag))
                }
                (Some(None), Some(None)) => (TextValue::NotApplicable(reason(NONE_IN_PROGRESS)), CURRENT, Cell::Empty, Cell::Empty, Cell::Empty, NameKey::Code(NONE_KEY)),
                _ => (TextValue::NotRecorded(reason(UNREAD)), CURRENT, Cell::Empty, Cell::Empty, Cell::Empty, NameKey::Code(UNREAD_KEY)),
            };
            let cells = vec![
                Cell::Text(name),
                Cell::Value(Value::known(Fixed::from(role))),
                if role == CURRENT { fixed5(row.progress, UNREAD) } else { Cell::Empty },
                value(row.paused.map(|p| i64::from(p != 0)), UNREAD),
                Cell::Empty,
                if whole { Cell::Value(Value::known(Fixed::from(i64::try_from(list.len()).unwrap_or(i64::MAX)))) } else { Cell::Value(Value::NotRecorded(reason(INCOMPLETE))) },
                duration,
                gain_cell,
                art,
            ];
            let current = RowKey::new(format!("{country}/current"));
            self.keyed.set(&current, name_key);
            self.shown.set((slot, u32::MAX), current, cells);
            next.insert(u32::MAX);
            if whole {
                for (ordinal, (token, completed)) in list.iter().enumerate() {
                    let ordinal = u32::try_from(ordinal).unwrap_or(u32::MAX - 1);
                    let look = self.details(token, false, tag);
                    let cells = vec![
                        Cell::Text(look.name),
                        Cell::Value(Value::known(Fixed::from(COMPLETED))),
                        Cell::Empty,
                        Cell::Empty,
                        value(completed.map(i64::from), UNDATED),
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        look.art.map_or(Cell::Empty, Cell::Art),
                    ];
                    let done = RowKey::new(format!("{country}/done/{ordinal}"));
                    self.keyed.set(&done, focus_key(token, false, tag));
                    self.shown.set((slot, ordinal), done, cells);
                    next.insert(ordinal);
                }
            }
        }
        for gone in self.emitted.get(&slot).map(|before| before.difference(&next).copied().collect::<Vec<_>>()).unwrap_or_default() {
            self.shown.remove((slot, gone));
        }
        if next.is_empty() {
            self.emitted.remove(&slot);
        } else {
            self.emitted.insert(slot, next);
        }
    }
}

impl Fold for Focuses {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.reset();
        }
        let holders = at.holders();
        let holding = holders.holding();
        if let Some(why) = holding.refused() {
            self.refuse(why.to_owned());
            return;
        }
        let (focus, done) = (at.input(2), at.input(3));
        if !focus.complete() {
            self.refuse(format!("National focuses are not known at this hour: {}", focus.refusal(TableId::Focus)));
            return;
        }
        if !done.complete() {
            self.refuse(format!("Completed national focuses are not known at this hour: {}", done.refusal(TableId::CompletedFocuses)));
            return;
        }
        let (all, dirty_current, dirty_done) = self.read(&focus, &done);
        let was_refused = self.refused.take().is_some();
        if was_refused {
            self.shown.refuse(None);
        }
        let holders_whole = holders.whole() || self.seen == u64::MAX || (holders.renamed() && holders.changed().is_empty());
        let holders_changed = holding.version() != self.seen || holders.renamed() || holders.whole() || !holders.changed().is_empty();
        self.seen = holding.version();
        let all_ids: Vec<u32> = if all {
            self.rows.keys().copied().chain(self.done.keys().map(|key| (key >> 32) as u32)).collect::<BTreeSet<_>>().into_iter().collect()
        } else {
            Vec::new()
        };
        if all {
            for &id in &all_ids {
                self.date(id, at.hour);
                self.track_progress(id);
            }
        } else {
            for &id in &dirty_done {
                self.date(id, at.hour);
            }
            for &id in &dirty_current {
                self.track_progress(id);
            }
        }
        self.dated.retain(|id, _| self.rows.contains_key(id));
        self.track.retain(|id, _| self.rows.contains_key(id));
        if !all && dirty_current.is_empty() && dirty_done.is_empty() && !holders_changed && !was_refused {
            return;
        }
        let full_emit = all || holders_whole || was_refused;
        let done_slots: BTreeSet<u32> = if full_emit {
            BTreeSet::new()
        } else {
            dirty_done.iter().flat_map(|&id| holding.slots_of_id(id).collect::<Vec<_>>()).chain(holders.changed().iter().copied()).collect()
        };
        let mut slots: BTreeSet<u32> = if all {
            all_ids.iter().flat_map(|&id| holding.slots_of_id(id).collect::<Vec<_>>()).collect()
        } else {
            dirty_current.iter().chain(&dirty_done).flat_map(|&id| holding.slots_of_id(id).collect::<Vec<_>>()).collect()
        };
        if full_emit {
            slots.extend(holding.slots());
            slots.extend(self.emitted.keys().copied());
        }
        slots.extend(holders.changed().iter().copied());
        for slot in slots {
            let emit_done = full_emit || done_slots.contains(&slot);
            self.emit(holders, slot, emit_done);
        }
        let unplaced = self.rows.keys().filter(|&&id| holding.slots_of_id(id).all(|slot| !holding.held(slot))).count();
        let unplaced = u32::try_from(unplaced).unwrap_or(u32::MAX);
        let refused = holding.unresolved().map(|why| reason(&why)).or_else(|| (unplaced > 0).then(|| reason("Some countries' focuses could not be placed on a holder slot at this hour")));
        self.shown.populate(Population { refused, unplaced, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.reset();
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.dated.settle();
        self.track.settle();
        self.keyed.settle();
        self.shown.take(out)
    }

    fn settle(&mut self) -> bool {
        self.dated.settle();
        self.track.settle();
        self.keyed.settle();
        self.shown.settle()
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.dated.export(DATED, out, put_dated) && self.track.export(TRACK, out, put_track) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SHOWN, DATED, TRACK, handover::KEYS])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the national focuses' loose fields are not one record".to_owned());
        };
        self.refused = handover::read("national focuses' fields", bytes, |r| r.opt(|r| Ok(r.str()?.to_string())))?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        for (slot, ordinal) in self.shown.ids() {
            self.emitted.entry(slot).or_default().insert(ordinal);
        }
        self.dated.import(DATED, records, dated_of)?;
        self.track.import(TRACK, records, track_of)?;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let dated = self.dated.changed(DATED, out, put_dated);
        let track = self.track.changed(TRACK, out, put_track);
        let keyed = self.keyed.changed(out);
        scalars && shown && dated && track && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}
