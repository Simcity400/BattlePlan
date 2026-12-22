use std::collections::{BTreeMap, BTreeSet};
use widget_data::hash::HashMap;
use widget_data::missing::Missing;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use dataset::{Descriptor, State};
use widget_data::model::{Cell, Paint, RowKey, Table};
use widget_data::{Art, TextValue, Value};

use crate::{Beside, Side};

pub(crate) const UNNAMED: &str = "This chart reads no country names (world.countries), so its lines are not named.";
const NOT_HELD: &str = "world.countries holds no country in this line's slot at this hour.";
pub(crate) const NO_HISTORY: &str = "This chart reads world.countries, which names a slot's holder only at the playhead, so values recorded earlier are not given to a country; a picture over time reads world.holders.";
pub(crate) const NO_NAME: &str = "This recording does not hold this name.";
const UNREASONED: &str = "The recording gives no reason.";

fn reason(text: &str) -> widget_data::Reason {
    dataset::rows::reason(if text.trim().is_empty() { UNREASONED } else { text })
}

#[derive(Clone, Debug)]
struct Stint {
    slot: u64,
    first: i32,
    last: Option<i32>,
    row: usize,
    country: usize,
}

impl Stint {
    fn covers(&self, hour: i32) -> bool {
        self.first <= hour && self.last.is_none_or(|last| hour <= last)
    }
}

#[derive(Clone, Debug)]
struct Country {
    id: Arc<str>,
    latest: usize,
    seed: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holding<T = usize> {
    One(T),
    Nobody,
    Many,
}

#[derive(Clone, Debug, Default)]
pub struct Tenancy {
    stints: Vec<Stint>,
    by_slot: HashMap<u64, Vec<usize>>,
    countries: Vec<Country>,
    by_tag: HashMap<Arc<str>, Vec<usize>>,
    by_id: HashMap<Arc<str>, usize>,
    edges: BTreeSet<i32>,
}

fn whole(cell: &Cell) -> Option<i64> {
    cell.value().and_then(Value::measured).and_then(|f| i64::try_from(f.trunc()).ok())
}

fn line_id(id: String) -> Arc<str> {
    if id.parse::<u64>().is_ok() || id.starts_with("part") { Arc::from(format!("{id}#")) } else { Arc::from(id) }
}

impl Tenancy {
    fn read(table: &Table) -> Option<Tenancy> {
        let slot_col = table.column(dataset::holders::SLOT.key)?;
        let first_col = table.column(dataset::holders::FIRST.key)?;
        let last_col = table.column(dataset::holders::LAST.key)?;
        let tag_col = table.column(dataset::TAG.key);
        let mut out = Tenancy::default();
        let mut tags: BTreeMap<Arc<str>, Vec<usize>> = BTreeMap::new();
        for (row, held) in table.rows().iter().enumerate() {
            let tag = tag_col.and_then(|c| table.cell(row, c).text()).and_then(TextValue::text).map(|t| Arc::from(t.as_str())).or_else(|| held.key.as_str().split_once('#').map(|(tag, _)| Arc::from(tag)));
            let slot = whole(table.cell(row, slot_col)).and_then(|s| u64::try_from(s).ok());
            let first = whole(table.cell(row, first_col)).and_then(|f| i32::try_from(f).ok());
            let (Some(tag), Some(slot), Some(first)) = (tag, slot, first) else { continue };
            let last = whole(table.cell(row, last_col)).and_then(|l| i32::try_from(l).ok());
            out.edges.insert(first);
            if let Some(after) = last.and_then(|l| l.checked_add(1)) {
                out.edges.insert(after);
            }
            tags.entry(tag).or_default().push(out.stints.len());
            out.stints.push(Stint { slot, first, last, row, country: 0 });
        }
        for (tag, mut held) in tags {
            held.sort_by_key(|&at| (out.stints[at].first, out.stints[at].slot));
            let mut reach: Option<i64> = None;
            let mut overlaps = false;
            for &at in &held {
                let stint = &out.stints[at];
                overlaps |= reach.is_some_and(|r| i64::from(stint.first) <= r);
                reach = Some(reach.unwrap_or(i64::MIN).max(stint.last.map_or(i64::MAX, i64::from)));
            }
            let mut ids: BTreeMap<Arc<str>, Vec<usize>> = BTreeMap::new();
            let has_current = held.iter().any(|&at| out.stints[at].last.is_none());
            for &at in &held {
                let id = if overlaps { line_id(format!("{tag}#{}", out.stints[at].slot)) } else { line_id(tag.to_string()) };
                ids.entry(id).or_default().push(at);
            }
            for (id, stints) in ids {
                let country = out.countries.len();
                let latest = stints.iter().copied().max_by_key(|&at| out.stints[at].first).unwrap_or(stints[0]);
                let seed = out.stints[stints[0]].slot;
                for &at in &stints {
                    out.stints[at].country = country;
                }
                if !has_current || stints.iter().any(|&at| out.stints[at].last.is_none()) {
                    out.by_tag.entry(Arc::clone(&tag)).or_default().push(country);
                }
                out.by_id.insert(Arc::clone(&id), country);
                out.countries.push(Country { id, latest: out.stints[latest].row, seed });
            }
        }
        for (at, stint) in out.stints.iter().enumerate() {
            out.by_slot.entry(stint.slot).or_default().push(at);
        }
        for held in out.by_slot.values_mut() {
            held.sort_by_key(|&at| out.stints[at].first);
        }
        Some(out)
    }

