use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use replay_columnar::manifest::Status;
use replay_columnar::state::Kind;
use replay_data::codec::invalid_static;
use replay_data::rows::{Field, List, NativeValue, Opaque, TableId};
use replay_columnar::store::Store;
use scene_style::ColourRole;
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Reason, Text, TextValue};

use crate::source::{Source, StoreInput};
use crate::{Descriptor, Identities, Instance, State};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seed {
    Hour,
    HourBefore,
    RunStart,
    BranchStart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stored {
    Chain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input {
    pub table: TableId,
    pub columns: &'static [&'static str],
    pub keyed: bool,
}

pub fn column(table: TableId, name: &str) -> usize {
    (0..table.field_count()).find(|&f| table.field_name(f) == Some(name)).unwrap_or_else(|| panic!("{table:?} has no field {name}"))
}

pub const COUNTRIES_ARE: &str = "Countries are";
pub const HOLDERS_UNKNOWN: &str = "Which country held this is not known at these hours";

pub const THIS_WAS: &str = "This was";

pub fn refusal_of(status: Status) -> String {
    refused_as(THIS_WAS, status)
}

pub fn refused_as(subject: &str, status: Status) -> String {
    let state = match status {
        Status::Truncated { .. } => widget_data::missing::AT_HOUR_IN_PART,
        Status::Complete | Status::NotRecorded => widget_data::missing::AT_HOUR_NOT_RECORDED,
        Status::Unavailable { .. } => widget_data::missing::AT_HOUR_NOT_AVAILABLE,
    };
    format!("{subject} {state}")
}

#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub identities: Arc<Identities>,
    pub groups: Arc<crate::army::Groups>,
    pub names: Arc<crate::Names>,
    pub scripted: Arc<crate::Scripted>,
    pub definitions: Arc<crate::definitions::Definitions>,
    pub commands: Arc<crate::commands::Commands>,
    pub tenures: Arc<crate::tenures::Tenures>,
    pub resolved: Arc<crate::keyed::Resolved>,
    pub show_hidden: bool,
}

