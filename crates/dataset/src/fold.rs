use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use replay_columnar::manifest::Status;
use replay_columnar::state::Kind;
use replay_data::codec::invalid_static;
use replay_data::rows::{Field, List, NativeValue, Opaque, TableId};
use replay_columnar::store::Store;
use scene_style::ColourRole;
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::missing::Missing;
use widget_data::{Reason, Text, TextValue};

use crate::source::{Source, StoreInput};
use crate::{Descriptor, Identities, Instance, State};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seed {
    Hour,
    HourBefore,
    RunStart,
    BranchStart,
    RunCarried,
}

#[derive(Clone, Copy)]
pub enum Stored {
    Nothing,
    Form(crate::form::Form),
    Rows(fn(&crate::descriptor::Instance) -> crate::country_series::CountrySeries),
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
pub(crate) const HOLDERS_UNKNOWN: &str = "Which country held this is not known at these hours";

pub(crate) const THIS_WAS: &str = "This was";

pub fn refusal_of(status: Status) -> Missing {
    refused_as(THIS_WAS, status)
}

pub fn refused_as(subject: &str, status: Status) -> Missing {
    match status {
        Status::Truncated { .. } => Missing::part(format!("{subject} {}", widget_data::missing::AT_HOUR_IN_PART)),
        Status::Complete | Status::NotRecorded => Missing::whole(format!("{subject} {}", widget_data::missing::AT_HOUR_NOT_RECORDED)),
        Status::Unavailable { .. } => Missing::whole(format!("{subject} {}", widget_data::missing::AT_HOUR_NOT_AVAILABLE)),
    }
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

    pub fn rereads(self, hour: i32) -> bool {
        self.load_hour_taken_up() && hour == self.first
    }

    pub fn unseen(self, what: &str) -> String {
        use widget_data::date::format_day;
        if self.missed() {
            format!("{what} in the hours not recorded between {} and {}", format_day(self.last.saturating_add(1)), format_day(self.first.saturating_sub(1)))
        } else if self.same_hour() && !self.load_hour_taken_up() {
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

    fn step_into(&mut self, at: &Hour<'_>) {
        self.hour(at);
    }

    fn finish_steps(&mut self) {}

    fn gap(&mut self, reason: &str);

    fn gap_at(&mut self, hour: i32, reason: &str) {
        let _ = hour;
        self.gap(reason);
    }

    fn table(&self) -> &dyn crate::ShownOut;

    fn table_mut(&mut self) -> &mut dyn crate::ShownOut;

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.table_mut().take(out)
    }

    fn take_changed(&mut self, out: &mut crate::Changed) -> bool {
        self.table_mut().take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.table_mut().settle()
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.table_mut().take_day(out)
    }

    fn settle_day(&mut self) {
        self.table_mut().settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.table().fault()
    }

    fn series(&mut self) -> Option<&mut crate::stream_out::SeriesOut> {
        None
    }

    fn shown(&self) -> &State {
        self.table().shown()
    }

    fn shown_view(&self) -> crate::ShownView<'_> {
        self.table().view()
    }

    fn state(&self) -> Arc<State> {
        self.table().state()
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

    fn shed(&mut self) {}

    fn series_only(&mut self) {}

    fn series_inputs(&self) -> Option<&'static [usize]> {
        None
    }

    fn window(&self) -> Option<i32> {
        None
    }

    fn next_wake(&self) -> Option<i32> {
        if self.pure_snapshot() { None } else { Some(i32::MIN) }
    }

    fn labels(&self) -> Vec<(Arc<str>, crate::keyed::NameKey)> {
        Vec::new()
    }

    fn retained_bytes(&self) -> usize {
        self.shown().memory_bytes()
    }

    fn pure_snapshot(&self) -> bool {
        false
    }

    fn direct_snapshot(&self) -> bool {
        false
    }

    fn advance_constant_hours(&mut self, _hours: u32) {}

    fn sparse_run_tables(&self) -> &'static [TableId] {
        &[]
    }