    fn stint_at(&self, slot: u64, hour: i32) -> Holding<&Stint> {
        let mut found = self.by_slot.get(&slot).into_iter().flatten().map(|&at| &self.stints[at]).filter(|s| s.covers(hour));
        match (found.next(), found.next()) {
            (None, _) => Holding::Nobody,
            (Some(one), None) => Holding::One(one),
            (Some(_), Some(_)) => Holding::Many,
        }
    }

    pub fn at(&self, slot: u64, hour: i32) -> Holding {
        match self.stint_at(slot, hour) {
            Holding::One(stint) => Holding::One(stint.country),
            Holding::Many => Holding::Many,
            Holding::Nobody => Holding::Nobody,
        }
    }

    pub fn timeline(&self, slot: u64, from: i32, to: i32) -> Vec<(i32, i32, Holding)> {
        if from > to {
            return Vec::new();
        }
        let mut cuts: BTreeSet<i32> = BTreeSet::from([from]);
        for stint in self.by_slot.get(&slot).into_iter().flatten().map(|&at| &self.stints[at]) {
            for cut in [Some(stint.first), stint.last.and_then(|l| l.checked_add(1))].into_iter().flatten() {
                if cut > from && cut <= to {
                    cuts.insert(cut);
                }
            }
        }
        let cuts: Vec<i32> = cuts.into_iter().collect();
        let mut out: Vec<(i32, i32, Holding)> = Vec::with_capacity(cuts.len());
        for (i, &a) in cuts.iter().enumerate() {
            let z = cuts.get(i + 1).map_or(to, |next| next - 1);
            let held = self.at(slot, a);
            match out.last_mut() {
                Some(last) if last.2 == held => last.1 = z,
                _ => out.push((a, z, held)),
            }
        }
        out
    }

    pub fn changes_in(&self, after: i32, through: i32) -> bool {
        after < through && self.edges.range(after.saturating_add(1)..=through).next().is_some()
    }

    pub fn countries(&self, tag: &str) -> &[usize] {
        if let Some(country) = self.by_id.get(tag) {
            return std::slice::from_ref(country);
        }
        if let Some(countries) = self.by_tag.get(tag) {
            return countries;
        }
        let Some((raw, slot)) = qualified(tag) else { return &[] };
        let Some(countries) = self.by_tag.get(raw) else { return &[] };
        let Some(held) = self.by_slot.get(&slot) else { return &[] };
        for &at in held {
            let country = &self.stints[at].country;
            if countries.contains(country) {
                return std::slice::from_ref(country);
            }
        }
        &[]
    }

    pub fn id(&self, country: usize) -> &Arc<str> {
        &self.countries[country].id
    }

    pub fn seed(&self, country: usize) -> u64 {
        self.countries[country].seed
    }