impl Facts {
    pub fn text_in(&self, key: &str, scope: crate::Scope<'_>, hour: i32) -> widget_data::TextValue {
        self.names.text_in(key, &self.scripted, scope, hour)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seam {
    pub last: i32,
    pub first: i32,
    pub handed: i32,
}

impl Seam {
    pub fn missed(self) -> bool {
        self.first > self.last.saturating_add(1)
    }

    pub fn same_hour(self) -> bool {
        self.first == self.last
    }

    pub fn load_hour_taken_up(self) -> bool {
        self.same_hour() && self.handed == self.last
    }

    pub fn unseen(self, what: &str) -> String {
        use widget_data::date::format_day;
        if self.missed() {
            format!("{what} in the hours not recorded between {} and {}", format_day(self.last.saturating_add(1)), format_day(self.first.saturating_sub(1)))
        } else if self.same_hour() {
            format!("{what} in the hour of the load on {}, or while the game was paused there", format_day(self.first))
        } else {
            format!("{what} while the game was paused on {}", format_day(self.first))
        }
    }
}

pub struct Dataset {
    pub descriptor: &'static Descriptor,
    pub inputs: &'static [Input],
    pub stored: Stored,
    pub seed: Seed,
    pub series: bool,
    pub open: fn(&Instance, &Facts) -> Box<dyn Fold>,
}

pub trait Fold: Send {
    fn hour(&mut self, at: &Hour<'_>);

    fn gap(&mut self, reason: &str);

    fn gap_at(&mut self, hour: i32, reason: &str) {
        let _ = hour;
        self.gap(reason);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool;

    fn take_changed(&mut self, out: &mut crate::Changed) -> bool {
        let mut bytes = Vec::new();
        if !self.take(&mut bytes) {
            return false;
        }
        match crate::changed(&bytes, self.shown().table.columns().len()) {
            Ok(changed) => {
                *out = changed;
                true
            }
            Err(_) => {
                *out = crate::Changed { reset: true, ..crate::Changed::default() };
                true
            }
        }
    }

    fn settle(&mut self) -> bool {
        self.take(&mut Vec::new())
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool;

    fn settle_day(&mut self) {
        let mut bytes = Vec::new();
        let _ = self.take_day(&mut bytes);
    }

    fn fault(&self) -> Option<&str>;

    fn series(&mut self) -> Option<&mut crate::stream_out::SeriesOut> {
        None
    }

    fn shown(&self) -> &State;

    fn state(&self) -> Arc<State> {
        Arc::new(self.shown().clone())
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let _ = out;
        false
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let _ = records;
        Err("this fold keeps no state it can hand over".to_owned())
    }

    fn joined(&mut self, seam: Seam) {
        let _ = seam;
    }

    fn takes_up_load_hour(&self) -> bool {
        false
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let _ = out;
        false
    }

    fn reach(&self) -> Option<u32> {
        None
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let _ = out;
        false
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let _ = records;
        Err("this fold is handed over only whole".to_owned())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let _ = out;
        false
    }

    fn keys(&self) -> Option<&crate::keyed::Keyed> {
        None
    }

    fn keys_mut(&mut self) -> Option<&mut crate::keyed::Keyed> {
        None
    }

    fn labels(&self) -> Vec<(Arc<str>, crate::keyed::NameKey)> {
        Vec::new()
    }
}

#[derive(Clone, Copy)]
pub struct Hour<'a> {
    pub hour: i32,
    pub fresh: bool,
    pub resumed: bool,
    inputs: &'a [StoreInput],
    store: Option<&'a Store>,
    map: &'a [usize],
    before: &'a [Option<Status>],
    holders: Option<&'a Holders>,
    fields: Option<&'a [Vec<usize>]>,
    field_masks: Option<&'a [u64]>,
}

impl<'a> Hour<'a> {
    pub fn stored(hour: i32, fresh: bool, inputs: &'a [StoreInput], store: &'a Store, map: &'a [usize], before: &'a [Option<Status>]) -> Self {
        Self { hour, fresh, resumed: false, inputs, store: Some(store), map, before, holders: None, fields: None, field_masks: None }
    }

    pub fn without_tables(hour: i32, fresh: bool) -> Self {
        Self { hour, fresh, resumed: false, inputs: &[], store: None, map: &[], before: &[], holders: None, fields: None, field_masks: None }
    }

    pub fn resuming(self) -> Self {
        Self { resumed: true, ..self }
    }

    pub fn whole(self) -> Self {
        Self { fresh: true, ..self }
    }

    pub fn projecting(self, fields: &'a [Vec<usize>]) -> Self {
        Self { fields: Some(fields), field_masks: None, ..self }
    }

    pub fn projecting_with_masks(self, fields: &'a [Vec<usize>], field_masks: &'a [u64]) -> Self {
        Self { fields: Some(fields), field_masks: Some(field_masks), ..self }
    }

    pub fn lending(self, holders: &'a Holders) -> Self {
        Self { holders: Some(holders), ..self }
    }

    pub fn holders(&self) -> &'a Holders {
        self.holders.expect("a fold reads who holds what only when its dataset declares the holder tables (fold::HOLDER_TABLES) and it is opened through fold::lent")
    }

    pub fn try_holders(&self) -> Option<&'a Holders> {
        self.holders
    }

    pub fn input(&self, at: usize) -> In<'a> {
        let shared = self.map[at];
        let src = Source { input: &self.inputs[shared], store: self.store.expect("an hour with inputs holds their store") };
        let fields = self.fields.map(|fields| fields[at].as_slice());
        let field_mask = if let Some(masks) = self.field_masks {
            masks[at]
        } else {
            let mut mask = 0u64;
            let cols = fields.unwrap_or_else(|| src.columns());
            for &col in cols {
                if col < 64 {
                    mask |= 1u64 << col;
                }
            }
            mask
        };
        In { src, whole: self.fresh || src.anew(), moved: self.before[shared] != Some(src.status()), resumed: src.resumed(), fields, field_mask }
    }
}

#[derive(Clone, Copy)]
pub struct In<'a> {
    src: Source<'a>,
    pub whole: bool,
    pub moved: bool,
    pub resumed: bool,
    fields: Option<&'a [usize]>,
    field_mask: u64,
}