    fn sparse_hour(&mut self, _at: &Hour<'_>) {}

    fn reset_for_run(&mut self) {}
}

#[derive(Clone, Copy)]
pub struct Hour<'a> {
    pub hour: i32,
    pub fresh: bool,
    pub resumed: bool,
    pub tick: u64,
    inputs: &'a [StoreInput],
    store: Option<&'a Store>,
    direct: Option<&'a [&'a dyn crate::source::DirectTable]>,
    map: &'a [usize],
    before: &'a [Option<Status>],
    holders: Option<&'a Holders>,
    fields: Option<&'a [Vec<usize>]>,
    field_masks: Option<&'a [u64]>,
}

impl<'a> Hour<'a> {
    pub fn stored(hour: i32, fresh: bool, inputs: &'a [StoreInput], store: &'a Store, map: &'a [usize], before: &'a [Option<Status>]) -> Self {
        Self { hour, fresh, resumed: false, tick: 0, inputs, store: Some(store), direct: None, map, before, holders: None, fields: None, field_masks: None }
    }

    pub fn direct(hour: i32, direct: &'a [&'a dyn crate::source::DirectTable], map: &'a [usize]) -> Self {
        Self { hour, fresh: true, resumed: false, tick: 0, inputs: &[], store: None, direct: Some(direct), map, before: &[], holders: None, fields: None, field_masks: None }
    }

    pub fn without_tables(hour: i32, fresh: bool) -> Self {
        Self { hour, fresh, resumed: false, tick: 0, inputs: &[], store: None, direct: None, map: &[], before: &[], holders: None, fields: None, field_masks: None }
    }

    pub fn at_tick(self, tick: u64) -> Self {
        Self { tick, ..self }
    }

    pub fn resuming(self) -> Self {
        Self { resumed: true, ..self }
    }

    pub fn whole(self) -> Self {
        Self { fresh: true, ..self }
    }

    pub fn with_fresh(self, fresh: bool) -> Self {
        Self { fresh, ..self }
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

    pub fn all_inputs_quiet(&self) -> bool {
        if self.fresh || self.resumed {
            return false;
        }
        if let Some(holders) = self.holders
            && (holders.whole() || holders.renamed() || !holders.changed().is_empty())
        {
            return false;
        }
        (0..self.map.len()).all(|i| {
            let inp = self.input(i);
            inp.quiet() && !inp.moved && !inp.rewitnessed()
        })
    }

    pub fn input(&self, at: usize) -> In<'a> {
        let shared = self.map[at];
        let (src, moved) = match self.direct {
            Some(direct) => (Source::Direct(direct[shared]), true),
            None => {
                let src = Source::Store { input: &self.inputs[shared], store: self.store.expect("an hour with inputs holds their store") };
                let moved = self.before[shared] != Some(src.status());
                (src, moved)
            }
        };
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
        let state_resumed = self.resumed && !src.is_log();
        In {
            src,
            whole: self.fresh || state_resumed || src.anew(),
            moved,
            resumed: state_resumed || src.resumed(),
            fields,
            field_mask,
        }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Raw<'a> {
    Nothing,
    Number(i64),
    Bytes(&'a [u8]),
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

    pub fn in_part(&self) -> bool {
        matches!(self.src.status(), Status::Truncated { .. })
    }

    pub fn unavailable(&self) -> bool {
        matches!(self.src.status(), Status::Unavailable { .. })
    }

    pub fn unrecorded(&self) -> bool {
        match self.src.status() {
            Status::NotRecorded => true,
            Status::Unavailable { .. } => self.src.reason().is_some_and(|reason| reason.ends_with(replay_data::scope::NOT_IN_SESSION)),
            Status::Complete | Status::Truncated { .. } => false,
        }
    }

    pub fn witnessed(&self, slot: u32) -> bool {
        self.src.witnessed_row(slot)
    }

    pub fn sampled(&self) -> Option<i32> {
        self.src.sampled()
    }

    pub fn rewitnessed(&self) -> bool {
        !self.src.witnessed().is_empty()
    }

    pub fn refusal(&self) -> Missing {
        refusal_of(self.src.status())
    }

    pub fn refused(&self, subject: &str) -> Missing {
        refused_as(subject, self.src.status())
    }

    pub fn rows(&self) -> Vec<(u32, u128)> {
        self.src.rows()
    }

    pub fn len(&self) -> usize {
        self.src.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn touched(&self) -> Vec<(u32, u128)> {
        let mut slots: Vec<u32> = self.src.inserted().iter().chain(self.written().flatten()).copied().collect();
        slots.sort_unstable();
        slots.dedup();
        slots.into_iter().filter_map(|slot| Some((slot, self.src.key(slot)?))).collect()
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

    fn fits(&self, column: usize, wanted: impl Fn(Kind) -> bool, what: &str) {
        if cfg!(debug_assertions) {
            self.kind(column, wanted, what);
        } else {
            self.declared(column);
        }
    }

    pub fn raw(&self, column: usize, slot: u32) -> Raw<'a> {
        self.declared(column);
        let bytes = match self.src.kinds()[column] {
            Kind::Bytes => self.src.text(column, slot),
            Kind::U32List | Kind::U64List | Kind::Opaque => self.src.list(column, slot),
            _ => return self.src.number(column, slot).map_or(Raw::Nothing, Raw::Number),
        };
        bytes.map_or(Raw::Nothing, Raw::Bytes)
    }

    pub fn number(&self, column: usize, slot: u32) -> Option<i64> {
        self.fits(column, |kind| !matches!(kind, Kind::Bytes | Kind::U32List | Kind::U64List | Kind::Opaque), "a number");
        self.src.number(column, slot)
    }

    pub fn recorded(&self, column: usize, slot: u32) -> bool {
        self.declared(column);
        self.src.recorded(column, slot)
    }

    pub fn text(&self, column: usize, slot: u32) -> Option<&'a [u8]> {
        self.fits(column, |kind| kind == Kind::Bytes, "text");
        self.src.text(column, slot)
    }

    pub fn find_text_icase_keys(&self, column: usize, targets: &[&[u8]]) -> Vec<u128> {
        self.fits(column, |kind| kind == Kind::Bytes, "text");
        self.src.find_text_icase_keys(column, targets)
    }

    fn kind(&self, column: usize, wanted: impl Fn(Kind) -> bool, what: &str) {
        self.declared(column);
        let table = self.src.table();
        let kind = self.src.kinds()[column];
        assert!(wanted(kind), "a fold reads column {} of {table:?} as {what}, but it is {kind:?}", table.field_name(column).unwrap_or("past the table's fields"));
    }

    pub fn list(&self, column: usize, slot: u32) -> Option<&'a [u8]> {
        self.kind(column, |k| matches!(k, Kind::U32List | Kind::U64List | Kind::Opaque), "a list");
        self.src.list(column, slot)
    }

    pub fn opaque<T: NativeValue>(&self, column: usize, slot: u32) -> Option<std::io::Result<T>> {
        self.kind(column, |kind| kind == Kind::Opaque, "an opaque value");
        let bytes = self.src.list(column, slot)?;
        Some(T::from_field(Field::Opaque(Opaque::Encoded(bytes, replay_data::FORMAT_VERSION))))
    }

    pub fn u32s(&self, column: usize, slot: u32) -> Option<std::io::Result<Vec<u32>>> {
        self.kind(column, |kind| kind == Kind::U32List, "a list of u32");
        let bytes = self.src.list(column, slot)?;
        Some(if bytes.len() % 4 == 0 { List::<u32>::Encoded(bytes).to_vec() } else { Err(invalid_static("a list of u32 ends inside an item")) })
    }

    pub fn u64s(&self, column: usize, slot: u32) -> Option<std::io::Result<Vec<u64>>> {
        self.kind(column, |kind| kind == Kind::U64List, "a list of u64");
        let bytes = self.src.list(column, slot)?;
        Some(if bytes.len() % 8 == 0 { List::<u64>::Encoded(bytes).to_vec() } else { Err(invalid_static("a list of u64 ends inside an item")) })
    }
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

fn bump_pair(vec: &mut Vec<(u32, u32)>, key: u32, up: bool) {
    match vec.binary_search_by_key(&key, |&(k, _)| k) {
        Ok(idx) => {
            if up {
                vec[idx].1 += 1;
            } else {
                vec[idx].1 -= 1;
                if vec[idx].1 == 0 {
                    vec.remove(idx);
                }
            }
        }
        Err(idx) => {
            if up {
                vec.insert(idx, (key, 1));
            }
        }
    }
}

fn bump_triple(vec: &mut Vec<(u32, u32, u32)>, outer: u32, inner: u32, up: bool) {
    match vec.binary_search_by_key(&(outer, inner), |&(a, b, _)| (a, b)) {
        Ok(idx) => {
            if up {
                vec[idx].2 += 1;
            } else {
                vec[idx].2 -= 1;
                if vec[idx].2 == 0 {
                    vec.remove(idx);
                }
            }
        }
        Err(idx) => {
            if up {
                vec.insert(idx, (outer, inner, 1));
            }
        }
    }
}

#[inline]
fn range_of(vec: &[(u32, u32, u32)], outer: u32) -> &[(u32, u32, u32)] {
    let start = vec.partition_point(|&(a, _, _)| a < outer);
    let mut end = start;
    while end < vec.len() && vec[end].0 == outer {
        end += 1;
    }
    &vec[start..end]
}

pub enum Holder<'a> {
    One { tag: &'a str, shared: bool },
    Many(Vec<&'a str>),
}

#[derive(Default)]
pub struct Holding {
    rows: Vec<u128>,
    spelled: Vec<(u128, Arc<str>)>,
    tags: Vec<(u32, Arc<str>)>,
    refused: Option<Missing>,
    slot_tags: Vec<(u32, u32, u32)>,
    tag_slots: Vec<(u32, u32, u32)>,
    id_slots: Vec<(u32, u32, u32)>,
    slot_ids: Vec<(u32, u32, u32)>,
    unknown: Vec<(u32, u32)>,
    unresolved: Vec<(u32, u32)>,
    version: u64,
    seeded: bool,
}

pub const ZERO_COUNTRY: u32 = 0;

pub const LINKS: Input = Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true };

pub const HOLDER_TABLES: [Input; 2] = [
    Input { table: TableId::TagHolders, columns: &["tag"], keyed: false },
    Input { table: TableId::TagNames, columns: &["tag"], keyed: true },
];

#[derive(Default)]
pub struct CountryAliases {
    seen: Option<(u64, bool)>,
    by_slot: HashMap<u32, Vec<u32>>,
    by_id: HashMap<u32, u32>,
}

impl CountryAliases {
    pub fn update(&mut self, holding: &Holding, links: &In<'_>) -> bool {
        let state = (holding.version(), links.complete());
        if self.seen == Some(state) && links.quiet() && !links.moved {
            return false;
        }
        self.seen = Some(state);
        let mut by_id = HashMap::new();
        if links.complete() {
            let canonical = column(TableId::CountryLinks, "canonical_slot");
            for (row, key) in links.rows() {
                let id = key as u32;
                if holding.slots_of_id(id).next().is_none()
                    && let Some(slot) = links.number(canonical, row).and_then(|v| u32::try_from(v).ok())
                    && holding.held(slot)
                {
                    by_id.insert(id, slot);
                }
            }
        }
        if by_id == self.by_id {
            return false;
        }
        self.by_id = by_id;
        self.by_slot.clear();
        for (&id, &slot) in &self.by_id {
            self.by_slot.entry(slot).or_default().push(id);
        }
        for ids in self.by_slot.values_mut() {
            ids.sort_unstable();
        }
        true
    }

    pub fn ids_of_slot<'a>(&'a self, holding: &'a Holding, slot: u32) -> impl Iterator<Item = u32> + 'a {
        holding.ids_of_slot(slot).chain(self.by_slot.get(&slot).into_iter().flatten().copied())
    }

    pub fn slots_of_id<'a>(&'a self, holding: &'a Holding, id: u32) -> impl Iterator<Item = u32> + 'a {
        holding.slots_of_id(id).chain(self.by_id.get(&id).copied())
    }
}

impl Holding {
    fn tag_str(&self, number: u32) -> &str {
        self.tags
            .binary_search_by_key(&number, |&(n, _)| n)
            .map_or("", |idx| &*self.tags[idx].1)
    }

    fn count(&mut self, held: Held, up: bool, changed: &mut BTreeSet<u32>) {
        self.version += 1;
        if held.number == UNKNOWN {
            bump_pair(&mut self.unknown, held.slot, up);
            return;
        }
        if held.slot == NONE {
            bump_pair(&mut self.unresolved, held.number, up);
            return;
        }
        bump_triple(&mut self.slot_tags, held.slot, held.number, up);
        bump_triple(&mut self.tag_slots, held.number, held.slot, up);
        for &(_, slot, _) in range_of(&self.tag_slots, held.number) {
            changed.insert(slot);
        }
        bump_triple(&mut self.id_slots, held.id, held.slot, up);
        bump_triple(&mut self.slot_ids, held.slot, held.id, up);
        changed.insert(held.slot);
    }

    fn own(&mut self, key: u128, own: Option<&[u8]>) -> bool {
        match own.filter(|text| !text.is_empty()) {
            Some(text) => {
                let text: Arc<str> = Arc::from(String::from_utf8_lossy(text).as_ref());
                match self.spelled.binary_search_by_key(&key, |&(k, _)| k) {
                    Ok(idx) => {
                        if self.spelled[idx].1 == text {
                            false
                        } else {
                            self.spelled[idx].1 = text;
                            true
                        }
                    }
                    Err(idx) => {
                        self.spelled.insert(idx, (key, text));
                        true
                    }
                }
            }
            None => match self.spelled.binary_search_by_key(&key, |&(k, _)| k) {
                Ok(idx) => {
                    self.spelled.remove(idx);
                    true
                }
                Err(_) => false,
            },
        }
    }

    fn name(&mut self, number: u32, names: &In<'_>, tag: usize) -> bool {
        let first = u128::from(number) << 96;
        let last = first | ((1u128 << 96) - 1);
        let at = self.spelled.partition_point(|&(k, _)| k < first);
        let own = self.spelled.get(at).filter(|&&(k, _)| k <= last).map(|(_, text)| Arc::clone(text));
        let text = own.unwrap_or_else(|| {
            let text = names.find(u128::from(number)).and_then(|slot| names.text(tag, slot)).filter(|text| !text.is_empty());
            text.map_or_else(|| Arc::from(format!("tag {number}")), |text| Arc::from(String::from_utf8_lossy(text).as_ref()))
        });
        match self.tags.binary_search_by_key(&number, |&(n, _)| n) {
            Ok(idx) => {
                if self.tags[idx].1 == text {
                    false
                } else {
                    self.tags[idx].1 = text;
                    true
                }
            }
            Err(idx) => {
                self.tags.insert(idx, (number, text));
                true
            }
        }
    }

    fn shrink(&mut self) {
        self.rows.shrink_to_fit();
        self.spelled.shrink_to_fit();
        self.tags.shrink_to_fit();
        self.slot_tags.shrink_to_fit();
        self.tag_slots.shrink_to_fit();
        self.id_slots.shrink_to_fit();
        self.slot_ids.shrink_to_fit();
        self.unknown.shrink_to_fit();
        self.unresolved.shrink_to_fit();
    }

    pub fn update(&mut self, holders: &In<'_>, names: &In<'_>) -> BTreeSet<u32> {
        let tag = column(TableId::TagHolders, "tag");
        let name = column(TableId::TagNames, "tag");
        let mut changed = BTreeSet::new();
        self.refused = (!holders.complete()).then(|| holders.refused(COUNTRIES_ARE));
        if self.seeded && holders.quiet() {
            return changed;
        }
        if !self.seeded || holders.whole {
            changed.extend(self.slots());
            let mut fresh = Holding { version: self.version + 1, refused: self.refused.take(), seeded: true, ..Holding::default() };
            let mut numbers = BTreeSet::new();
            for (slot, key) in holders.rows() {
                let held = Held::of(key);
                fresh.own(key, holders.text(tag, slot));
                numbers.insert(held.number);
                if let Err(idx) = fresh.rows.binary_search(&key) {
                    fresh.rows.insert(idx, key);
                }
                fresh.count(held, true, &mut changed);
            }
            for number in numbers {
                fresh.name(number, names, name);
            }
            fresh.shrink();
            *self = fresh;
        } else {
            let mut numbers = BTreeSet::new();
            for &(_, key) in holders.deleted() {
                if let Ok(idx) = self.rows.binary_search(&key) {
                    self.rows.remove(idx);
                    if let Ok(sidx) = self.spelled.binary_search_by_key(&key, |&(k, _)| k) {
                        self.spelled.remove(sidx);
                    }
                    let held = Held::of(key);
                    numbers.insert(held.number);
                    self.count(held, false, &mut changed);
                }
            }
            for (slot, key) in holders.touched() {
                let held = Held::of(key);
                let present = self.rows.binary_search(&key);
                if self.own(key, holders.text(tag, slot)) || present.is_err() {
                    numbers.insert(held.number);
                }
                if let Err(idx) = present {
                    self.rows.insert(idx, key);
                    self.count(held, true, &mut changed);
                }
            }
            for number in numbers {
                if self.name(number, names, name) {
                    for &(_, slot, _) in range_of(&self.tag_slots, number) {
                        changed.insert(slot);
                    }
                }
            }
        }
        changed
    }

    pub fn keyed(&mut self, key: u128, alive: bool, changed: &mut BTreeSet<u32>) {
        if !alive {
            if let Ok(idx) = self.rows.binary_search(&key) {
                self.rows.remove(idx);
                if let Ok(sidx) = self.spelled.binary_search_by_key(&key, |&(k, _)| k) {
                    self.spelled.remove(sidx);
                }
                self.count(Held::of(key), false, changed);
            }
            return;
        }
        if let Err(idx) = self.rows.binary_search(&key) {
            self.rows.insert(idx, key);
            self.count(Held::of(key), true, changed);
        }
    }

    pub fn holder(&self, slot: u32) -> Option<Holder<'_>> {
        let tags = range_of(&self.slot_tags, slot);
        match tags {
            [] => None,
            [(_, one, _)] => Some(Holder::One { tag: self.tag_str(*one), shared: range_of(&self.tag_slots, *one).len() > 1 }),
            many => Some(Holder::Many(many.iter().map(|&(_, n, _)| self.tag_str(n)).collect())),
        }
    }

    pub fn slots_of_id(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        range_of(&self.id_slots, id).iter().map(|&(_, slot, _)| slot)
    }

    pub fn ids_of_slot(&self, slot: u32) -> impl Iterator<Item = u32> + '_ {
        range_of(&self.slot_ids, slot).iter().map(|&(_, id, _)| id)
    }

    pub fn refused(&self) -> Option<&Missing> {
        self.refused.as_ref()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn held(&self, slot: u32) -> bool {
        !range_of(&self.slot_tags, slot).is_empty()
    }

    pub fn slots(&self) -> impl Iterator<Item = u32> + '_ {
        let mut prev: Option<u32> = None;
        self.slot_tags.iter().filter_map(move |&(slot, _, _)| {
            if prev == Some(slot) {
                None
            } else {
                prev = Some(slot);
                Some(slot)
            }
        })
    }

    pub fn unresolved(&self) -> Option<String> {
        if let Some(&(reason, _)) = self.unknown.first() {
            return Some(UNKNOWN_REASONS.get(reason as usize).copied().unwrap_or(HOLDERS_UNKNOWN).to_owned());
        }
        self.unresolved.first().map(|&(number, _)| {
            let name = self.tags.binary_search_by_key(&number, |&(n, _)| n).map_or("a tag", |idx| &*self.tags[idx].1);
            format!("Who holds {name} is not known at this hour")
        })
    }

    pub fn memory_bytes(&self) -> usize {
        size_of::<Self>()
            + self.rows.capacity().saturating_mul(size_of::<u128>())
            + self.spelled.capacity().saturating_mul(size_of::<(u128, Arc<str>)>())
            + self.spelled.iter().map(|(_, s)| s.len()).sum::<usize>()
            + self.tags.capacity().saturating_mul(size_of::<(u32, Arc<str>)>())
            + self.tags.iter().map(|(_, s)| s.len()).sum::<usize>()
            + self.refused.as_ref().map_or(0, Missing::memory_bytes)
            + self.slot_tags.capacity().saturating_mul(size_of::<(u32, u32, u32)>())
            + self.tag_slots.capacity().saturating_mul(size_of::<(u32, u32, u32)>())
            + self.id_slots.capacity().saturating_mul(size_of::<(u32, u32, u32)>())
            + self.slot_ids.capacity().saturating_mul(size_of::<(u32, u32, u32)>())
            + self.unknown.capacity().saturating_mul(size_of::<(u32, u32)>())
            + self.unresolved.capacity().saturating_mul(size_of::<(u32, u32)>())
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
            self.countries.clear();
            for slot in self.holding.slots() {
                if let Some(country) = country(&self.holding, identities, slot, hour) {
                    self.countries.insert(slot, country);
                }
            }
            return;
        }
        if identity_changed {
            let mut any = false;
            for &slot in &self.changed {
                if !self.holding.held(slot) && self.countries.remove(&slot).is_some() {
                    any = true;
                }
            }
            for slot in self.holding.slots() {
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

    pub fn shows(&self, slot: u32, only: Option<&str>) -> bool {
        only.is_none_or(|prefix| self.country(slot).is_some_and(|country| country.key.as_str().starts_with(prefix) || prefix.strip_suffix('#') == Some(country.key.as_str())))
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

    pub fn memory_bytes(&self) -> usize {
        let mut total = size_of::<Self>()
            .saturating_add(self.holding.memory_bytes())
            .saturating_add(self.countries.capacity().saturating_mul(size_of::<u32>() + size_of::<Country>() + 1))
            .saturating_add(self.changed.len().saturating_mul(size_of::<u32>()));
        for country in self.countries.values() {
            total = total.saturating_add(country.key.as_str().len());
            for cell in &country.cells {
                total = total.saturating_add(cell.heap_bytes());
            }
        }
        total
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

    fn table(&self) -> &dyn crate::ShownOut {
        self.fold.table()
    }

    fn table_mut(&mut self) -> &mut dyn crate::ShownOut {
        self.fold.table_mut()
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

    fn shown_view(&self) -> crate::ShownView<'_> {
        self.fold.shown_view()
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

    fn shed(&mut self) {
        self.fold.shed();
    }

    fn series_only(&mut self) {
        self.fold.series_only();
    }

    fn series_inputs(&self) -> Option<&'static [usize]> {
        self.fold.series_inputs()
    }

    fn window(&self) -> Option<i32> {
        self.fold.window()
    }

    fn next_wake(&self) -> Option<i32> {
        self.fold.next_wake()
    }

    fn labels(&self) -> Vec<(Arc<str>, crate::keyed::NameKey)> {
        self.fold.labels()
    }

    fn retained_bytes(&self) -> usize {
        self.fold.retained_bytes().saturating_add(self.own.as_ref().map_or(0, |o| o.memory_bytes()))
    }

    fn pure_snapshot(&self) -> bool {
        self.fold.pure_snapshot()
    }

    fn direct_snapshot(&self) -> bool {
        self.fold.direct_snapshot()
    }

    fn sparse_run_tables(&self) -> &'static [TableId] {
        self.fold.sparse_run_tables()
    }

    fn sparse_hour(&mut self, at: &Hour<'_>) {
        self.fold.sparse_hour(at);
    }

    fn reset_for_run(&mut self) {
        self.own = None;
        self.fold.reset_for_run();
    }
}

pub fn country(holding: &Holding, identities: &Identities, slot: u32, hour: i32) -> Option<Country> {
    Some(match holding.holder(slot)? {
        Holder::One { tag, .. } if !identities.holds_country_at_slot(tag, slot, hour) => return None,
        Holder::One { tag, shared } => {
            let [name, paint, art] = identities.at_slot(tag, slot, hour).cells();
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