    pub fn country(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    pub(crate) fn slots(&self, tag: &str, hour: Option<i32>) -> Vec<u64> {
        let selected = self.countries(tag);
        let pinned = qualified(tag).map(|(_, slot)| slot);
        let mut slots: Vec<u64> = self.stints.iter()
            .filter(|s| hour.map_or_else(|| s.last.is_none(), |at| s.covers(at)))
            .filter(|s| pinned.is_none_or(|slot| s.slot == slot) && selected.contains(&s.country))
            .map(|s| s.slot)
            .collect();
        slots.sort_unstable();
        slots.dedup();
        slots
    }

    pub fn stints(&self, country: usize, from: i32, to: i32) -> Vec<(u64, i32, i32)> {
        let mut out: Vec<(u64, i32, i32)> = self.stints.iter().filter(|s| s.country == country && s.first <= to && s.last.is_none_or(|l| l >= from)).map(|s| (s.slot, s.first.max(from), s.last.map_or(to, |l| l.min(to)))).collect();
        out.sort_by_key(|&(_, a, _)| a);
        out
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Other,
    Countries,
    Holders,
}

#[derive(Clone, Debug, Default)]
pub struct Labels {
    state: Option<Arc<State>>,
    country_colours: Option<crate::CountryColours>,
    why: Option<Missing>,
    held: Arc<Seats>,
    source: Option<&'static str>,
    kind: Kind,
    or: Option<Box<Labels>>,
}

#[derive(Debug, Default)]
struct Seats {
    slots: HashMap<u64, usize>,
    many: HashMap<u64, Vec<usize>>,
    tenancy: Option<Tenancy>,
}

static SEATS: Mutex<Vec<(Weak<State>, Arc<Seats>)>> = Mutex::new(Vec::new());

impl Seats {
    fn of(state: &Arc<State>) -> Arc<Seats> {
        let found = |all: &[(Weak<State>, Arc<Seats>)]| all.iter().find(|(of, _)| std::ptr::eq(of.as_ptr(), Arc::as_ptr(state))).map(|(_, seats)| Arc::clone(seats));
        if let Some(seats) = found(&SEATS.lock().unwrap_or_else(PoisonError::into_inner)) {
            return seats;
        }
        let read = Arc::new(Seats::read(&state.table));
        let mut all = SEATS.lock().unwrap_or_else(PoisonError::into_inner);
        let (kept, gone) = std::mem::take(&mut *all).into_iter().partition(|(of, _)| of.strong_count() > 0);
        *all = kept;
        let seats = found(&all).unwrap_or_else(|| {
            all.push((Arc::downgrade(state), Arc::clone(&read)));
            read
        });
        drop(all);
        drop::<Vec<_>>(gone);
        seats
    }

    fn read(table: &Table) -> Seats {
        let Some(tenancy) = Tenancy::read(table) else {
            let slots = table.rows().iter().enumerate().filter_map(|(at, row)| Some((slot_of(&row.key)?, at))).collect();
            return Seats { slots, ..Seats::default() };
        };
        let mut slots: HashMap<u64, usize> = HashMap::default();
        let mut many: HashMap<u64, Vec<usize>> = HashMap::default();
        for stint in tenancy.stints.iter().filter(|s| s.last.is_none()) {
            if let Some(held) = many.get_mut(&stint.slot) {
                held.push(stint.row);
            } else if let Some(was) = slots.remove(&stint.slot) {
                many.insert(stint.slot, vec![was, stint.row]);
            } else {
                slots.insert(stint.slot, stint.row);
            }
        }
        Seats { slots, many, tenancy: Some(tenancy) }
    }
}

type Look = (TextValue, Option<Paint>, Option<Art>);

pub(crate) fn qualified(tag: &str) -> Option<(&str, u64)> {
    let (raw, slot) = tag.rsplit_once('#')?;
    Some((raw, slot.parse().ok()?))
}

fn slot_of(key: &RowKey) -> Option<u64> {
    qualified(key.as_str()).map(|(_, slot)| slot)
}

impl Labels {
    pub fn of(beside: &Beside<'_>) -> Labels {
        if let Some(side) = beside.of(&dataset::holders::HOLDERS) {
            return match side {
                Side::Without(why) => Labels { why: Some(why.clone()), kind: Kind::Holders, ..Labels::default() },
                Side::Read(state) => Labels { kind: Kind::Holders, country_colours: beside.country_colours.cloned(), ..Labels::read(state) },
            };
        }
        match beside.of(&dataset::countries::COUNTRIES) {
            None => Labels { why: Some(Missing::whole(UNNAMED)), ..Labels::default() },
            Some(Side::Without(why)) => Labels { why: Some(why.clone()), kind: Kind::Countries, ..Labels::default() },
            Some(Side::Read(state)) => Labels { kind: Kind::Countries, country_colours: beside.country_colours.cloned(), ..Labels::read(state) },
        }
    }

    pub fn from(beside: &Beside<'_>, labels: &'static Descriptor) -> Labels {
        if labels.name == dataset::countries::COUNTRIES.name || labels.name == dataset::holders::HOLDERS.name {
            return Labels::of(beside);
        }
        let source = Some(labels.name);
        match beside.of(labels) {
            None => Labels { why: Some(Missing::whole(format!("This chart reads no names from {}, so its lines are not named.", labels.name))), source, ..Labels::default() },
            Some(Side::Without(why)) => Labels { why: Some(why.clone()), source, ..Labels::default() },
            Some(Side::Read(state)) => Labels { source, ..Labels::read(state) },
        }
    }

    pub fn factions(members: &Arc<State>) -> Labels {
        let table = &members.table;
        let Some(faction) = table.column(dataset::factions::FACTION.key) else { return Labels::default() };
        let mut slots = HashMap::default();
        if members.missing.is_none() {
            for row in 0..table.len() {
                if let Cell::Text(TextValue::Known(key)) = table.cell(row, faction)
                    && let Some((_, id)) = qualified(key.as_str())
                {
                    slots.insert(id, row);
                }
            }
        }
        Labels { state: Some(Arc::clone(members)), held: Arc::new(Seats { slots, ..Seats::default() }), source: Some(dataset::factions::FACTIONS.name), ..Labels::default() }
    }

    pub fn or_else(self, fallback: Labels) -> Labels {
        Labels { or: Some(Box::new(fallback)), ..self }
    }

    pub fn read(state: &Arc<State>) -> Labels {
        if let Some(why) = &state.missing {
            return Labels { why: Some(why.clone()), ..Labels::default() };
        }
        let held = Seats::of(state);
        let kind = if held.tenancy.is_some() { Kind::Holders } else { Kind::Other };
        Labels { state: Some(Arc::clone(state)), held, kind, ..Labels::default() }
    }

    pub fn tenancy(&self) -> Option<&Tenancy> {
        self.held.tenancy.as_ref()
    }

    pub(crate) fn countries_only(&self) -> bool {
        self.kind == Kind::Countries && self.held.tenancy.is_none()
    }

    pub(crate) fn why(&self) -> Option<&Missing> {
        self.why.as_ref()
    }

    fn cells(&self, row: usize) -> Look {
        let Some(state) = self.state.as_ref() else { return (TextValue::NotRecorded(reason(UNNAMED)), None, None) };
        let t = &state.table;
        let cell = |key: &str| t.column(key).map(|c| t.cell(row, c));
        let faction = self.source == Some(dataset::factions::FACTIONS.name);
        let name = match cell(if faction { dataset::factions::FACTION_NAME.key } else { dataset::NAME.key }) {
            Some(Cell::Text(text)) => text.clone(),
            _ => TextValue::NotRecorded(reason(NO_NAME)),
        };
        let paint = if faction {
            None
        } else {
            widget_data::series::country_paint(self.country_colours.as_ref(), t.rows()[row].key.as_str())
                .or_else(|| cell(dataset::PAINT.key).and_then(Cell::paint))
        };
        let art = match cell(if faction { dataset::factions::FACTION_FLAG.key } else { dataset::ART.key }) {
            Some(Cell::Art(art)) => Some(art.clone()),
            _ => None,
        };
        (name, paint, art)
    }

    fn tag_of(&self, row: usize) -> String {
        let Some(state) = self.state.as_ref() else { return String::new() };
        let t = &state.table;
        let named = t.column(dataset::TAG.key).and_then(|c| t.cell(row, c).text()).and_then(TextValue::text).map(|text| text.as_str().to_owned());
        named.unwrap_or_else(|| t.rows()[row].key.as_str().split(['#', '@']).next().unwrap_or("").to_owned())
    }

    fn unheld(&self) -> TextValue {
        let why = match (&self.why, self.source) {
            (Some(why), _) => reason(why),
            (None, Some(source)) => reason(&format!("{source} holds no name for this line at this hour.")),
            (None, None) => reason(if self.state.is_some() { NOT_HELD } else { UNNAMED }),
        };
        TextValue::NotRecorded(why)
    }

    pub fn looks(&self) -> Vec<(String, String, Option<Arc<str>>)> {
        self.held.slots.values().filter_map(|&row| {
            let (name, _, art) = self.cells(row);
            Some((self.tag_of(row), name.text()?.as_str().to_owned(), art.map(|art| art.handle)))
        }).collect()
    }

    pub fn name_ranks(&self) -> Vec<(i64, u32)> {
        let mut named: Vec<(String, u64)> = self.held.slots.iter().filter_map(|(&slot, &row)| Some((self.cells(row).0.text()?.as_str().to_lowercase(), slot))).collect();
        named.sort_unstable();
        named.into_iter().enumerate().filter_map(|(rank, (_, slot))| Some((i64::try_from(slot).ok()?, u32::try_from(rank).ok()?))).collect()
    }

    pub fn shared(&self, slot: u64) -> bool {
        self.held.many.contains_key(&slot)
    }

    pub fn vacant(&self, slot: u64) -> bool {
        matches!(self.kind, Kind::Countries | Kind::Holders) && self.why.is_none() && self.state.is_some() && !self.held.slots.contains_key(&slot) && !self.held.many.contains_key(&slot)
    }

    pub fn who(&self, key: u64) -> (TextValue, Option<Paint>, Option<Art>) {
        if self.held.many.contains_key(&key) {
            let why = reason("Two countries share this place at this hour, so its name and colour cannot be given to one of them");
            return (TextValue::NotRecorded(why), None, None);
        }
        match (self.held.slots.get(&key), &self.or) {
            (Some(&row), _) if self.state.is_some() => self.cells(row),
            (_, Some(fallback)) => fallback.who(key),
            _ => (self.unheld(), None, None),
        }
    }

    pub fn who_at(&self, key: u64, hour: i32) -> (TextValue, Option<Paint>, Option<Art>) {
        let Some(tenancy) = self.tenancy() else {
            return match self.kind {
                Kind::Countries if self.why.is_none() && self.state.is_some() => (TextValue::NotRecorded(reason(NO_HISTORY)), None, None),
                Kind::Other => self.who(key),
                Kind::Countries | Kind::Holders => (self.unheld(), None, None),
            };
        };
        self.look(tenancy.stint_at(key, hour))
    }

    fn look(&self, held: Holding<&Stint>) -> Look {
        match held {
            Holding::One(stint) => self.cells(stint.row),
            Holding::Nobody => (TextValue::NotRecorded(reason("No country held this on that date, so it is not given to a country.")), None, None),
            Holding::Many => (TextValue::NotRecorded(reason("More than one country held this on that date, so it is not given to one of them.")), None, None),
        }
    }

    pub(crate) fn former(&self, slot: u64) -> Option<(String, Look)> {
        let tenancy = self.tenancy()?;
        let last = tenancy.by_slot.get(&slot)?.iter().filter_map(|&at| tenancy.stints[at].last).max()?;
        let held = tenancy.stint_at(slot, last);
        let key = match held {
            Holding::One(stint) => format!("{}#{slot}", self.tag_of(stint.row)),
            Holding::Many => format!("#{slot}"),
            Holding::Nobody => return None,
        };
        Some((key, self.look(held)))
    }

    pub fn country_who(&self, country: usize) -> (TextValue, Option<Paint>, Option<Art>) {
        match self.tenancy() {
            Some(tenancy) => self.cells(tenancy.countries[country].latest),
            None => (self.unheld(), None, None),
        }
    }

    pub fn tag_name(&self, tag: &str) -> Option<String> {
        let slot = *self.slots(tag).first()?;
        self.who(slot).0.text().map(|name| name.as_str().to_owned())
    }

    pub fn names_of(&self, tags: &[std::sync::Arc<str>]) -> Option<String> {
        let names = tags.iter().map(|tag| self.tag_name(tag)).collect::<Option<Vec<String>>>()?;
        Some(match names.as_slice() {
            [] => return None,
            [one] => one.clone(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        })
    }

    pub fn slots(&self, tag: &str) -> Vec<u64> {
        if let Some(tenancy) = self.tenancy() {
            return tenancy.slots(tag, None);
        }
        self.state.as_ref().map(|state| dataset::rows::holders(&state.table, tag).filter_map(slot_of).collect()).unwrap_or_default()
    }

    pub fn row_key(&self, key: u64) -> Option<String> {
        if self.held.many.contains_key(&key) {
            return Some(format!("#{key}"));
        }
        let row = *self.held.slots.get(&key)?;
        if self.held.tenancy.is_some() {
            return Some(format!("{}#{key}", self.tag_of(row)));
        }
        self.state.as_ref()?.table.rows().get(row).map(|r| r.key.as_str().to_owned())
    }

    pub fn tag(&self, key: u64) -> Option<String> {
        if self.kind == Kind::Other || self.held.many.contains_key(&key) {
            return None;
        }
        let row = *self.held.slots.get(&key)?;
        let state = self.state.as_ref()?;
        let t = &state.table;
        let col = t.column(dataset::TAG.key)?;
        let tag = t.cell(row, col).text().and_then(TextValue::text)?.as_str();
        (!tag.is_empty()).then(|| tag.to_owned())
    }
}