impl<'a> In<'a> {
    fn written(&self) -> impl Iterator<Item = &'a Vec<u32>> + use<'a> {
        let fields = self.fields;
        let field_mask = self.field_mask;
        let (written, columns) = self.src.written();
        written
            .iter()
            .zip(columns)
            .filter(move |&(_, &field)| {
                if fields.is_none() {
                    true
                } else if field < 64 {
                    (field_mask & (1u64 << field)) != 0
                } else {
                    fields.is_some_and(|fields| fields.binary_search(&field).is_ok())
                }
            })
            .map(|(slots, _)| slots)
    }

    pub fn quiet(&self) -> bool {
        !self.whole && self.src.inserted().is_empty() && self.src.deleted().is_empty() && self.written().all(Vec::is_empty)
    }

    pub fn unchanged(&self) -> bool {
        (!self.whole || self.resumed) && self.src.inserted().is_empty() && self.src.deleted().is_empty() && self.written().all(Vec::is_empty)
    }

    pub fn complete(&self) -> bool {
        self.src.status() == Status::Complete
    }

    pub fn never_recorded(&self) -> bool {
        self.src.status() == Status::NotRecorded
    }

    pub fn unrecorded(&self) -> bool {
        match self.src.status() {
            Status::NotRecorded => true,
            Status::Unavailable { .. } => self.src.reason().is_some_and(|reason| reason.ends_with(replay_data::scope::NOT_IN_SESSION)),
            Status::Complete | Status::Truncated { .. } => false,
        }
    }

    pub fn witnessed(&self, slot: u32) -> bool {
        match self.src.status() {
            Status::Complete => self.src.view().key(slot).is_some(),
            Status::Truncated { .. } => self.src.read_rows().is_some_and(|rows| rows.binary_search(&slot).is_ok()),
            Status::NotRecorded | Status::Unavailable { .. } => false,
        }
    }

    pub fn rewitnessed(&self) -> bool {
        !self.src.witnessed().is_empty()
    }

    pub fn refusal(&self) -> String {
        refusal_of(self.src.status())
    }

    pub fn refused(&self, subject: &str) -> String {
        refused_as(subject, self.src.status())
    }

    pub fn rows(&self) -> Vec<(u32, u128)> {
        let view = self.src.view();
        view.rows().filter_map(|slot| Some((slot, view.key(slot)?))).collect()
    }

    pub fn touched(&self) -> Vec<(u32, u128)> {
        let view = self.src.view();
        let mut slots: Vec<u32> = self.src.inserted().iter().chain(self.written().flatten()).copied().collect();
        slots.sort_unstable();
        slots.dedup();
        slots.into_iter().filter_map(|slot| Some((slot, view.key(slot)?))).collect()
    }

