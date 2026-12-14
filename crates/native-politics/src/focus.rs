use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::{Definitions, NOT_OPENED};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Names, Scope, Scripted, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Art, Fixed, Format, TextValue, Value};

pub const UNDATED: &str = "The focus was already complete when the list was first read, or was completed while the list was not recorded";
pub const BEFORE_THE_GAME: &str = "The focus was complete when the game began, so it has no completion date";
const BEGAN_COMPLETE: i32 = i32::MIN;
pub const NO_ROW: &str = "No focus was recorded for this country";
pub const INCOMPLETE: &str = "The country's completed focus list was not recorded whole";
pub const UNREAD: &str = "This country's focus was not recorded at this hour";
pub const NONE_IN_PROGRESS: &str = "No focus is in progress; the game saves the progress made meanwhile, up to the game's limit, for the next focus";
pub const NO_DURATION: &str = game_model::focus::NO_DURATION;
pub const NO_GAIN: &str = game_model::focus::NO_GAIN;

pub const COMPLETED: i64 = 0;
pub const CURRENT: i64 = 1;
pub const CONTINUOUS: i64 = 2;

pub static FOCUS: Descriptor = Descriptor {
    name: "politics.focus",
    version: 4,
    title: "National focus",
    shape: Shape::Table,
    key: "The holder's TAG#slot, then /current for the focus in progress (or the continuous focus, or none) and /done/<ordinal> for each completed focus in the order the recording lists them; a country with no focus row has no rows",
    columns: &[
        ColumnSpec::new("name", CellKind::Text, "The focus's name from the recording's own focus definitions and localisation, else its token as a localisation key, and the key itself where the localisation has no entry for it, as the game shows it; partial with the key where the localisation needs scripted text; not applicable on /current while no focus is in progress").label("Focus"),
        ColumnSpec::new("role", CellKind::Value, "0 for a completed focus, 1 for the national focus in progress (or none), 2 for a continuous focus").label("Role"),
        ColumnSpec::new("progress", CellKind::Value, "Days of progress on the focus in progress, as recorded, or, with none in progress, the progress the game saves for the next focus; not recorded naming why; empty on a completed or continuous focus").label("Progress").unit("Days").decimals(5),
        ColumnSpec::new("paused", CellKind::Value, "1 where the focus in progress is paused, else 0; empty on a completed focus").label("Paused"),
        ColumnSpec::new("completed", CellKind::Value, "The game hour a completed focus was first seen in the completed list after the list was read at the hour before: the hour by which it was completed, kept across gaps and carried across loads; not applicable for a focus already complete at the game's first hour, NGame.START_DATE, which has no completion date; not recorded naming why when its completion was not seen").label("Completed"),
        ColumnSpec::new("listed", CellKind::Value, "On /current, the number of completed focuses; not recorded naming why where the completed list was not recorded whole, and then no /done rows are given").label("Completed Focuses"),
        ColumnSpec::new("duration", CellKind::Value, "Duration of the national focus in progress in days from the recording's own focus cost and defines; not recorded naming why where absent; empty on a completed, continuous or empty focus").label("Duration").unit("Days").decimals(5),
        ColumnSpec::new("gain", CellKind::Value, "Observed daily progress gain of the focus in progress in days from its last contiguous positive progress step, or zero once its progress has stood still through a whole day; not recorded naming why before the first step; empty on a completed, continuous or empty focus").label("Daily Gain").unit("Days").decimals(5),
        ColumnSpec::new("art", CellKind::Art, "The focus's sprite from the recording's own content; empty where no sprite is declared").label("Icon"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, Focus or CompletedFocuses is not complete; a country whose completed list does not match its recorded count keeps its /current row with listed not recorded and no /done rows; completion hours are known for focuses completed after the branch's first hour while the list was read hour by hour, and are kept across gaps and carried across loads; a focus already complete at the game's first hour was completed before the game began and has no date; a focus already complete at a later branch start, or completed in hours not read, is not recorded naming why",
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
    seed: Seed::BranchStart,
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
    since: Option<i32>,
}


#[derive(Clone)]
struct FocusLook {
    name: TextValue,
    scripted: bool,
    duration: Result<Option<i64>, String>,
    art: Option<Art>,
}

pub struct Focuses {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    scripted: Arc<Scripted>,
    hour: i32,
    shown: Shown<(u32, u32)>,
    fields: [usize; 6],
    rows: HashMap<u32, Row>,
    done: BTreeMap<u128, String>,
    dated: Kept<u32, Dated>,
    dated_rev: HashMap<u32, u64>,
    next_dated_rev: u64,
    track: Kept<u32, ProgressTrack>,
    emitted: BTreeMap<u32, BTreeSet<u32>>,
    emitted_done: HashMap<u32, (String, u32, bool, u64, bool)>,
    looked: HashMap<(String, bool, Option<String>), FocusLook>,
    stale: bool,
    from_import: bool,
    rebuilding: bool,
    refused: Option<String>,
    seen: u64,
    told: Scalars,
    keyed: Keyed,
    game_start: Option<i32>,
}

const SCALARS: u8 = handover::OWN;
const FOCUS_KEY: u8 = 0;
const NONE_KEY: u8 = 1;
const UNREAD_KEY: u8 = 2;
const NO_TAG: u8 = 0;

fn focus_look_with_key(names: &Names, definitions: &Definitions, held: (&Scripted, i32), token: &str, continuous: bool, tag: Option<&str>) -> (FocusLook, Option<String>) {
    let (scripted, hour) = held;
    match definitions.focus_details(token, continuous, tag) {
        Ok(Some(details)) => {
            let name = match tag {
                Some(tag) => names.text_in(&details.name_key, scripted, Scope::Tag(tag), hour),
                None => names.text(&details.name_key),
            };
            let scripted = names.is_scripted(&details.name_key);
            let short = name.text().map(|t| t.as_str()).unwrap_or(token);
            let art = match details.icon {
                Ok(Some(sprite)) => Some(dataset::art::standing_in(dataset::art::GOAL_UNKNOWN, dataset::art::sprite(&sprite, short))),
                Ok(None) => Some(dataset::art::sprite(dataset::art::GOAL_UNKNOWN, short)),
                Err(why) => Some(dataset::art::unknown(dataset::art::GOAL_UNKNOWN, short, &why)),
            };
            (FocusLook { name, scripted, duration: details.duration_fixed5, art }, Some(details.name_key))
        }
        Ok(None) => (FocusLook { name: names.text(token), scripted: false, duration: Ok(None), art: Some(dataset::art::sprite(dataset::art::GOAL_UNKNOWN, token)) }, None),
        Err(why) if !continuous && why == NOT_OPENED => {
            let name = match definitions.focus(token) {
                Ok(Some(focus)) => names.text(&focus.name_key),
                Ok(None) | Err(_) => names.text(token),
            };
            let short = name.text().map_or(token, |t| t.as_str());
            let art = Some(dataset::art::unknown(dataset::art::GOAL_UNKNOWN, short, &why));
            (FocusLook { name, scripted: false, duration: Ok(None), art }, None)
        }
        Err(why) => (FocusLook { name: names.text(token), scripted: false, art: Some(dataset::art::unknown(dataset::art::GOAL_UNKNOWN, token, &why)), duration: Err(why) }, None),
    }
}

fn focus_look(names: &Names, definitions: &Definitions, held: (&Scripted, i32), token: &str, continuous: bool, tag: Option<&str>) -> FocusLook {
    focus_look_with_key(names, definitions, held, token, continuous, tag).0
}

fn focus_key(token: &str, continuous: bool, tag: Option<&str>) -> NameKey {
    NameKey::List(vec![
        NameKey::Code(FOCUS_KEY),
        NameKey::Spelling(Arc::from(token)),
        NameKey::Code(u8::from(continuous)),
        tag.map_or(NameKey::Code(NO_TAG), |tag| NameKey::Recorded(Arc::from(tag))),
    ])
}

const FOCUS_STATIC_CACHE: &str = "politics.focus.static";
const FOCUS_SCRIPTED_CACHE: &str = "politics.focus.scripted";

pub fn resolve_focus(facts: &Facts, key: &NameKey, asked: i32) -> Option<(Vec<Cell>, bool)> {
    match key.list() {
        [NameKey::Code(FOCUS_KEY), NameKey::Spelling(token), NameKey::Code(continuous), tag] => {
            if let Some(Some(cached)) = facts.resolved.get_cells(FOCUS_SCRIPTED_CACHE, key)
                && let [Cell::Text(TextValue::Known(name_key)), art] = &*cached
            {
                let name = match tag.text() {
                    Some(tag) => facts.names.text_in(name_key.as_str(), &facts.scripted, Scope::Tag(tag), asked),
                    None => facts.names.text(name_key.as_str()),
                };
                let short = name.text().map(|t| t.as_str()).unwrap_or(token);
                let art = match art {
                    Cell::Art(held) => Cell::Art(Art::new(Arc::clone(&held.handle), short)),
                    other => other.clone(),
                };
                return Some((vec![Cell::Text(name), art], true));
            }
            let (look, name_key) = focus_look_with_key(&facts.names, &facts.definitions, (&facts.scripted, asked), token, *continuous != 0, tag.text());
            let art = look.art.map_or(Cell::Empty, Cell::Art);
            if look.scripted
                && let Some(name_key) = name_key
            {
                let name_key = widget_data::Text::new(name_key).map(TextValue::Known).unwrap_or_else(|_| TextValue::NotRecorded(reason(UNREAD)));
                let _ = facts.resolved.cells(FOCUS_SCRIPTED_CACHE, key, || Some(vec![Cell::Text(name_key), art.clone()]));
            }
            Some((vec![Cell::Text(look.name), art], look.scripted))
        }
        [NameKey::Code(NONE_KEY)] => Some((vec![Cell::Text(TextValue::NotApplicable(reason(NONE_IN_PROGRESS))), Cell::Empty], false)),
        [NameKey::Code(UNREAD_KEY)] => Some((vec![Cell::Text(TextValue::NotRecorded(reason(UNREAD))), Cell::Empty], false)),
        _ => None,
    }
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, asked: i32) -> Option<Named> {
    let key = key?;
    if let Some(cached) = facts.resolved.cells(FOCUS_STATIC_CACHE, key, || {
        let (cells, scripted) = resolve_focus(facts, key, asked)?;
        (!scripted).then_some(cells)
    }) {
        return Some(Named::Cells(cached.to_vec()));
    }
    let (cells, _) = resolve_focus(facts, key, asked)?;
    Some(Named::Cells(cells))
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
    w.opt(&track.since, |w, since| w.i64(i64::from(*since)));
}

fn track_of(r: &mut Reader<'_>) -> Result<ProgressTrack, CodecError> {
    Ok(ProgressTrack {
        token: r.opt(|r| Ok(r.str()?.to_string()))?,
        raw: r.opt(|r| r.i64())?,
        gain: r.opt(|r| r.i64())?,
        contiguous: r.bool()?,
        since: r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?,
    })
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
            scripted: Arc::clone(&facts.scripted),
            hour: 0,
            shown: Shown::compact(columns()),
            fields: [focus("current"), focus("continuous"), focus("progress"), focus("paused"), focus("completed_count"), fold::column(TableId::CompletedFocuses, "token")],
            rows: HashMap::new(),
            done: BTreeMap::new(),
            dated: Kept::new(),
            dated_rev: HashMap::new(),
            next_dated_rev: 0,
            track: Kept::new(),
            emitted: BTreeMap::new(),
            emitted_done: HashMap::new(),
            looked: HashMap::new(),
            stale: true,
            from_import: false,
            rebuilding: false,
            refused: None,
            seen: u64::MAX,
            told: Scalars::default(),
            keyed: Keyed::default(),
            game_start: facts.definitions.game_start().ok(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.opt(&self.refused, |w, why| w.str(why)))
    }

    fn unseen(&mut self) {
        let ids: Vec<u32> = self.dated.iter().filter(|(_, dated)| dated.contiguous).map(|(&id, _)| id).collect();
        for id in ids {
            if let Some(dated) = self.dated.get_mut(&id) {
                dated.contiguous = false;
            }
        }
        self.track.clear();
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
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
        self.emitted_done.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why.as_str())));
        self.refused = Some(why.to_string());
    }

    fn details(&mut self, token: &str, continuous: bool, tag: Option<&str>) -> FocusLook {
        let key = (token.to_owned(), continuous, tag.map(str::to_owned));
        if let Some(found) = self.looked.get(&key) {
            return found.clone();
        }
        let found = focus_look(&self.names, &self.definitions, (&self.scripted, self.hour), token, continuous, tag);
        if !found.scripted {
            self.looked.insert(key, found.clone());
        }
        found
    }

    fn track_progress(&mut self, id: u32, hour: i32) {
        let Some(row) = self.rows.get(&id) else {
            self.track.remove(&id);
            return;
        };
        let token = row.current.as_ref().and_then(Option::as_deref);
        let raw = row.progress;
        let entry = self.track.get_or_insert_with(id, ProgressTrack::default);
        let same_focus = token.is_some() && entry.token.as_deref() == token;
        if !same_focus || !entry.contiguous {
            let token = token.map(str::to_owned);
            let contiguous = token.is_some() && raw.is_some();
            if entry.since.is_none() || entry.token != token || entry.raw != raw || entry.gain.is_some() || entry.contiguous != contiguous {
                *entry = ProgressTrack { token, raw, gain: None, contiguous, since: Some(hour) };
            }
            return;
        }
        if let (Some(prev), Some(now)) = (entry.raw, raw) {
            if now != prev {
                entry.gain = (now > prev).then_some(now - prev);
                entry.since = Some(hour);
            }
        } else {
            entry.gain = None;
            entry.since = Some(hour);
        }
        entry.raw = raw;
        entry.contiguous = raw.is_some();
    }

    fn stood_still(&mut self, hour: i32) -> Vec<u32> {
        let due: Vec<u32> = self
            .track
            .iter()
            .filter(|(_, track)| track.contiguous && track.gain != Some(0) && track.since.is_some_and(|since| hour - since >= game_model::calendar::HOURS_PER_DAY))
            .map(|(&id, _)| id)
            .collect();
        for &id in &due {
            if let Some(track) = self.track.get_mut(&id) {
                track.gain = Some(0);
                track.since = Some(hour);
            }
        }
        due
    }

    fn read_row(&self, rows: &In<'_>, slot: u32) -> Row {
        let [current, continuous, progress, paused, count, _] = self.fields;
        Row { current: text_of(rows, current, slot), continuous: text_of(rows, continuous, slot), progress: rows.number(progress, slot), paused: rows.number(paused, slot), count: rows.number(count, slot) }
    }

    fn read(&mut self, focus: &In<'_>, done: &In<'_>, from_import: bool) -> (bool, BTreeSet<u32>) {
        let mut dirty = BTreeSet::new();
        let resumed_import = from_import && focus.resumed && done.resumed && !focus.moved && !done.moved;
        let all = !resumed_import && (self.stale || focus.whole || done.whole);
        if self.stale || focus.whole {
            self.rows = focus.rows().into_iter().map(|(at, key)| (key as u32, self.read_row(focus, at))).collect();
            if resumed_import {
                for &(_, key) in focus.deleted() {
                    dirty.insert(key as u32);
                }
                for (_, key) in focus.touched() {
                    dirty.insert(key as u32);
                }
            }
        } else {
            for &(_, key) in focus.deleted() {
                if self.rows.remove(&(key as u32)).is_some() {
                    dirty.insert(key as u32);
                }
            }
            for (at, key) in focus.touched() {
                let row = self.read_row(focus, at);
                if self.rows.insert(key as u32, row.clone()) != Some(row) {
                    dirty.insert(key as u32);
                }
            }
        }
        let token = self.fields[5];
        let read = |at: u32| done.text(token, at).map(|bytes| String::from_utf8_lossy(bytes).into_owned());
        if self.stale || done.whole {
            self.done = done.rows().into_iter().filter_map(|(at, key)| Some((key, read(at)?))).collect();
            if resumed_import {
                for &(_, key) in done.deleted() {
                    dirty.insert((key >> 32) as u32);
                }
                for (_, key) in done.touched() {
                    dirty.insert((key >> 32) as u32);
                }
            }
        } else {
            for &(_, key) in done.deleted() {
                if self.done.remove(&key).is_some() {
                    dirty.insert((key >> 32) as u32);
                }
            }
            for (at, key) in done.touched() {
                let next = read(at);
                let same = match next {
                    Some(next) => self.done.insert(key, next.clone()).is_some_and(|was| was == next),
                    None => self.done.remove(&key).is_none(),
                };
                if !same {
                    dirty.insert((key >> 32) as u32);
                }
            }
        }
        self.stale = false;
        (all, dirty)
    }

    fn date(&mut self, id: u32, hour: i32) {
        let game_began = self.game_start.is_some_and(|start| hour <= start);
        let row = self.rows.get(&id);
        let range = (u128::from(id) << 32)..(u128::from(id) + 1) << 32;
        let listed: Vec<(u32, &String)> = self.done.range(range).map(|(&key, token)| (key as u32, token)).collect();
        let whole = row.and_then(|row| row.count).is_some_and(|count| usize::try_from(count).ok() == Some(listed.len())) && listed.iter().enumerate().all(|(at, (ordinal, token))| *ordinal as usize == at && !token.is_empty());
        if !whole {
            if self.dated.get(&id).is_some_and(|d| !d.whole && !d.contiguous) {
                return;
            }
            let dated = self.dated.get_or_insert_with(id, Dated::default);
            let was_whole = dated.whole;
            dated.whole = false;
            dated.contiguous = false;
            if was_whole {
                self.next_dated_rev += 1;
                self.dated_rev.insert(id, self.next_dated_rev);
            }
            return;
        }
        if self.dated.get(&id).is_some_and(|d| {
            d.whole
                && d.contiguous
                && d.list.len() == listed.len()
                && d.list.iter().zip(&listed).all(|((was, _), (_, now))| was == *now)
        }) {
            return;
        }
        let tokens: Vec<String> = listed.into_iter().map(|(_, token)| token.clone()).collect();
        let dated = self.dated.get_or_insert_with(id, Dated::default);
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
            let first_read = dated.list.is_empty() && game_began;
            tokens.iter().map(|token| (token.clone(), if count.get(token.as_str()) == Some(&2) { before.get(token.as_str()).copied().flatten() } else { first_read.then_some(BEGAN_COMPLETE) })).collect()
        };
        let list_changed = !dated.whole || dated.list != list;
        dated.list = list;
        dated.whole = true;
        dated.contiguous = true;
        if list_changed {
            self.next_dated_rev += 1;
            self.dated_rev.insert(id, self.next_dated_rev);
        }
    }

    fn emit(&mut self, holders: &Holders, slot: u32) {
        let holding = holders.holding();
        let country = holders.country(slot).filter(|_| holding.held(slot)).map(|c| c.key.as_str().to_owned());
        let id = holding.ids_of_slot(slot).find(|id| self.rows.contains_key(id));
        if let (Some(country), Some(id)) = (country, id) {
            let tag = country.split('#').next().filter(|t| !t.is_empty());
            let row = self.rows[&id].clone();
            let (whole, done_len) = self.dated.get(&id).map_or((false, 0), |dated| (dated.whole, dated.list.len()));
            let dated_rev = self.dated_rev.get(&id).copied().unwrap_or(0);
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
            if self.emitted_done.get(&slot).is_some_and(|(c, i, w, r, scripted)| !*scripted && *c == country && *i == id && *w == whole && *r == dated_rev) {
                self.emitted.entry(slot).or_default().insert(u32::MAX);
                return;
            }
            let mut next: BTreeSet<u32> = BTreeSet::new();
            next.insert(u32::MAX);
            let mut any_scripted = false;
            if whole {
                let list = self.dated.get(&id).map_or_else(Vec::new, |dated| dated.list.clone());
                for (ordinal, (token, completed)) in list.iter().enumerate() {
                    let ordinal = u32::try_from(ordinal).unwrap_or(u32::MAX - 1);
                    let look = self.details(token, false, tag);
                    any_scripted |= look.scripted;
                    let cells = vec![
                        Cell::Text(look.name),
                        Cell::Value(Value::known(Fixed::from(COMPLETED))),
                        Cell::Empty,
                        Cell::Empty,
                        if *completed == Some(BEGAN_COMPLETE) { Cell::Value(Value::NotApplicable(reason(BEFORE_THE_GAME))) } else { value(completed.map(i64::from), UNDATED) },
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
            for gone in self.emitted.get(&slot).map(|before| before.difference(&next).copied().collect::<Vec<_>>()).unwrap_or_default() {
                self.shown.remove((slot, gone));
            }
            self.emitted.insert(slot, next);
            self.emitted_done.insert(slot, (country, id, whole, dated_rev, any_scripted));
            return;
        }
        self.emitted_done.remove(&slot);
        if let Some(before) = self.emitted.remove(&slot) {
            for gone in before {
                self.shown.remove((slot, gone));
            }
        }
    }
}

impl Fold for Focuses {
    fn hour(&mut self, at: &Hour<'_>) {
        let rebuilding = std::mem::take(&mut self.rebuilding);
        let from_import = std::mem::take(&mut self.from_import) && !rebuilding && !at.fresh;
        if rebuilding {
            self.refused = None;
        }
        if at.fresh {
            self.stale = true;
            self.seen = u64::MAX;
        }
        self.hour = at.hour;
        let holders = at.holders();
        let holding = holders.holding();
        if let Some(why) = holding.refused() {
            self.refuse(why.to_owned());
            return;
        }
        let (focus, done) = (at.input(2), at.input(3));
        if !focus.complete() {
            self.refuse(focus.refused("National focuses are"));
            return;
        }
        if !done.complete() {
            self.refuse(done.refused("Completed national focuses are"));
            return;
        }
        let was_refused = self.refused.take().is_some();
        let (all, dirty) = self.read(&focus, &done, from_import && !was_refused);
        if was_refused {
            self.shown.refuse(None);
        }
        let holders_changed = if from_import && !was_refused {
            holders.renamed() || holders.whole()
        } else {
            holding.version() != self.seen || holders.renamed() || holders.whole()
        };
        self.seen = holding.version();
        let ids: Vec<u32> = if all { self.rows.keys().copied().chain(self.done.keys().map(|key| (key >> 32) as u32)).collect::<BTreeSet<_>>().into_iter().collect() } else { dirty.iter().copied().collect() };
        let ids: Vec<u32> = if rebuilding {
            ids
        } else {
            for &id in &ids {
                self.date(id, at.hour);
                self.track_progress(id, at.hour);
            }
            self.dated.retain(|id, _| self.rows.contains_key(id));
            self.track.retain(|id, _| self.rows.contains_key(id));
            let still = self.stood_still(at.hour);
            ids.into_iter().chain(still).collect::<BTreeSet<_>>().into_iter().collect()
        };
        if !rebuilding && !all && ids.is_empty() && !holders_changed && !was_refused {
            return;
        }
        let mut slots: BTreeSet<u32> = ids.iter().flat_map(|&id| holding.slots_of_id(id).collect::<Vec<_>>()).collect();
        if rebuilding || all || holders_changed || was_refused {
            slots.extend(holding.slots());
            slots.extend(self.emitted.keys().copied());
        }
        slots.extend(holders.changed().iter().copied());
        for slot in slots {
            self.emit(holders, slot);
        }
        let unplaced = self.rows.keys().filter(|&&id| holding.slots_of_id(id).all(|slot| !holding.held(slot))).count();
        let unplaced = u32::try_from(unplaced).unwrap_or(u32::MAX);
        let refused = holding.unresolved().map(|why| reason(&why)).or_else(|| (unplaced > 0).then(|| reason("Some countries' focuses could not be placed on a country at this hour")));
        self.shown.populate(Population { refused, unplaced, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.unseen();
        self.rows.clear();
        self.done.clear();
        self.seen = u64::MAX;
        self.refuse(why.to_owned());
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        if seam.missed() {
            self.unseen();
        }
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.dated.settle();
        self.track.settle();
        self.keyed.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.dated.settle();
        self.track.settle();
        self.keyed.settle();
        self.shown.take_changed(out)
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

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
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
        self.emitted_done.clear();
        self.dated_rev.clear();
        self.stale = true;
        self.from_import = true;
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

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.dated.export_by_key(DATED, out, put_dated) && self.track.export_by_key(TRACK, out, put_track)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, DATED, TRACK])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the national focuses' loose fields are not one record".to_owned());
        };
        self.refused = handover::read("national focuses' fields", bytes, |r| r.opt(|r| Ok(r.str()?.to_string())))?;
        self.told.import();
        self.dated.import_by_key(DATED, records, dated_of)?;
        self.track.import_by_key(TRACK, records, track_of)?;
        self.emitted_done.clear();
        self.dated_rev.clear();
        self.stale = true;
        self.from_import = false;
        self.rebuilding = true;
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let dated = self.dated.changed_by_key(DATED, out, put_dated);
        let track = self.track.changed_by_key(TRACK, out, put_track);
        scalars && dated && track
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use dataset::definitions::{DefinitionSource, FocusDetails, Hasher, TokenOf};

    #[test]
    fn scripted_focus_caches_definition_metadata_and_updates_art_short_label() {
        struct CountingFocusDefs {
            calls: AtomicUsize,
        }
        impl DefinitionSource for CountingFocusDefs {
            fn idea(&self, _: &str) -> Result<Option<dataset::definitions::Idea>, String> { Ok(None) }
            fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
            fn decision(&self, _: &str) -> Result<Option<dataset::definitions::Decision>, String> { Ok(None) }
            fn focus(&self, _: &str) -> Result<Option<dataset::definitions::Focus>, String> { Ok(None) }
            fn focus_details(&self, token: &str, _continuous: bool, _tag: Option<&str>) -> Result<Option<FocusDetails>, String> {
                self.calls.fetch_add(1, Ordering::Relaxed);
                if token == "foc_dyn" {
                    Ok(Some(FocusDetails {
                        name_key: "FOC_DYN_KEY".to_owned(),
                        icon: Ok(Some("GFX_goal_generic_allies_build_infantry".to_owned())),
                        duration_fixed5: Ok(Some(70 * 100_000)),
                    }))
                } else {
                    Ok(None)
                }
            }
            fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
            fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<dataset::definitions::Goal>, String> { Ok(None) }
            fn leader_trait(&self, _: u32) -> Result<Option<dataset::definitions::LeaderTrait>, String> { Ok(None) }
            fn operation(&self, _: &str) -> Result<Option<dataset::definitions::Operation>, String> { Ok(None) }
            fn event(&self, _: &str) -> Result<Option<dataset::definitions::Event>, String> { Ok(None) }
            fn digest(&self, hash: &mut Hasher) { hash.update(b"counting-focus"); }
        }

        struct ScriptedFocusNames;
        impl dataset::NameSource for ScriptedFocusNames {
            fn lookup(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
            fn scripted(&self, key: &str, _: &[(&str, dataset::Arg<'_>)]) -> Option<String> {
                (key == "FOC_DYN_KEY").then(|| "[GetFocus]".to_owned())
            }
            fn digest(&self, hash: &mut Hasher) { hash.update(b"scripted-focus-names"); }
        }

        struct HourScripted;
        impl dataset::ScriptedSource for HourScripted {
            fn expand(&self, _: Scope<'_>, hour: i32, _: &str, text: &str) -> Result<String, String> {
                Ok(text.replace("[GetFocus]", if hour == 0 { "Focus Early" } else { "Focus Late" }))
            }
        }

        let defs = Arc::new(CountingFocusDefs { calls: AtomicUsize::new(0) });
        let mut facts = Facts::default();
        facts.definitions = Arc::new(Definitions::with_source(Arc::clone(&defs) as Arc<dyn DefinitionSource>));
        facts.names = Arc::new(Names::with_source(Arc::new(ScriptedFocusNames)));
        facts.scripted = Arc::new(Scripted::with_source(Arc::new(HourScripted)));

        let key = focus_key("foc_dyn", false, Some("KRR"));

        let Some(Named::Cells(cells0)) = named(&facts, "KRR#0", Some(&key), 0) else { panic!("hour 0 cells") };
        assert_eq!(cells0[0], Cell::Text(TextValue::Known(widget_data::Text::new("Focus Early").unwrap())));
        match &cells0[1] {
            Cell::Art(art) => assert_eq!(&*art.short, "Focus Early"),
            other => panic!("expected art, got {other:?}"),
        }

        let Some(Named::Cells(cells1)) = named(&facts, "KRR#0", Some(&key), 1) else { panic!("hour 1 cells") };
        assert_eq!(cells1[0], Cell::Text(TextValue::Known(widget_data::Text::new("Focus Late").unwrap())));
        match &cells1[1] {
            Cell::Art(art) => assert_eq!(&*art.short, "Focus Late", "cached scripted focus must derive art short label from current expansion"),
            other => panic!("expected art, got {other:?}"),
        }
        assert_eq!(
            defs.calls.load(Ordering::Relaxed),
            1,
            "scripted focus must not cache its own miss or repeat focus_details lookups across hours"
        );
    }
}