    pub fn deleted(&self) -> &'a [(u32, u128)] {
        self.src.deleted()
    }

    pub fn find(&self, key: u128) -> Option<u32> {
        self.src.slot(key)
    }

    #[inline]
    fn declared(&self, column: usize) {
        let declared = if column < 64 {
            (self.field_mask & (1u64 << column)) != 0
        } else {
            match self.fields {
                Some(fields) => fields.binary_search(&column).is_ok(),
                None => self.src.columns().contains(&column),
            }
        };
        if !declared {
            let table = self.src.table();
            panic!("a fold reads column {} of {table:?}, which its dataset does not declare (fold::Input)", table.field_name(column).unwrap_or("past the table's fields"));
        }
    }

    pub fn number(&self, column: usize, slot: u32) -> Option<i64> {
        self.declared(column);
        self.src.view().number(column, slot)
    }

    pub fn recorded(&self, column: usize, slot: u32) -> bool {
        self.declared(column);
        let view = self.src.view();
        view.key(slot).is_some() && view.recorded(column, slot)
    }

    pub fn text(&self, column: usize, slot: u32) -> Option<&'a [u8]> {
        self.declared(column);
        let view = self.src.view();
        view.text(column, slot).and_then(|id| view.string(id))
    }

    fn kind(&self, column: usize, wanted: impl Fn(Kind) -> bool, what: &str) {
        self.declared(column);
        let table = self.src.table();
        let kind = self.src.kinds()[column];
        assert!(wanted(kind), "a fold reads column {} of {table:?} as {what}, but it is {kind:?}", table.field_name(column).unwrap_or("past the table's fields"));
    }

    pub fn list(&self, column: usize, slot: u32) -> Option<&'a [u8]> {
        self.kind(column, |k| matches!(k, Kind::U32List | Kind::U64List | Kind::Opaque), "a list");
        self.src.view().list(column, slot)
    }

    pub fn opaque<T: NativeValue>(&self, column: usize, slot: u32) -> Option<std::io::Result<T>> {
        self.kind(column, |kind| kind == Kind::Opaque, "an opaque value");
        let bytes = self.src.view().list(column, slot)?;
        Some(T::from_field(Field::Opaque(Opaque::Encoded(bytes, replay_data::FORMAT_VERSION))))
    }

    pub fn u32s(&self, column: usize, slot: u32) -> Option<std::io::Result<Vec<u32>>> {
        self.kind(column, |kind| kind == Kind::U32List, "a list of u32");
        let bytes = self.src.view().list(column, slot)?;
        Some(if bytes.len() % 4 == 0 { List::<u32>::Encoded(bytes).to_vec() } else { Err(invalid_static("a list of u32 ends inside an item")) })
    }

    pub fn u64s(&self, column: usize, slot: u32) -> Option<std::io::Result<Vec<u64>>> {
        self.kind(column, |kind| kind == Kind::U64List, "a list of u64");
        let bytes = self.src.view().list(column, slot)?;
        Some(if bytes.len() % 8 == 0 { List::<u64>::Encoded(bytes).to_vec() } else { Err(invalid_static("a list of u64 ends inside an item")) })
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static VISITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub(crate) fn visit(rows: usize) {
    #[cfg(test)]
    VISITS.with(|visits| visits.set(visits.get() + rows as u64));
    #[cfg(not(test))]
    let _ = rows;
}

const UNKNOWN: u32 = u32::MAX;
const NONE: u32 = u32::MAX;
const UNKNOWN_REASONS: [&str; 3] = ["Countries were not recorded in full at these hours", "Which country each tag belonged to was not recorded in full at these hours", "Countries and which country each tag belonged to were not recorded in full at these hours"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    number: u32,
    slot: u32,
    id: u32,
}

impl Held {
    fn of(key: u128) -> Self {
        Held { number: (key >> 96) as u32, slot: (key >> 32) as u32, id: key as u32 }
    }
}

fn bump<K: Ord>(map: &mut BTreeMap<K, u32>, key: K, up: bool) -> bool {
    if up {
        *map.entry(key).or_default() += 1;
        return false;
    }
    if let Some(count) = map.get_mut(&key) {
        *count -= 1;
        if *count == 0 {
            map.remove(&key);
        }
    }
    map.is_empty()
}

fn bump_in<O: Ord + std::hash::Hash + Copy, K: Ord>(outer: &mut impl Nested<O, K>, at: O, key: K, up: bool) {
    if bump(outer.inner(at), key, up) {
        outer.drop_inner(at);
    }
}

trait Nested<O, K> {
    fn inner(&mut self, at: O) -> &mut BTreeMap<K, u32>;
    fn drop_inner(&mut self, at: O);
}

impl<O: Ord, K> Nested<O, K> for BTreeMap<O, BTreeMap<K, u32>> {
    fn inner(&mut self, at: O) -> &mut BTreeMap<K, u32> {
        self.entry(at).or_default()
    }

    fn drop_inner(&mut self, at: O) {
        self.remove(&at);
    }
}

impl<O: Eq + std::hash::Hash, K> Nested<O, K> for HashMap<O, BTreeMap<K, u32>> {
    fn inner(&mut self, at: O) -> &mut BTreeMap<K, u32> {
        self.entry(at).or_default()
    }

    fn drop_inner(&mut self, at: O) {
        self.remove(&at);
    }
}

pub enum Holder<'a> {
    One { tag: &'a str, shared: bool },
    Many(Vec<&'a str>),
}

#[derive(Default)]
pub struct Holding {
    rows: HashMap<u128, Held>,
    spelled: BTreeMap<u128, Arc<str>>,
    tags: HashMap<u32, Arc<str>>,
    refused: Option<String>,
    slot_tags: BTreeMap<u32, BTreeMap<u32, u32>>,
    tag_slots: HashMap<u32, BTreeMap<u32, u32>>,
    id_slots: HashMap<u32, BTreeMap<u32, u32>>,
    slot_ids: BTreeMap<u32, BTreeMap<u32, u32>>,
    unknown: BTreeMap<u32, u32>,
    unresolved: BTreeMap<u32, u32>,
    version: u64,
}

pub const ZERO_COUNTRY: u32 = 0;

pub const LINKS: Input = Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true };

pub const HOLDER_TABLES: [Input; 2] = [
    Input { table: TableId::TagHolders, columns: &["tag"], keyed: false },
    Input { table: TableId::TagNames, columns: &["tag"], keyed: true },
];

impl Holding {
    fn count(&mut self, held: Held, up: bool, changed: &mut BTreeSet<u32>) {
        self.version += 1;
        if held.number == UNKNOWN {
            bump(&mut self.unknown, held.slot, up);
            return;
        }
        if held.slot == NONE {
            bump(&mut self.unresolved, held.number, up);
            return;
        }
        bump_in(&mut self.slot_tags, held.slot, held.number, up);
        bump_in(&mut self.tag_slots, held.number, held.slot, up);
        changed.extend(self.tag_slots.get(&held.number).into_iter().flat_map(|slots| slots.keys().copied()));
        bump_in(&mut self.id_slots, held.id, held.slot, up);
        bump_in(&mut self.slot_ids, held.slot, held.id, up);
        changed.insert(held.slot);
    }

    fn own(&mut self, key: u128, own: Option<&[u8]>) -> bool {
        match own.filter(|text| !text.is_empty()) {
            Some(text) => {
                let text: Arc<str> = Arc::from(String::from_utf8_lossy(text).as_ref());
                self.spelled.insert(key, Arc::clone(&text)) != Some(text)
            }
            None => self.spelled.remove(&key).is_some(),
        }
    }

    fn name(&mut self, number: u32, names: &In<'_>, tag: usize) -> bool {
        let first = u128::from(number) << 96;
        let own = self.spelled.range(first..=first | ((1u128 << 96) - 1)).next().map(|(_, text)| Arc::clone(text));
        let text = own.unwrap_or_else(|| {
            let text = names.find(u128::from(number)).and_then(|slot| names.text(tag, slot)).filter(|text| !text.is_empty());
            text.map_or_else(|| Arc::from(format!("tag {number}")), |text| Arc::from(String::from_utf8_lossy(text).as_ref()))
        });
        self.tags.insert(number, Arc::clone(&text)).is_none_or(|held| held != text)
    }

    pub fn update(&mut self, holders: &In<'_>, names: &In<'_>) -> BTreeSet<u32> {
        let tag = column(TableId::TagHolders, "tag");
        let name = column(TableId::TagNames, "tag");
        let mut changed = BTreeSet::new();
        self.refused = (!holders.complete()).then(|| Self::refusal(&holders.refusal()));
        if holders.quiet() {
            return changed;
        }
        if holders.whole {
            changed.extend(self.slot_tags.keys().copied());
            let mut fresh = Holding { version: self.version + 1, refused: self.refused.take(), ..Holding::default() };
            let mut numbers = BTreeSet::new();
            for (slot, key) in holders.rows() {
                let held = Held::of(key);
                fresh.own(key, holders.text(tag, slot));
                numbers.insert(held.number);
                fresh.rows.insert(key, held);
                fresh.count(held, true, &mut changed);
            }
            for number in numbers {
                fresh.name(number, names, name);
            }
            *self = fresh;
        } else {
            let mut numbers = BTreeSet::new();
            for &(_, key) in holders.deleted() {
                if let Some(held) = self.rows.remove(&key) {
                    self.spelled.remove(&key);
                    numbers.insert(held.number);
                    self.count(held, false, &mut changed);
                }
            }
            for (slot, key) in holders.touched() {
                let held = Held::of(key);
                if self.own(key, holders.text(tag, slot)) || !self.rows.contains_key(&key) {
                    numbers.insert(held.number);
                }
                if self.rows.contains_key(&key) {
                    continue;
                }
                self.rows.insert(key, held);
                self.count(held, true, &mut changed);
            }
            for number in numbers {
                if self.name(number, names, name) {
                    changed.extend(self.tag_slots.get(&number).into_iter().flat_map(|slots| slots.keys().copied()));
                }
            }
        }
        changed
    }

    pub fn refusal(refused: &str) -> String {
        let state = refused.strip_prefix(THIS_WAS).map_or(refused, str::trim_start);
        format!("{COUNTRIES_ARE} {state}")
    }

    pub fn keyed(&mut self, key: u128, alive: bool, changed: &mut BTreeSet<u32>) {
        if !alive {
            if let Some(held) = self.rows.remove(&key) {
                self.spelled.remove(&key);
                self.count(held, false, changed);
            }
            return;
        }
        if self.rows.contains_key(&key) {
            return;
        }
        let held = Held::of(key);
        self.rows.insert(key, held);
        self.count(held, true, changed);
    }

    pub fn holder(&self, slot: u32) -> Option<Holder<'_>> {
        let tags = self.slot_tags.get(&slot)?;
        let named = |number: &u32| self.tags.get(number).map_or("", |t| &**t);
        match tags.keys().collect::<Vec<_>>().as_slice() {
            [] => None,
            [one] => Some(Holder::One { tag: named(one), shared: self.tag_slots.get(one).is_some_and(|slots| slots.len() > 1) }),
            many => Some(Holder::Many(many.iter().map(|n| named(n)).collect())),
        }
    }

    pub fn slots_of_id(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        self.id_slots.get(&id).into_iter().flat_map(|slots| slots.keys().copied())
    }

    pub fn ids_of_slot(&self, slot: u32) -> impl Iterator<Item = u32> + '_ {
        self.slot_ids.get(&slot).into_iter().flat_map(|ids| ids.keys().copied())
    }

    pub fn refused(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn held(&self, slot: u32) -> bool {
        self.slot_tags.contains_key(&slot)
    }

    pub fn slots(&self) -> impl Iterator<Item = u32> + '_ {
        self.slot_tags.keys().copied()
    }

    pub fn unresolved(&self) -> Option<String> {
        if let Some((&reason, _)) = self.unknown.first_key_value() {
            return Some(UNKNOWN_REASONS.get(reason as usize).copied().unwrap_or(HOLDERS_UNKNOWN).to_owned());
        }
        self.unresolved.first_key_value().map(|(number, _)| format!("Who holds {} is not known at this hour", self.tags.get(number).map_or("a tag", |t| &**t)))
    }
}

pub fn reason(text: &str) -> Reason {
    crate::rows::reason(text)
}

#[derive(Clone, PartialEq)]
pub struct Country {
    pub key: RowKey,
    pub cells: [Cell; 4],
}

#[derive(Default)]
pub struct Holders {
    holding: Holding,
    countries: HashMap<u32, Country>,
    changed: BTreeSet<u32>,
    whole: bool,
    renamed: bool,
    last: Option<i32>,
}

impl Holders {
    pub fn update(&mut self, holders: &In<'_>, names: &In<'_>, hour: i32, identities: &Identities) {
        let note = self.holding.unresolved();
        self.changed = self.holding.update(holders, names);
        self.whole = holders.whole;
        let unresolved_changed = self.holding.unresolved() != note;
        let first_hour = self.last.is_none();
        let identity_changed = self.last.is_some_and(|last| identities.changes_in(last.min(hour), last.max(hour)));
        self.last = Some(hour);
        self.renamed = unresolved_changed || first_hour;
        if self.renamed || self.whole {
            visit(self.holding.slot_tags.len());
            self.countries.clear();
            for &slot in self.holding.slot_tags.keys() {
                if let Some(country) = country(&self.holding, identities, slot, hour) {
                    self.countries.insert(slot, country);
                }
            }
            return;
        }
        if identity_changed {
            visit(self.holding.slot_tags.len());
            let mut any = false;
            for &slot in &self.changed {
                if !self.holding.slot_tags.contains_key(&slot) && self.countries.remove(&slot).is_some() {
                    any = true;
                }
            }
            for &slot in self.holding.slot_tags.keys() {
                let next = country(&self.holding, identities, slot, hour);
                if self.countries.get(&slot) != next.as_ref() {
                    match next {
                        Some(country) => {
                            self.countries.insert(slot, country);
                        }
                        None => {
                            self.countries.remove(&slot);
                        }
                    }
                    self.changed.insert(slot);
                    any = true;
                }
            }
            if any {
                self.renamed = true;
                self.holding.version += 1;
            }
            return;
        }
        for &slot in &self.changed {
            match country(&self.holding, identities, slot, hour) {
                Some(country) => self.countries.insert(slot, country),
                None => self.countries.remove(&slot),
            };
        }
    }

    pub fn gap(&mut self) {
        *self = Holders::default();
    }

    pub fn holding(&self) -> &Holding {
        &self.holding
    }

    pub fn country(&self, slot: u32) -> Option<&Country> {
        self.countries.get(&slot)
    }

    pub fn country_of(&self, links: &In<'_>, id: u32) -> Option<u32> {
        if let Some(slot) = self.holding.slots_of_id(id).find(|slot| self.countries.contains_key(slot)) {
            return Some(slot);
        }
        let row = links.find(u128::from(id))?;
        let slot = u32::try_from(links.number(column(TableId::CountryLinks, "canonical_slot"), row)?).ok()?;
        self.countries.contains_key(&slot).then_some(slot)
    }

    pub fn vacant(&self, slot: u32) -> bool {
        self.holding.held(slot) && !self.countries.contains_key(&slot)
    }

    pub fn placeholder(&self, id: u32) -> bool {
        let mut slots = self.holding.slots_of_id(id).peekable();
        slots.peek().is_some() && slots.all(|slot| self.vacant(slot))
    }

    pub fn slots(&self) -> impl Iterator<Item = u32> + '_ {
        self.countries.keys().copied()
    }

    pub fn changed(&self) -> &BTreeSet<u32> {
        &self.changed
    }

    pub fn whole(&self) -> bool {
        self.whole
    }

    pub fn renamed(&self) -> bool {
        self.renamed
    }
}

pub struct Lent<F> {
    fold: F,
    identities: Arc<Identities>,
    inputs: [usize; 2],
    own: Option<Box<Holders>>,
}

pub fn lent<F: Fold + 'static>(fold: F, facts: &Facts, inputs: &[Input]) -> Box<dyn Fold> {
    let at = |table: TableId| inputs.iter().position(|input| input.table == table).unwrap_or_else(|| panic!("a fold that reads who holds what declares {table:?}"));
    Box::new(Lent { fold, identities: Arc::clone(&facts.identities), inputs: [at(TableId::TagHolders), at(TableId::TagNames)], own: None })
}

impl<F: Fold> Fold for Lent<F> {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.holders.is_some() {
            return self.fold.hour(at);
        }
        let own = self.own.get_or_insert_with(Box::default);
        own.update(&at.input(self.inputs[0]), &at.input(self.inputs[1]), at.hour, &self.identities);
        self.fold.hour(&at.lending(own));
    }

    fn gap(&mut self, reason: &str) {
        self.own = None;
        self.fold.gap(reason);
    }

    fn gap_at(&mut self, hour: i32, reason: &str) {
        self.own = None;
        self.fold.gap_at(hour, reason);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.fold.take(out)
    }

    fn take_changed(&mut self, out: &mut crate::Changed) -> bool {
        self.fold.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.fold.settle()
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.fold.take_day(out)
    }

    fn settle_day(&mut self) {
        self.fold.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.fold.fault()
    }

    fn series(&mut self) -> Option<&mut crate::stream_out::SeriesOut> {
        self.fold.series()
    }

    fn shown(&self) -> &State {
        self.fold.shown()
    }

    fn state(&self) -> Arc<State> {
        self.fold.state()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.fold.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.own = None;
        self.fold.import(records)
    }

    fn joined(&mut self, seam: Seam) {
        self.fold.joined(seam);
    }

    fn takes_up_load_hour(&self) -> bool {
        self.fold.takes_up_load_hour()
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.fold.changed(out)
    }

    fn reach(&self) -> Option<u32> {
        self.fold.reach()
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.fold.export_kept(out)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.own = None;
        self.fold.import_kept(records)
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.fold.changed_kept(out)
    }

    fn keys(&self) -> Option<&crate::keyed::Keyed> {
        self.fold.keys()
    }

    fn keys_mut(&mut self) -> Option<&mut crate::keyed::Keyed> {
        self.fold.keys_mut()
    }

    fn labels(&self) -> Vec<(Arc<str>, crate::keyed::NameKey)> {
        self.fold.labels()
    }
}

pub fn country(holding: &Holding, identities: &Identities, slot: u32, hour: i32) -> Option<Country> {
    Some(match holding.holder(slot)? {
        Holder::One { tag, .. } if !identities.holds_country(tag, hour) => return None,
        Holder::One { tag, shared } => {
            let [name, paint, art] = identities.at(tag, hour).cells();
            let shown = if shared { format!("{tag}#{slot}") } else { tag.to_owned() };
            let display = Text::new(shown.as_str()).map_or_else(|_| TextValue::NotRecorded(reason("The recording holds no tag for this country")), TextValue::Known);
            Country { key: RowKey::new(format!("{tag}#{slot}")), cells: [name, paint, art, Cell::Text(display)] }
        }
        Holder::Many(tags) => {
            let why = reason(&format!("Slot {slot} holds {} at this hour, so its name and colour cannot be given to one of them", tags.join(" and ")));
            Country { key: RowKey::new(format!("#{slot}")), cells: [Cell::Text(TextValue::NotRecorded(why.clone())), Cell::Paint(Paint::Role(ColourRole::Missing)), Cell::Empty, Cell::Text(TextValue::NotRecorded(why))] }
        }
    })
}
