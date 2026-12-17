pub use crate::checkpoint::endpoint::EndpointRows;
pub use replay_rows::rows::ops;
pub use replay_rows::rows::*;
pub use replay_rows_world::*;
pub use replay_rows_events::*;
pub use replay_rows_air::*;
pub use replay_rows_naval::*;
pub use replay_rows_weather::*;
pub use replay_rows_land::*;
pub use replay_rows_presentation::*;
pub use replay_rows_wars::*;
pub use replay_rows_economy::*;
pub use replay_rows_projects::*;
pub use replay_rows_intelligence::*;
pub use replay_rows_politics::*;
pub use replay_rows_derived::*;
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod test_rows {
    pub use replay_rows::rows::test_rows::*;
}
use crate::codec::{Decoder, invalid_static as invalid, put_varint};
use crate::display::Step;
use engine_allocation as allocation;
use std::{fmt, io};
#[cfg(feature = "test-support")]
#[expect(unused_imports, reason = "the tests and fixtures below were written against the whole scope of the rows module, now partly in replay-rows")]
use crate::{
    codec::put_bytes,
    display::Rounding,
    format::FormatVersion,
    measurement::{self, Counter},
    value::{EncodeValue, Value},
};

pub const LOGS: [TableId; 19] = [
    TableId::CombatLogBattleModifiers,
    TableId::OperationCompletions,
    TableId::PeaceSettlements,
    TableId::LandCombatResults,
    TableId::LandCombatResultObservers,
    TableId::DestroyedDivisions,
    TableId::NavalResultSources,
    TableId::AirLossEvents,
    TableId::BuildingBombingDamage,
    TableId::NuclearStrikes,
    TableId::MarketEvents,
    TableId::VariantChanges,
    TableId::DivisionEvents,
    TableId::LeaderBattles,
    TableId::LeaderTraitGains,
    TableId::LeaderCommands,
    TableId::PowerSpendDays,
    TableId::PowerSpendPayments,
    TableId::PowerSpendGains,
];

pub fn logs() -> [bool; TABLE_COUNT] {
    let mut logs = [false; TABLE_COUNT];
    for table in LOGS {
        logs[table.index()] = true;
    }
    logs
}
pub const TABLE_COUNT: usize = TableId::ALL.len();

pub trait TableSchema {
    type Row: RowCodec;
    const ID: TableId;
    fn borrow(rows: &TableRows) -> Option<&[Self::Row]>;
    fn borrow_mut(rows: &mut TableRows) -> Option<&mut Vec<Self::Row>>;
    fn take(rows: TableRows) -> Result<Vec<Self::Row>, TableRows>;
    fn wrap(rows: Vec<Self::Row>) -> TableRows;
}

pub mod compatibility;
pub mod restricted_changes;
mod words;

struct Shown<'a, T>(&'a T, fn(&T, &mut fmt::Formatter<'_>) -> fmt::Result);
impl<T> fmt::Debug for Shown<'_, T> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        (self.1)(self.0, out)
    }
}

macro_rules! define_tables {
    (@acc [$($all:tt)*] [$($derived:ident)*]) => {
        define_tables! { $($all)* }
        impl TableId {
            pub const fn is_derived(self) -> bool {
                matches!(self, $(Self::$derived)|*)
            }
        }
    };
    (@acc [$($all:tt)*] [$($derived:ident)*] recorded { $($t:ident = $id:literal => $v:ident($r:ident)),+ $(,)? } $($rest:tt)*) => {
        define_tables! { @acc [$($all)* $($t = $id => $v($r),)+] [$($derived)*] $($rest)* }
    };
    (@acc [$($all:tt)*] [$($derived:ident)*] derived { $($t:ident = $id:literal => $v:ident($r:ident)),+ $(,)? } $($rest:tt)*) => {
        define_tables! { @acc [$($all)* $($t = $id => $v($r),)+] [$($derived)* $($t)+] $($rest)* }
    };
    (recorded { $($first:tt)* } $($rest:tt)*) => {
        define_tables! { @acc [] [] recorded { $($first)* } $($rest)* }
    };
    ($($table:ident = $id:literal => $variant:ident($row:ident)),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
        #[repr(u16)]
        pub enum TableId { $($table = $id),+ }
        pub enum TableRows { $($table(Vec<$row>)),+ }
        #[derive(Clone, Copy, Eq)]
        pub enum RowRef<'a> { $($variant(&'a $row)),+ }
        pub enum RowIter<'a> { $($table(std::slice::Iter<'a, $row>)),+ }
        pub mod tables { $(pub struct $table;)+ }
        $(impl TableSchema for tables::$table {
            type Row = $row;
            const ID: TableId = TableId::$table;
            fn borrow(rows: &TableRows) -> Option<&[Self::Row]> {
                match rows { TableRows::$table(rows) => Some(rows), _ => None }
            }
            fn borrow_mut(rows: &mut TableRows) -> Option<&mut Vec<Self::Row>> {
                match rows { TableRows::$table(rows) => Some(rows), _ => None }
            }
            fn take(rows: TableRows) -> Result<Vec<Self::Row>, TableRows> {
                match rows { TableRows::$table(rows) => Ok(rows), rows => Err(rows) }
            }
            fn wrap(rows: Vec<Self::Row>) -> TableRows { TableRows::$table(rows) }
        })+
        impl TableId {
            pub const ALL: [Self; [$(stringify!($table)),+].len()] = [$(Self::$table),+];
            pub const fn index(self) -> usize {
                enum Index { $($table),+ }
                match self { $(Self::$table => Index::$table as usize),+ }
            }
            pub const fn schema(self) -> &'static [Kind] {
                match self { $(Self::$table => <$row as Fields>::SCHEMA),+ }
            }
            pub const fn key_bits(self) -> u32 {
                match self { $(Self::$table => <$row as RowCodec>::KEY_BITS),+ }
            }
            pub fn display_step(self, field: usize) -> Option<Step> {
                let steps: &[Option<Step>] = match self { $(Self::$table => <$row as Fields>::STEPS),+ };
                steps.get(field).copied().flatten()
            }
            pub fn field_name(self, field: usize) -> Option<&'static str> {
                let names: &[&str] = match self { $(Self::$table => <$row as Fields>::NAMES),+ };
                names.get(field).copied()
            }
            pub fn decode_rows(self, count: usize, input: &mut Decoder<'_>) -> io::Result<TableRows> {
                Ok(match self { $(Self::$table => TableRows::$table((crate::ops::$table.decode)(count, input)?)),+ })
            }
            pub fn rows_from_wire<'a>(
                self,
                keys: &[u128],
                wire: &mut dyn FnMut(usize, usize) -> io::Result<Field<'a>>,
            ) -> io::Result<TableRows> {
                Ok(match self { $(Self::$table => TableRows::$table((crate::ops::$table.from_wire)(keys, wire)?)),+ })
            }
            pub fn rows_from_wire_fields<'a>(
                self,
                keys: &[u128],
                mask: u64,
                wire: &mut dyn FnMut(usize, usize) -> io::Result<Field<'a>>,
            ) -> io::Result<TableRows> {
                Ok(match self { $(Self::$table => TableRows::$table((crate::ops::$table.from_wire_fields)(keys, mask, wire)?)),+ })
            }
            pub fn decode_checkpoint_rows(self, input: &mut Decoder<'_>) -> io::Result<TableRows> {
                Ok(match self { $(Self::$table => TableRows::$table((crate::ops::$table.checkpoint_decode)(input)?)),+ })
            }
            pub fn decode_endpoint_rows(self, input: &mut Decoder<'_>) -> io::Result<EndpointRows> {
                Ok(match self { $(Self::$table => {
                    let (rows, edits) = (crate::ops::$table.endpoint_decode)(input)?;
                    EndpointRows { rows: TableRows::$table(rows), edits }
                }),+ })
            }
        }
        impl Clone for TableRows {
            fn clone(&self) -> Self {
                match self { $(Self::$table(rows) => Self::$table((crate::ops::$table.clone)(rows))),+ }
            }
        }
        impl PartialEq for TableRows {
            fn eq(&self, other: &Self) -> bool {
                match self { $(Self::$table(rows) => match other {
                    Self::$table(other) => (crate::ops::$table.eq)(rows, other),
                    _ => false,
                }),+ }
            }
        }
        impl Eq for TableRows {}
        impl fmt::Debug for TableRows {
            fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self { $(Self::$table(rows) => out
                    .debug_tuple(stringify!($table))
                    .field(&Shown(rows, crate::ops::$table.debug))
                    .finish()),+ }
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        impl replay_spool::Spooled for TableRows {
            fn spool(&self, out: &mut replay_spool::Writer<'_>) -> io::Result<()> {
                match self { $(Self::$table(rows) => {
                    replay_spool::Writer::tag(out, TableId::$table.index())?;
                    (crate::ops::fixtures::$table.spool)(rows, out)
                }),+ }
            }
            fn unspool(input: &mut replay_spool::Reader<'_>) -> io::Result<Self> {
                let tag = replay_spool::Reader::tag(input)?;
                match TableId::ALL.get(tag) {
                    $(Some(TableId::$table) => Ok(Self::$table((crate::ops::fixtures::$table.unspool)(input)?)),)+
                    None => Err(replay_spool::invalid("A spooled variant it does not know")),
                }
            }
        }
        impl PartialEq for RowRef<'_> {
            fn eq(&self, other: &Self) -> bool {
                match self { $(Self::$variant(row) => match other {
                    Self::$variant(other) => (crate::ops::$table.row_eq)(row, other),
                    _ => false,
                }),+ }
            }
        }
        impl fmt::Debug for RowRef<'_> {
            fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self { $(Self::$variant(row) => out
                    .debug_tuple(stringify!($variant))
                    .field(&Shown(*row, crate::ops::$table.row_debug))
                    .finish()),+ }
            }
        }
        impl TableRows {
            pub(crate) fn range_update_fits(&self, previous: &TableRows, ranges: &[std::ops::Range<u128>]) -> bool {
                match self { $(Self::$table(fresh) => match previous {
                    Self::$table(old) => (crate::ops::$table.range_fits)(old, fresh, ranges),
                    _ => false,
                }),+ }
            }
            #[cfg(any(test, feature = "capture", feature = "test-support"))]
            pub(crate) fn encode_range_update(&self, previous: &TableRows, ranges: &[std::ops::Range<u128>], output: &mut Vec<u8>, deleted: &mut Vec<u8>, changed: Option<&mut ChangedRows>) -> io::Result<bool> {
                match self { $(Self::$table(fresh) => match previous {
                    Self::$table(old) => (crate::ops::$table.range_encode)(old, fresh, ranges, output, deleted, changed),
                    _ => Err(invalid("key range table type mismatch")),
                }),+ }
            }
            pub(crate) fn apply_range_update(self, previous: &mut TableRows, ranges: &[std::ops::Range<u128>]) -> io::Result<TableRows> {
                match self { $(Self::$table(fresh) => match previous {
                    Self::$table(old) => (crate::ops::$table.range_apply)(old, fresh, ranges).map(Self::$table),
                    _ => Err(invalid("key range table type mismatch")),
                }),+ }
            }
            #[cfg(any(test, feature = "capture", feature = "test-support"))]
            pub fn capture<T>(&self, visit: impl FnOnce(&dyn replay_rows::rows::capture::CaptureRows) -> T) -> T {
                let mut visit = Some(visit);
                let mut out = None;
                self.capture_with(None, &mut |rows| out = visit.take().map(|visit| visit(rows)));
                out.expect("a table's rows are visited once")
            }
            #[cfg(any(test, feature = "capture", feature = "test-support"))]
            pub fn capture_pair<T>(&self, previous: &Self, visit: impl FnOnce(&dyn replay_rows::rows::capture::CaptureRows) -> T) -> Option<T> {
                let mut visit = Some(visit);
                let mut out = None;
                self.capture_with(Some(previous), &mut |rows| out = visit.take().map(|visit| visit(rows)));
                out
            }
            #[cfg(any(test, feature = "capture", feature = "test-support"))]
            fn capture_with(&self, previous: Option<&Self>, visit: &mut dyn FnMut(&dyn replay_rows::rows::capture::CaptureRows)) {
                match self { $(Self::$table(rows) => {
                    let previous = match previous {
                        None => &[][..],
                        Some(Self::$table(previous)) => &previous[..],
                        Some(_) => return,
                    };
                    (crate::ops::$table.capture)(rows, previous, visit)
                }),+ }
            }
            pub fn visit<V: RowsVisit>(&self, visit: V) -> V::Output {
                match self { $(Self::$table(rows) => visit.rows(rows)),+ }
            }
            pub fn visit_pair<V: RowsPairVisit>(&self, other: &TableRows, visit: V) -> Result<V::Output, V> {
                match self { $(Self::$table(rows) => match other {
                    Self::$table(others) => Ok(visit.rows(rows, others)),
                    _ => Err(visit),
                }),+ }
            }
            pub fn inline_bytes(&self) -> usize {
                match self { $(Self::$table(rows) => rows.len() * std::mem::size_of::<$row>()),+ }
            }
            pub fn allocated_bytes(&self) -> usize {
                match self { $(Self::$table(rows) => rows.capacity() * std::mem::size_of::<$row>()),+ }
            }
            pub fn heap_bytes(&self) -> usize {
                match self { $(Self::$table(rows) => (crate::ops::$table.heap_bytes)(rows)),+ }
            }
            pub fn truncate(&mut self, len: usize) {
                match self { $(Self::$table(rows) => (crate::ops::$table.truncate)(rows, len)),+ }
            }
            pub fn round_to_display(&mut self) {
                match self { $(Self::$table(rows) => (crate::ops::$table.round_to_display)(rows)),+ }
            }
            pub fn from_rows<T: TableSchema>(rows: Vec<T::Row>) -> Self { T::wrap(rows) }
            pub fn empty(table: TableId) -> Self {
                match table { $(TableId::$table => Self::$table(Vec::new())),+ }
            }
            #[cfg(any(test, feature = "test-support"))]
            pub fn one_default(table: TableId) -> Self {
                match table { $(TableId::$table => Self::$table((crate::ops::fixtures::$table.one_default)())),+ }
            }
            pub const fn table(&self) -> TableId {
                match self { $(Self::$table(_) => TableId::$table),+ }
            }
            pub fn len(&self) -> usize {
                match self { $(Self::$table(rows) => rows.len()),+ }
            }
            pub fn is_empty(&self) -> bool { self.len() == 0 }
            pub fn rows<T: TableSchema>(&self) -> Option<&[T::Row]> { T::borrow(self) }
            pub fn rows_mut<T: TableSchema>(&mut self) -> Option<&mut Vec<T::Row>> { T::borrow_mut(self) }
            pub fn iter(&self) -> RowIter<'_> {
                match self { $(Self::$table(rows) => RowIter::$table(rows.iter())),+ }
            }
            pub fn get(&self, index: usize) -> Option<RowRef<'_>> { self.iter().nth(index) }
            pub fn contains_key(&self, key: u128) -> bool {
                match self { $(Self::$table(rows) => (crate::ops::$table.contains_key)(rows, key)),+ }
            }

            pub fn first(&self) -> Option<RowRef<'_>> { self.iter().next() }
            pub fn validate_keys(&self) -> io::Result<()> {
                match self { $(Self::$table(rows) => (crate::ops::$table.validate)(rows)),+ }
            }
            pub fn try_clone(&self) -> io::Result<Self> {
                Ok(match self { $(Self::$table(rows) => Self::$table((crate::ops::$table.try_clone)(rows)?)),+ })
            }
            pub fn try_clone_validated(&self) -> io::Result<Self> {
                Ok(match self { $(Self::$table(rows) => Self::$table((crate::ops::$table.try_clone_validated)(rows)?)),+ })
            }
            pub fn recorded_rows_bytes(&self) -> io::Result<usize> {
                match self { $(Self::$table(rows) => (crate::ops::$table.recorded_bytes)(rows)),+ }
            }
            pub fn encode_rows(&self, output: &mut Vec<u8>) -> io::Result<()> {
                match self { $(Self::$table(rows) => (crate::ops::$table.encode)(rows, output)),+ }
            }
            pub fn encode_row_fields(&self, index: usize, output: &mut Vec<u8>) -> io::Result<()> {
                match self { $(Self::$table(rows) => (crate::ops::$table.encode_row_fields)(rows, index, output)),+ }
            }
            pub fn encode_row_recorded_fields(&self, index: usize, output: &mut Vec<u8>) -> io::Result<u64> {
                match self { $(Self::$table(rows) => (crate::ops::$table.encode_row_recorded_fields)(rows, index, output)),+ }
            }
            pub fn encode_changes(&self, previous: &Self, output: &mut Vec<u8>, deleted: &mut Vec<u8>) -> io::Result<bool> {
                match self { $(Self::$table(rows) => match previous {
                    Self::$table(previous) => (crate::ops::$table.encode_changes)(rows, previous, output, deleted, None),
                    _ => Err(invalid("table rows have different types")),
                }),+ }
            }
            pub fn encode_changes_recorded(&self, previous: &Self, output: &mut Vec<u8>, deleted: &mut Vec<u8>, changed: &mut ChangedRows) -> io::Result<bool> {
                match self { $(Self::$table(rows) => match previous {
                    Self::$table(previous) => (crate::ops::$table.encode_changes)(rows, previous, output, deleted, Some(changed)),
                    _ => Err(invalid("table rows have different types")),
                }),+ }
            }
            #[cfg(any(test, feature = "capture", feature = "test-support"))]
            pub fn encode_replacements(&self, previous: &Self, indices: &[usize], output: &mut Vec<u8>) -> io::Result<bool> {
                match self { $(Self::$table(rows) => match previous {
                    Self::$table(previous) => (crate::ops::$table.encode_replacements)(rows, previous, indices, output),
                    _ => Err(invalid("replacement rows have different types")),
                }),+ }
            }
            #[cfg(any(test, feature = "capture", feature = "test-support"))]
            pub fn install_replacements(&mut self, mut replacement: Self, indices: &[usize]) -> Self {
                match self { $(Self::$table(previous) => match &mut replacement {
                    Self::$table(rows) => (crate::ops::$table.install_replacements)(previous, rows, indices),
                    _ => unreachable!("validated replacement type"),
                }),+ }
                replacement
            }
            pub fn apply_delta(self, changed: &[DeltaRow], deleted: &[u128]) -> io::Result<Self> {
                Ok(match self { $(Self::$table(rows) => Self::$table((crate::ops::$table.apply_delta)(rows, changed, deleted)?)),+ })
            }
            pub fn apply_delta_validated(self, changed: &[DeltaRow], deleted: &[u128]) -> io::Result<Self> {
                Ok(match self { $(Self::$table(rows) => Self::$table((crate::ops::$table.apply_delta_validated)(rows, changed, deleted)?)),+ })
            }
            pub fn apply_delta_shared(&self, changed: &[DeltaRow], deleted: &[u128]) -> io::Result<Self> {
                Ok(match self { $(Self::$table(rows) => Self::$table((crate::ops::$table.apply_delta_shared)(rows, changed, deleted)?)),+ })
            }
            pub fn apply_delta_shared_validated(&self, changed: &[DeltaRow], deleted: &[u128]) -> io::Result<Self> {
                Ok(match self { $(Self::$table(rows) => Self::$table((crate::ops::$table.apply_delta_shared_validated)(rows, changed, deleted)?)),+ })
            }
            pub fn changes_since(&self, previous: &Self) -> io::Result<Option<RowChanges>> {
                Ok(match self { $(Self::$table(rows) => match previous {
                    Self::$table(previous) => {
                        let (changed, deleted) = (crate::ops::$table.changes_since)(rows, previous)?;
                        Some(RowChanges { rows: Self::$table(changed), deleted })
                    }
                    _ => None,
                }),+ })
            }
            pub fn rows_at(&self, keys: &[u128], deleted: Vec<u128>) -> io::Result<RowChanges> {
                Ok(match self { $(Self::$table(rows) => RowChanges {
                    rows: Self::$table((crate::ops::$table.rows_at)(rows, keys)?),
                    deleted,
                }),+ })
            }
            pub fn apply_changes(mut self, changes: RowChanges) -> io::Result<Self> {
                let RowChanges { rows: mut changed, deleted } = changes;
                match &mut self { $(Self::$table(rows) => {
                    let Self::$table(changed) = &mut changed else {
                        return Err(invalid("row changes of another table"));
                    };
                    *rows = (crate::ops::$table.apply_changes)(std::mem::take(rows), std::mem::take(changed), &deleted)?;
                }),+ }
                Ok(self)
            }
            pub fn patch_from_wire<'a>(
                &mut self,
                patches: &[(u128, u64)],
                wire: &mut dyn FnMut(usize, usize) -> io::Result<Field<'a>>,
            ) -> io::Result<()> {
                match self { $(Self::$table(rows) => (crate::ops::$table.patch)(rows, patches, wire)),+ }
            }
            pub fn encode_checkpoint_rows(&self, output: &mut Vec<u8>) -> io::Result<()> {
                match self { $(Self::$table(rows) => (crate::ops::$table.checkpoint_encode)(rows, output)),+ }
            }
            pub fn encode_endpoint_rows(
                &self,
                edits: &[(u128, u64, bool)],
                out: &mut Vec<u8>,
            ) -> io::Result<()> {
                match self { $(Self::$table(rows) => (crate::ops::$table.endpoint_encode)(rows, edits, out)),+ }
            }
            pub fn apply_endpoint_rows(mut self, edits: EndpointRows, deleted: &[u128]) -> io::Result<Self> {
                let EndpointRows { rows: mut edited, edits } = edits;
                match &mut self { $(Self::$table(before) => {
                    let Self::$table(rows) = &mut edited else {
                        return Err(invalid("endpoint row table mismatch"));
                    };
                    *before = (crate::ops::$table.endpoint_apply)(std::mem::take(before), std::mem::take(rows), edits, deleted)?;
                }),+ }
                Ok(self)
            }
        }
        impl RowRef<'_> {
            pub fn visit_nested_field_gaps(&self, visit: &mut dyn FnMut(&'static str)) {
                match self { $(Self::$variant(row) => row.visit_nested_field_gaps(visit)),+ }
            }
            pub fn visit_wire(
                &self,
                visit: &mut dyn FnMut(usize, Field<'_>) -> io::Result<()>,
            ) -> io::Result<()> {
                match self { $(Self::$variant(row) => row.visit_wire(visit)),+ }
            }
            pub fn not_recorded_fields(&self) -> u64 {
                match self { $(Self::$variant(row) => row.not_recorded_fields()),+ }
            }
            pub const fn table(&self) -> TableId {
                match self { $(Self::$variant(_) => TableId::$table),+ }
            }
            pub fn key(&self) -> u128 {
                match self { $(Self::$variant(row) => row.key()),+ }
            }
        }
        impl<'a> Iterator for RowIter<'a> {
            type Item = RowRef<'a>;
            fn next(&mut self) -> Option<Self::Item> {
                match self { $(Self::$table(rows) => rows.next().map(RowRef::$variant)),+ }
            }
            fn size_hint(&self) -> (usize, Option<usize>) {
                let len = self.len(); (len, Some(len))
            }
            fn nth(&mut self, index: usize) -> Option<Self::Item> {
                match self { $(Self::$table(rows) => rows.nth(index).map(RowRef::$variant)),+ }
            }
        }
        impl ExactSizeIterator for RowIter<'_> {
            fn len(&self) -> usize { match self { $(Self::$table(rows) => rows.len()),+ } }
        }
        impl<'a> IntoIterator for &'a TableRows {
            type Item = RowRef<'a>;
            type IntoIter = RowIter<'a>;
            fn into_iter(self) -> Self::IntoIter { self.iter() }
        }
    };
}

define_tables! {
recorded {
Clock = 0 => Clock(ClockRow),
Campaign = 1 => Campaign(CampaignRow),
Countries = 2 => Country(CountryRow),
CountryLinks = 3 => CountryLink(CountryLinkRow),
Provinces = 4 => Province(ProvinceRow),
States = 5 => State(StateRow),
Divisions = 6 => Division(DivisionRow),
WarRelations = 7 => WarRelation(WarRelationRow),
Factions = 8 => Faction(FactionRow),
FactionMembers = 9 => FactionMember(FactionMemberRow),
Players = 10 => Player(PlayerRow),
HumanControllers = 11 => HumanController(HumanControllerRow),
LandCombats = 12 => LandCombat(LandCombatRow),
Fleets = 13 => Fleet(FleetRow),
TaskForces = 14 => TaskForce(TaskForceRow),
Ships = 15 => Ship(ShipRow),
NavalCombats = 16 => NavalCombat(NavalCombatRow),
NavalCombatParticipants = 17 => NavalCombatParticipant(NavalCombatParticipantRow),
AirWings = 18 => AirWing(AirWingRow),
ArmyOrders = 19 => ArmyOrder(ArmyOrderRow),
Focus = 20 => Focus(FocusRow),
CompletedFocuses = 21 => CompletedFocus(CompletedFocusRow),
ResearchTechnologies = 22 => ResearchTechnology(ResearchTechnologyRow),
ResearchSlots = 23 => ResearchSlot(ResearchSlotRow),
TechnologyDefinitions = 24 => TechnologyDefinition(TechnologyDefinitionRow),
Politics = 25 => Politics(PoliticsRow),
PoliticalParties = 26 => PoliticalParty(PoliticalPartyRow),
ActiveIdeas = 27 => ActiveIdea(ActiveIdeaRow),
DecisionCounts = 28 => DecisionCounts(DecisionCountsRow),
Decisions = 29 => Decision(DecisionRow),
DynamicModifiers = 30 => DynamicModifier(DynamicModifierRow),
PreferredTactics = 31 => PreferredTactic(PreferredTacticRow),
CountryTacticUnlocks = 32 => CountryTacticUnlock(CountryTacticUnlockRow),
TechSharingGroups = 33 => TechSharingGroup(TechSharingGroupRow),
TechSharingMembers = 34 => TechSharingMember(TechSharingMemberRow),
PowerBalances = 35 => PowerBalance(PowerBalanceRow),
PowerBalanceMembers = 36 => PowerBalanceMember(PowerBalanceMemberRow),
PowerBalanceRanges = 37 => PowerBalanceRange(PowerBalanceRangeRow),
PowerBalanceOverrides = 38 => PowerBalanceOverride(PowerBalanceOverrideRow),
ProductionLines = 39 => ProductionLine(ProductionLineRow),
Stockpiles = 40 => Stockpile(StockpileRow),
DivisionEquipment = 41 => DivisionEquipment(DivisionEquipmentRow),
VariantDefinitions = 42 => VariantDefinition(VariantDefinitionRow),
VariantModules = 43 => VariantModule(VariantModuleRow),
VariantStats = 44 => VariantStats(VariantStatsRow),
VariantUpgrades = 45 => VariantUpgrade(VariantUpgradeRow),
ArmyUpgradeGroups = 46 => ArmyUpgradeGroup(ArmyUpgradeGroupRow),
ArmyUpgradeRequests = 47 => ArmyUpgradeRequest(ArmyUpgradeRequestRow),
ArmyUpgradeDeliveries = 48 => ArmyUpgradeDelivery(ArmyUpgradeDeliveryRow),
ArmyUpgradeProduced = 49 => ArmyUpgradeProduced(ArmyUpgradeProducedRow),
CountryFuel = 50 => CountryFuel(CountryFuelRow),
ResourceDefinitions = 51 => ResourceDefinition(ResourceDefinitionRow),
CountryResources = 52 => CountryResource(CountryResourceRow),
ResourceExchanges = 53 => ResourceExchange(ResourceExchangeRow),
PurchaseContracts = 54 => PurchaseContract(PurchaseContractRow),
ProvinceSupply = 55 => ProvinceSupply(ProvinceSupplyRow),
HubMotorization = 56 => HubMotorization(HubMotorizationRow),
DisruptedSupply = 57 => DisruptedSupply(DisruptedSupplyRow),
ForeignHomebases = 58 => ForeignHomebase(ForeignHomebaseRow),
CountryExperience = 59 => CountryExperience(CountryExperienceRow),
StateBuildings = 60 => StateBuilding(BuildingRow),
ProvinceBuildings = 61 => ProvinceBuilding(BuildingRow),
StateBaseResources = 62 => StateBaseResource(StateBaseResourceRow),
BuildingConstruction = 63 => BuildingConstruction(BuildingConstructionRow),
RailwayConstruction = 64 => RailwayConstruction(RailwayConstructionRow),
OccupationSettings = 65 => OccupationSettings(OccupationSettingsRow),
StateOccupationLaws = 66 => StateOccupationLaw(StateOccupationLawRow),
StateGarrisons = 67 => StateGarrison(StateGarrisonRow),
StateAssignedManpower = 68 => StateAssignedManpower(StateAssignedManpowerRow),
CountryOccupationReserveManpower = 69 => CountryOccupationReserveManpower(CountryOccupationReserveManpowerRow),
StateResistance = 70 => StateResistance(StateResistanceRow),
CountryCollaboration = 71 => CountryCollaboration(CountryCollaborationRow),
Characters = 72 => Character(CharacterRow),
CountryLeaderRoles = 73 => CountryLeaderRole(CountryLeaderRoleRow),
AdvisorRoles = 74 => AdvisorRole(AdvisorRoleRow),
UnitLeaders = 75 => UnitLeader(UnitLeaderRow),
UnitLeaderTraits = 76 => UnitLeaderTrait(UnitLeaderTraitRow),
UnitLeaderTraitExperience = 77 => UnitLeaderTraitExperience(UnitLeaderTraitExperienceRow),
ActiveAbilities = 78 => ActiveAbility(ActiveAbilityRow),
Capitulation = 79 => Capitulation(CapitulationRow),
Subjects = 80 => Subject(SubjectRow),
Autonomy = 81 => Autonomy(AutonomyRow),
IntelligenceAgencies = 82 => IntelligenceAgency(IntelligenceAgencyRow),
OperativeMemberships = 83 => OperativeMembership(OperativeMembershipRow),
Cryptology = 84 => Cryptology(CryptologyRow),
IntelNetworks = 85 => IntelNetwork(IntelNetworkRow),
ScriptFlags = 86 => ScriptFlag(ScriptFlagRow),
ScriptVariables = 87 => ScriptVariables(ScriptVariablesRow),
Operations = 88 => Operation(OperationRow),
OperationAssignments = 89 => OperationAssignment(OperationAssignmentRow),
WingEquipment = 90 => WingEquipment(WingEquipmentRow),
AirBases = 91 => AirBase(AirBaseRow),
WingCumulative = 92 => WingCumulative(WingCumulativeRow),
AirRegionHistory = 93 => AirRegionHistory(AirRegionHistoryRow),
AirRegionDamage = 94 => AirRegionDamage(AirRegionDamageRow),
AirAces = 95 => AirAce(AirAceRow),
AirStatistics = 96 => AirStatistics(AirStatisticsRow),
SunkConvoys = 97 => SunkConvoy(SunkConvoyRow),
RailCooldowns = 98 => RailCooldown(RailCooldownRow),
RailEdges = 99 => RailEdge(RailEdgeRow),
LandTheatres = 100 => LandTheatre(LandTheatreRow),
LandTheatreGroups = 101 => LandTheatreGroup(LandTheatreGroupRow),
LandTheatreMembers = 102 => LandTheatreMember(LandTheatreMemberRow),
AirTheatres = 103 => AirTheatre(AirTheatreRow),
AirTheatreGroups = 104 => AirTheatreGroup(AirTheatreGroupRow),
AirTheatreMembers = 105 => AirTheatreMember(AirTheatreMemberRow),
NavalResults = 106 => NavalResult(NavalResultRow),
NavalResultMembers = 107 => NavalResultMember(NavalResultMemberRow),
NavalResultCountries = 108 => NavalResultCountry(NavalResultCountryRow),
SunkShips = 109 => SunkShips(SunkShipsRow),
ProjectPrograms = 110 => ProjectProgram(ProjectProgramRow),
Projects = 111 => Project(ProjectRow),
ProjectHistory = 112 => ProjectHistory(ProjectHistoryRow),
ProjectBreakthroughs = 113 => ProjectBreakthrough(ProjectBreakthroughRow),
Nukes = 114 => Nuke(NukeRow),
RaidCountries = 115 => RaidCountry(RaidCountryRow),
Raids = 116 => Raid(RaidRow),
PeaceConferences = 117 => PeaceConference(PeaceConferenceRow),
WeatherRegions = 118 => WeatherRegion(WeatherRegionRow),
WeatherProvinces = 119 => WeatherProvince(WeatherProvinceRow),
OperationTokens = 120 => OperationTokens(OperationTokensRow),
LexicalTokens = 121 => LexicalToken(LexicalTokenRow),
NavalSupremacy = 122 => NavalSupremacy(NavalSupremacyRow),
RadarCoverage = 123 => RadarCoverage(RadarCoverageRow),
VolunteerHosts = 124 => VolunteerHost(VolunteerHostRow),
TheatreAreas = 125 => TheatreArea(TheatreAreaRow),
StationedUnits = 126 => StationedUnit(StationedUnitRow),
UnitIntel = 127 => UnitIntel(UnitIntelRow),
AirBaseRegistrations = 128 => AirBaseRegistration(AirBaseRegistrationRow),
ProductionLicenses = 129 => ProductionLicense(ProductionLicenseRow),
DeploymentConveyors = 130 => DeploymentConveyor(DeploymentConveyorRow),
DeploymentLines = 131 => DeploymentLine(DeploymentLineRow),
DeploymentManpower = 132 => DeploymentManpower(DeploymentManpowerRow),
DeploymentEquipment = 133 => DeploymentEquipment(DeploymentEquipmentRow),
WorldTension = 134 => WorldTension(WorldTensionRow),
ThreatSources = 135 => ThreatSource(ThreatSourceRow),
ThreatCountryAggregates = 136 => ThreatCountryAggregate(ThreatCountryAggregateRow),
ProductionLicenseRecords = 137 => ProductionLicenseRecord(ProductionLicenseRecordRow),
OrdersGroups = 138 => OrdersGroup(OrdersGroupRow),
OrdersGroupMembers = 139 => OrdersGroupMember(OrdersGroupMemberRow),
ArmyGroupMembers = 140 => ArmyGroupMember(ArmyGroupMemberRow),
IncomingDiplomaticActions = 141 => IncomingDiplomaticAction(IncomingDiplomaticActionRow),
Scientists = 142 => Scientist(ScientistRow),
ScientistSkills = 143 => ScientistSkill(ScientistSkillRow),
RelationOpinions = 144 => RelationOpinion(RelationOpinionRow),
RelationTuples = 145 => RelationTuple(RelationTupleRow),
CountryIntel = 146 => CountryIntel(CountryIntelRow),
ProvinceNames = 147 => ProvinceNames(ProvinceNameRow),
LandCombatProgress = 148 => LandCombatProgress(LandCombatProgressRow),
DivisionTemplates = 149 => DivisionTemplates(DivisionTemplateRow),
DivisionMovement = 150 => DivisionMovement(DivisionMovementRow),
DivisionStatus = 151 => DivisionStatus(DivisionStatusRow),
StateFlags = 152 => StateFlag(StateFlagRow),
ArmyOrderPlans = 153 => ArmyOrderPlan(ArmyOrderPlanRow),
OrdersGroupPlans = 154 => OrdersGroupPlan(OrdersGroupPlanRow),
Fronts = 155 => Front(FrontRow),
CountryAppearance = 156 => CountryAppearance(CountryAppearanceRow),
ArmyIconInputs = 157 => ArmyIconInput(ArmyIconInputRow),
ShipModels = 158 => ShipModel(ShipModelRow),
SupplyNodes = 159 => SupplyNode(SupplyNodeRow),
TrainInventory = 160 => TrainInventory(TrainInventoryRow),
LandCombatDetails = 161 => LandCombatDetails(LandCombatDetailsRow),
LandCombatDivisions = 162 => LandCombatDivisions(LandCombatDivisionRow),
LandCombatModifiers = 163 => LandCombatModifiers(LandCombatModifierRow),
NavalCombatDetails = 164 => NavalCombatDetails(NavalCombatDetailsRow),
NavalCombatShips = 165 => NavalCombatShips(NavalCombatShipRow),
NavalCombatResultDetails = 166 => NavalCombatResultDetails(NavalCombatResultDetailsRow),
ProvinceUnitOrder = 167 => ProvinceUnitOrder(ProvinceUnitOrderRow),
CharacterPortraits = 168 => CharacterPortrait(CharacterPortraitRow),
LeaderPortraits = 169 => LeaderPortrait(LeaderPortraitRow),
TaskForceCounterInputs = 170 => TaskForceCounterInput(TaskForceCounterInputRow),
FleetCounterInputs = 171 => FleetCounterInput(FleetCounterInputRow),
CountryCounterInputs = 172 => CountryCounterInput(CountryCounterInputRow),
OrdersGroupCounterInputs = 173 => OrdersGroupCounterInput(OrdersGroupCounterInputRow),
LeaderPortraitPaths = 174 => LeaderPortraitPath(LeaderPortraitPathRow),
DivisionEtaInputs = 175 => DivisionEtaInputs(DivisionEtaInputsRow),
RaidTargets = 176 => RaidTarget(RaidTargetRow),
NavalBases = 177 => NavalBases(NavalBaseRow),
ResearchInputs = 178 => ResearchInputs(ResearchInputRow),
ResearchAppliedBonuses = 179 => ResearchAppliedBonuses(ResearchAppliedBonusRow),
ResearchModifiers = 180 => ResearchModifiers(ResearchModifierRow),
SimulationFeatures = 181 => SimulationFeatures(SimulationFeatureRow),
CountryVisibility = 182 => CountryVisibility(CountryVisibilityRow),
StateVisibility = 183 => StateVisibility(StateVisibilityRow),
RelationLinks = 184 => RelationLinks(RelationLinkRow),
SliceReads = 185 => SliceReads(SliceReadRow),
DivisionTemplateIcons = 186 => DivisionTemplateIcons(DivisionTemplateIconRow),
FactionTheatres = 187 => FactionTheatres(FactionTheatreRow),
RailwayGunCounterInputs = 188 => RailwayGunCounterInput(RailwayGunCounterInputRow),
CountryLocalSubunits = 189 => CountryLocalSubunits(CountryLocalSubunitRow),
AvailableEquipmentVariants = 190 => AvailableEquipmentVariants(AvailableEquipmentVariantRow),
NewDivisionEquipment = 191 => NewDivisionEquipment(DivisionEquipmentRow),
ModifierDefinitions = 192 => ModifierDefinition(ModifierDefinitionRow),
HiredAdvisors = 193 => HiredAdvisor(HiredAdvisorRow),
CountryStabilityInputs = 194 => CountryStabilityInput(CountryStabilityInputRow),
CountryStabilityLines = 195 => CountryStabilityLine(CountryStabilityLineRow),
CountryFuelConsumers = 196 => CountryFuelConsumer(CountryFuelConsumerRow),
SentVolunteers = 197 => SentVolunteer(SentVolunteerRow),
RaidTargetStatuses = 198 => RaidTargetStatus(RaidTargetStatusRow),
RaidCooldowns = 199 => RaidCooldowns(RaidCooldownRow),
RaidPathDistances = 200 => RaidPathDistances(RaidPathDistanceRow),
RaidCountryInputs = 201 => RaidCountryInput(RaidCountryInputRow),
StockpileArchetypes = 202 => StockpileArchetype(StockpileArchetypeRow),
RaidAirSites = 203 => RaidAirSite(RaidAirSiteRow),
AceRangeInputs = 204 => AceRangeInput(AceRangeInputRow),
StateResourceInputs = 205 => StateResourceInput(StateResourceInputRow),
StateResources = 206 => StateResource(StateResourceRow),
StateDynamicModifiers = 207 => StateDynamicModifier(StateDynamicModifierRow),
CountryBuildingResources = 208 => CountryBuildingResource(CountryBuildingResourceRow),
CountryWars = 209 => CountryWars(CountryWarRow),
NavalRegionAccess = 210 => NavalRegionAccess(NavalRegionAccessRow),
BorderConflicts = 211 => BorderConflicts(BorderConflictRow),
RaidPlayerAllowedTypes = 212 => RaidPlayerAllowedTypes(RaidPlayerAllowedTypeRow),
CountryCommandPower = 213 => CountryCommandPower(CountryCommandPowerRow),
DivisionRetreatBans = 214 => DivisionRetreatBans(DivisionRetreatBanRow),
StateCores = 215 => StateCores(StateCoreRow),
RaidSpeedInputs = 216 => RaidSpeedInput(RaidSpeedInputRow),
RaidEquipment = 217 => RaidEquipment(RaidEquipmentRow),
InvasionPreparations = 218 => InvasionPreparation(InvasionPreparationRow),
CountryCharacters = 219 => CountryCharacter(CountryCharacterRow),
PartyLeaders = 220 => PartyLeader(PartyLeaderRow),
CountryCivilWars = 221 => CountryCivilWar(CountryCivilWarRow),
AdvisorTokens = 222 => AdvisorToken(AdvisorTokenRow),
FactionAdvisors = 223 => FactionAdvisor(FactionAdvisorRow),
LandCombatSides = 224 => LandCombatSide(LandCombatSideRow),
AirRegionalMissions = 225 => AirRegionalMissions(AirRegionalMissionRow),
AirCountryRelations = 226 => AirCountryRelations(AirCountryRelationRow),
AirReferenceWitnesses = 227 => AirReferenceWitnesses(AirReferenceWitnessRow),
NavalMineLevels = 228 => NavalMineLevels(NavalMineLevelRow),
AirMissionInputs = 229 => AirMissionInputs(AirMissionInputRow),
AirSortieBaseCountries = 230 => AirSortieBaseCountries(AirSortieBaseCountryRow),
AirSortieModifiers = 231 => AirSortieModifiers(AirSortieModifierRow),
AirSortieSpecialBases = 232 => AirSortieSpecialBases(AirSortieSpecialBaseRow),
AirSortieModifierMetadata = 233 => AirSortieModifierMetadata(AirSortieModifierMetadataRow),
LocalPlayer = 234 => LocalPlayer(LocalPlayerRow),
AirNavalPatrolCombats = 235 => AirNavalPatrolCombats(AirNavalPatrolCombatRow),
AirNavalPatrolHistories = 236 => AirNavalPatrolHistories(AirNavalPatrolHistoryRow),
RaidFacilities = 237 => RaidFacility(RaidFacilityRow),
RaidAirScores = 238 => RaidAirScore(RaidAirScoreRow),
RaidIntelInputs = 239 => RaidIntelInput(RaidIntelInputRow),
RaidTooltipOperands = 240 => RaidTooltipOperand(RaidTooltipOperandRow),
TaskForceMapMotion = 241 => TaskForceMapMotion(TaskForceMapMotionRow),
FloatingHarborDeployments = 242 => FloatingHarborDeployments(FloatingHarborDeploymentRow),
FacilityMapFlags = 243 => FacilityMapFlags(FacilityMapFlagRow),
CountryRetiredCharacters = 244 => CountryRetiredCharacter(CountryCharacterRow),
CharacterRoleTraits = 245 => CharacterRoleTrait(CharacterRoleTraitRow),
CharacterOperatives = 246 => CharacterOperative(CharacterOperativeRow),
NavalProvinceCombats = 247 => NavalProvinceCombats(NavalProvinceCombatRow),
NavalCombatTransfers = 248 => NavalCombatTransfers(NavalCombatTransferRow),
NavalTransferUnits = 249 => NavalTransferUnits(NavalTransferUnitRow),
TaskForceMissions = 250 => TaskForceMissions(TaskForceMissionRow),
NavalCombatAirBaseWingHandles = 251 => NavalCombatAirBaseWingHandles(NavalCombatAirBaseWingHandlesRow),
CountryFactories = 252 => CountryFactories(CountryFactoriesRow),
NavalMissionTaskForces = 253 => NavalMissionTaskForce(NavalMissionTaskForceRow),
NavalMissionLedgers = 254 => NavalMissionLedger(NavalMissionLedgerRow),
NavalMissionCountries = 255 => NavalMissionCountry(NavalMissionCountryRow),
NavalMissionCommanders = 256 => NavalMissionCommander(NavalMissionCommanderRow),
GlobalSavedEventTargets = 257 => GlobalSavedEventTargets(GlobalSavedEventTargetRow),
ReserveModifierBreakdowns = 258 => ReserveModifierBreakdowns(ReserveModifierBreakdownRow),
PowerBalanceModifierBreakdowns = 259 => PowerBalanceModifierBreakdowns(PowerBalanceModifierBreakdownRow),
LogisticsEquipment = 260 => LogisticsEquipment(LogisticsEquipmentRow),
IndustrialOrganisations = 261 => IndustrialOrganisation(IndustrialOrganisationRow),
IndustrialOrganisationHistory = 262 => IndustrialOrganisationHistoryEntry(IndustrialOrganisationHistoryRow),
ProductionLineOutput = 263 => ProductionLineOutput(ProductionLineOutputRow),
ConstructionLineOutput = 264 => ConstructionLineOutput(ConstructionLineOutputRow),
CombatLogEquipment = 265 => CombatLogEquipment(CombatLogEquipmentRow),
CombatLogState = 266 => CombatLogState(CombatLogStateRow),
LendLeaseEquipment = 267 => LendLeaseEquipment(LendLeaseEquipmentRow),
DivisionCensus = 268 => DivisionCensus(DivisionCensusRow),
EquipmentDestruction = 269 => EquipmentDestruction(EquipmentDestructionRow),
NavalModifierBreakdowns = 270 => NavalModifierBreakdowns(NavalModifierBreakdownRow),
AvailableAdvisors = 271 => AvailableAdvisor(AvailableAdvisorRow),
OwnedWargoals = 272 => OwnedWargoal(OwnedWargoalRow),
TimedIdeas = 273 => TimedIdea(TimedIdeaRow),
DecisionRandomItems = 274 => DecisionRandomItem(DecisionRandomItemRow),
CapturedOperativeReferences = 275 => CapturedOperativeReference(CapturedOperativeReferenceRow),
ReservedCountryNaming = 276 => ReservedCountryNaming(ReservedCountryNamingRow),
AttritionModifierBreakdowns = 277 => AttritionModifierBreakdowns(AttritionModifierBreakdownRow),
CountryProductionModifiers = 278 => CountryProductionModifiers(CountryProductionModifiersRow),
ProductionLineModifiers = 279 => ProductionLineModifiers(ProductionLineModifiersRow),
CountryExperienceGains = 280 => CountryExperienceGains(CountryExperienceGainRow),
CountryGameScoreInputs = 281 => CountryGameScoreInput(CountryGameScoreInputRow),
AirWingGameScoreStats = 282 => AirWingGameScoreStats(AirWingGameScoreStatsRow),
GameScoreMultipliers = 283 => GameScoreMultiplier(GameScoreMultiplierRow),
AgencyUpgradeLevels = 284 => AgencyUpgradeLevel(AgencyUpgradeLevelRow),
OperationCompletions = 285 => OperationCompletion(OperationCompletionRow),
CountryPowerDaily = 286 => CountryPowerDaily(CountryPowerDailyRow),
CountryPowerChanges = 287 => CountryPowerChange(CountryPowerChangeRow),
CountryPowerDailyCosts = 288 => CountryPowerDailyCost(CountryPowerDailyCostRow),
GovernmentChanges = 289 => GovernmentChange(GovernmentChangeRow),
PoliticsCaptureCoverage = 290 => PoliticsCaptureCoverage(PoliticsCaptureCoverageRow),
WarOwnedRelations = 291 => WarOwnedRelations(WarOwnedRelationRow),
WarRelationGoals = 292 => WarRelationGoals(WarRelationGoalRow),
WarOverviewCountries = 293 => WarOverviewCountries(WarOverviewCountryRow),
WarNameRules = 294 => WarNameRules(WarNameRuleRow),
PeaceSettlements = 295 => PeaceSettlements(PeaceSettlementRow),
PeaceBids = 296 => PeaceBids(PeaceSettlementRow),
DivisionEquipmentDeletions = 297 => DivisionEquipmentDeletion(DivisionEquipmentDeletionRow),
DivisionLandInputs = 298 => DivisionLandInputs(DivisionLandInputsRow),
LandCombatResults = 299 => LandCombatResults(LandCombatResultsRow),
DestroyedDivisions = 300 => DestroyedDivision(DestroyedDivisionsRow),
LandEventCoverage = 301 => LandEventCoverage(LandEventCoverageRow),
NavalResultSources = 302 => NavalResultSources(NavalResultSourceRow),
AirLossEvents = 303 => AirLossEvent(AirLossEventRow),
BuildingBombingDamage = 304 => BuildingBombingDamage(BuildingBombingDamageRow),
AirDailyRoster = 305 => AirDailyRoster(AirDailyRosterRow),
EventFeedHistory = 306 => EventFeedHistory(EventFeedHistoryRow),
RocketProductionOutput = 307 => RocketProductionOutput(RocketProductionOutputRow),
ReservedNearestNavies = 308 => ReservedNearestNavy(ReservedNearestNavyRow),
ReservedNearestBases = 309 => ReservedNearestBase(ReservedNearestBaseRow),
TransportNavies = 310 => TransportNavy(TransportNavyRow),
TransportLedgers = 311 => TransportLedger(TransportLedgerRow),
TransportReceivers = 312 => TransportReceiver(TransportReceiverRow),
TransportSearchRegions = 313 => TransportSearchRegion(TransportSearchRegionRow),
TransportSpottingOwners = 314 => TransportSpottingOwner(TransportSpottingOwnerRow),
TransportSpottingRegions = 315 => TransportSpottingRegion(TransportSpottingRegionRow),
TransportAirRoots = 316 => TransportAirRoot(TransportAirRootRow),
TransportAirRegions = 317 => TransportAirRegion(TransportAirRegionRow),
TransportRiskShips = 318 => TransportRiskShips(TransportRiskShipsRow),
NavalModifierTrees = 319 => NavalModifierTrees(NavalModifierTreeRow),
NavalModifierTreeSamples = 320 => NavalModifierTreeSamples(NavalModifierTreeSampleRow),
AirRegionCombat = 321 => AirRegionCombat(AirRegionCombatRow),
NuclearStrikes = 322 => NuclearStrike(NuclearStrikeRow),
LandCombatDivisionModifiers = 323 => LandCombatDivisionModifier(LandCombatDivisionModifierRow),
FuelDemandParts = 324 => FuelDemandPart(FuelDemandPartRow),
MapEvents = 325 => MapEvents(MapEventsRow),
OwnerTransportSpeeds = 326 => OwnerTransportSpeed(OwnerTransportSpeedRow),
ReserveModifierTrees = 327 => ReserveModifierTree(ReserveModifierTreeRow),
BattleSounds = 328 => BattleSound(BattleSoundRow),
OperativeMissions = 329 => OperativeMission(OperativeMissionRow),
StrategicOperatives = 330 => StrategicOperative(StrategicOperativeRow),
AgencyOperationBuffers = 331 => AgencyOperationBuffers(AgencyOperationBuffersRow),
ResourceOrigins = 332 => ResourceOrigin(ResourceOriginRow),
ResourceRights = 333 => ResourceRight(ResourceRightRow),
CountryOilFactors = 334 => CountryOilFactor(CountryOilFactorRow),
StateTemporaryResources = 335 => StateTemporaryResource(StateTemporaryResourceRow),
ConvoyClients = 336 => ConvoyClient(ConvoyClientRow),
TradeRoutes = 337 => TradeRoute(TradeRouteRow),
RegionalConvoyEfficiency = 338 => RegionalConvoyEfficiency(RegionalConvoyEfficiencyRow),
CountryWargoals = 339 => CountryWargoal(CountryWargoalRow),
WargoalTargets = 340 => WargoalTarget(WargoalTargetRow),
WargoalJustifications = 341 => WargoalJustification(WargoalJustificationRow),
IndustrialOrganisationDetails = 342 => IndustrialOrganisationDetails(IndustrialOrganisationDetailsRow),
IndustrialOrganisationPolicies = 343 => IndustrialOrganisationPolicies(IndustrialOrganisationPoliciesRow),
VariantChanges = 344 => VariantChange(VariantChangeRow),
VariantBonusSnapshots = 345 => VariantBonusSnapshot(VariantBonusSnapshotRow),
DesignCountryModifiers = 346 => DesignCountryModifier(DesignCountryModifierRow),
DesignCountryTemplates = 347 => DesignCountryTemplates(DesignCountryTemplatesRow),
DesignObserverContext = 348 => DesignObserverContext(DesignObserverContextRow),
DesignOrganisationLiveness = 349 => DesignOrganisationLiveness(DesignOrganisationLivenessRow),

DivisionHistory = 350 => DivisionHistory(SharedDivisionHistoryRow),
DivisionPanelSources = 351 => DivisionPanelSources(SharedDivisionPanelSourceRow),
DivisionPanelStats = 352 => DivisionPanelStats(DivisionPanelStatsRow),
DoctrineFolders = 353 => DoctrineFolder(DoctrineFolderRow),
DoctrineTracks = 354 => DoctrineTrack(DoctrineTrackRow),
DoctrineLeaderMastery = 355 => DoctrineLeaderMastery(DoctrineLeaderMasteryRow),
DoctrineCostReductions = 356 => DoctrineCostReduction(DoctrineCostReductionRow),
DoctrineMasteryGrants = 357 => DoctrineMasteryGrant(DoctrineMasteryGrantRow),
DoctrineEquipmentBonuses = 358 => DoctrineEquipmentBonus(DoctrineEquipmentBonusRow),
DoctrineCountries = 359 => DoctrineCountry(DoctrineCountryRow),
ScientistDaily = 360 => ScientistDaily(ScientistDailyRow),
FactionAccounts = 361 => FactionAccount(FactionAccountRow),
FactionResearch = 362 => FactionResearch(FactionResearchRow),
FactionMinimumUpgrades = 363 => FactionMinimumUpgrade(FactionMinimumUpgradeRow),
FactionDoctrine = 364 => FactionDoctrine(FactionDoctrineRow),
FactionProjection = 365 => FactionProjection(FactionProjectionRow),
FactionResources = 366 => FactionResource(FactionResourceRow),
FactionGoalStatus = 367 => FactionGoalStatus(FactionGoalStatusRow),
FactionGoalEntries = 368 => FactionGoalEntry(FactionGoalEntryRow),
FactionRules = 369 => FactionRule(FactionRuleRow),
FactionPrograms = 370 => FactionProgram(FactionProgramRow),
FactionManpower = 371 => FactionManpower(FactionManpowerRow),
FactionUnlocks = 372 => FactionUnlock(FactionUnlockRow),
FactionVariables = 373 => FactionVariable(FactionVariableRow),
FactionAdvisorModifiers = 374 => FactionAdvisorModifier(FactionAdvisorModifierRow),
CombatLogGroups = 375 => CombatLogGroups(CombatLogGroupRow),
CombatLogMonths = 376 => CombatLogMonths(CombatLogMonthRow),
CombatLogManpower = 377 => CombatLogManpower(CombatLogManpowerRow),
CombatLogTemplates = 378 => CombatLogTemplates(CombatLogTemplateRow),
CombatLogReferences = 379 => CombatLogReferences(CombatLogReferenceRow),
CombatLogBattles = 380 => CombatLogBattles(CombatLogBattleRow),
CombatLogEnemyEquipment = 381 => CombatLogEnemyEquipment(CombatLogEnemyEquipmentRow),
CombatLogBattleSides = 382 => CombatLogBattleSides(CombatLogBattleSideRow),
CombatLogBattleEquipment = 383 => CombatLogBattleEquipment(CombatLogBattleEquipmentRow),
CombatLogBattleModifiers = 384 => CombatLogBattleModifiers(CombatLogBattleModifierRow),
CombatLogBattleCountries = 385 => CombatLogBattleCountries(CombatLogBattleCountryRow),
CombatLogObservers = 386 => CombatLogObservers(CombatLogObserverRow),
CountryTemplateState = 387 => CountryTemplateState(CountryTemplateStateRow),
NavalRepairCountries = 388 => NavalRepairCountries(NavalRepairCountryRow),
NavalRepairFleets = 389 => NavalRepairFleets(NavalRepairFleetRow),
NavalRepairTaskForces = 390 => NavalRepairTaskForces(NavalRepairTaskForceRow),
NavalTaskForceComposition = 391 => NavalTaskForceComposition(NavalTaskForceCompositionRow),
NavalRepairBases = 392 => NavalRepairBases(NavalRepairBaseRow),
NavalRepairQueue = 393 => NavalRepairQueue(NavalRepairQueueRow),
NavalRefitShips = 394 => NavalRefitShips(NavalRefitShipRow),
NavalRefitProgress = 395 => NavalRefitProgress(NavalRefitProgressRow),
NavalRepairChildren = 396 => NavalRepairChildren(NavalRepairChildRow),
CountryMarket = 397 => CountryMarket(CountryMarketRow),
MarketContractTerms = 398 => MarketContractTerms(MarketContractTermsRow),
LendLeaseAgreements = 399 => LendLeaseAgreement(LendLeaseAgreementRow),
MarketEvents = 400 => MarketEvent(MarketEventRow),
IntelNetworkSummaries = 401 => IntelNetworkSummary(IntelNetworkSummaryRow),
PropagandaEfforts = 402 => PropagandaEffort(PropagandaEffortRow),
IntelContributions = 403 => IntelContribution(IntelContributionRow),
IntelSources = 404 => IntelSource(IntelSourceRow),
IntelNetworkAuxiliaries = 405 => IntelNetworkAuxiliary(IntelNetworkAuxiliaryRow),
MovementStateTerms = 406 => MovementStateTerm(MovementStateTermRow),
CoreSupplyAccess = 407 => CoreSupplyAccess(CoreSupplyAccessRow),
CountryUnitSpeedEntries = 408 => CountryUnitSpeedEntry(CountryUnitSpeedEntryRow),
RiverRelations = 409 => RiverRelation(RiverRelationRow),
DivisionTransportSpeeds = 410 => DivisionTransportSpeed(OwnerTransportSpeedRow),
WarParticipation = 411 => WarParticipation(WarParticipationRow),
WarCapturedProvinces = 412 => WarCapturedProvinces(WarCapturedProvinceRow),
WarLendLeaseHistories = 413 => WarLendLeaseHistories(WarLendLeaseHistoryRow),
AirGroundCrews = 414 => AirGroundCrews(AirGroundCrewRow),
AirTransferInputs = 415 => AirTransferInputs(AirTransferInputRow),
NavalRegionalMines = 416 => NavalRegionalMines(NavalRegionalMineRow),
NavalAccidentReports = 417 => NavalAccidentReports(NavalAccidentReportRow),
NavalDominanceTaskForceRanges = 418 => NavalDominanceTaskForceRanges(NavalMissionTaskForceRow),
NavalPatrolMissionInputs = 419 => NavalPatrolMissionInputs(NavalPatrolMissionInputRow),
CountryUnitBonuses = 420 => CountryUnitBonus(CountryUnitBonusRow),
DivisionModelInputs = 421 => DivisionModelInput(DivisionModelInputRow),
}
derived {
TagHolders = 422 => TagHolder(TagHolderRow),
ArmyTotals = 423 => ArmyTotal(ArmyTotalRow),
ArmyMix = 424 => ArmyMix(ArmyMixRow),
CountryStability = 425 => CountryStability(CountryStabilityRow),
TerritoryTotals = 426 => TerritoryTotal(TerritoryTotalRow),
TagNames = 427 => TagName(TagNameRow),
GroupSpans = 428 => GroupSpan(GroupSpanRow),
Groups = 429 => Group(GroupRow),
GroupNames = 430 => GroupName(GroupNameRow),
WarEvents = 431 => WarEvent(WarEventRow),
LookSpans = 432 => LookSpan(LookSpanRow),
LookFacts = 433 => LookFact(LookFactRow),
BalanceDrops = 434 => BalanceDrop(BalanceDropRow),
AirForceTotals = 435 => AirForceTotal(AirForceTotalRow),
AirForceParts = 436 => AirForcePart(AirForcePartRow),
AirForceWingKinds = 437 => AirForceWingKind(AirForceWingKindRow),
AirForceWingSignatures = 438 => AirForceWingSignature(AirForceWingSignatureRow),
NavyTotals = 439 => NavyTotal(NavyTotalRow),
NavyClasses = 440 => NavyClass(NavyClassRow),
CountryDeployedManpower = 441 => CountryDeployedManpower(CountryDeployedManpowerRow),
MilitaryAid = 442 => MilitaryAid(MilitaryAidRow),
SupplyHealth = 443 => SupplyHealth(SupplyHealthRow),
CountryExperienceDaily = 444 => CountryExperienceDaily(CountryExperienceDailyRow),
CountryGameScores = 445 => CountryGameScore(CountryGameScoreRow),
StabilityParts = 446 => StabilityPart(StabilityPartRow),
StabilityPartKeys = 447 => StabilityPartKey(StabilityPartKeyRow),
ThreatEvents = 448 => ThreatEvent(ThreatEventRow),
EquipmentLossTotals = 449 => EquipmentLossTotal(EquipmentLossTotalRow),
CombatLogDropped = 450 => CombatLogDropped(CombatLogDroppedRow),
ShipLosses = 451 => ShipLoss(ShipLossRow),
EquipmentLossCoverage = 452 => EquipmentLossCoverage(EquipmentLossCoverageRow),
StockByVariant = 453 => StockByVariant(StockByVariantRow),
DivisionEquipmentCounts = 454 => DivisionEquipmentCount(DivisionEquipmentCountRow),
DivisionEquipmentByType = 455 => DivisionEquipmentByType(DivisionEquipmentTypeRow),
DivisionEquipmentByDesign = 456 => DivisionEquipmentByDesign(DivisionEquipmentDesignRow),
DivisionEquipmentByTemplate = 457 => DivisionEquipmentByTemplate(DivisionEquipmentTemplateRow),
FuelDays = 458 => FuelDay(FuelDayRow),
FuelDemandTotals = 459 => FuelDemandTotal(FuelDemandTotalRow),
TradeFlows = 460 => TradeFlow(TradeFlowRow),
ConstructionProjects = 461 => ConstructionProject(ConstructionProjectRow),
ConstructionSpend = 462 => ConstructionSpend(ConstructionSpendRow),
ProductionTotals = 463 => ProductionTotal(ProductionTotalRow),
ProductionCountryTotals = 464 => ProductionCountryTotal(ProductionCountryTotalRow),
ProductionCoverage = 465 => ProductionCoverage(ProductionCoverageRow),
DockyardRepairRates = 466 => DockyardRepairRate(DockyardRepairRateRow),
LandBattles = 467 => LandBattle(LandBattleRow),
LandBattleEnds = 468 => LandBattleEnd(LandBattleEndRow),
NavalBattles = 469 => NavalBattle(NavalBattleRow),
NavalResultObservations = 470 => NavalResultObservation(NavalResultObservationRow),
NavalLossTotals = 471 => NavalLossTotal(NavalLossTotalRow),
DivisionEvents = 472 => DivisionEvent(DivisionEventRow),
LeaderBattles = 473 => LeaderBattle(LeaderBattleRow),
LeaderTraitGains = 474 => LeaderTraitGain(LeaderTraitGainRow),
PowerSpendTotals = 475 => PowerSpendTotal(PowerSpendTotalRow),
PowerItems = 476 => PowerItem(PowerItemRow),
PowerDayParts = 477 => PowerDayPart(PowerDayPartRow),
PowerHolds = 478 => PowerHold(PowerHoldRow),
PowerSpendCoverage = 479 => PowerSpendCoverage(PowerSpendCoverageRow),
ResearchAssignments = 480 => ResearchAssignment(ResearchAssignmentRow),
ResearchCoverage = 481 => ResearchCoverage(ResearchCoverageRow),
FactionAccountOwners = 482 => FactionAccountOwner(FactionAccountOwnerRow),
PeaceOutcomes = 483 => PeaceOutcome(PeaceOutcomeRow),
PeaceConferenceSpans = 484 => PeaceConferenceSpan(PeaceConferenceSpanRow),
CasualtyLifetimes = 485 => CasualtyLifetime(CasualtyLifetimeRow),
CasualtyTotals = 486 => CasualtyTotal(CasualtyTotalRow),
OccupierTotals = 487 => OccupierTotal(OccupierTotalRow),
AirMissionCounts = 488 => AirMissionCount(AirMissionCountRow),
AirRegionWings = 489 => AirRegionWing(AirRegionWingRow),
FeedEvents = 490 => FeedEvent(FeedEventRow),
ProductionTypeTotals = 491 => ProductionTypeTotal(ProductionTypeTotalRow),
FeedOpenEvents = 492 => FeedOpenEvent(FeedOpenEventRow),
FeedOpenDecisions = 493 => FeedOpenDecision(FeedOpenDecisionRow),
FeedGuarantees = 494 => FeedGuarantee(FeedGuaranteeRow),
NavalRegionControl = 495 => NavalRegionControl(NavalRegionControlRow),
CountryNukeTotals = 496 => CountryNukeTotal(CountryNukeTotalRow),
RaidEnds = 497 => RaidEnd(RaidEndRow),
ConstructionLineEnds = 498 => ConstructionLineEnd(ConstructionLineEndRow),
AirMissionWings = 499 => AirMissionWing(AirMissionWingRow),
LeaderBattleTotals = 500 => LeaderBattleTotal(LeaderBattleTotalRow),
LeaderTraitDates = 501 => LeaderTraitDate(LeaderTraitDateRow),
LeaderCommandSpans = 502 => LeaderCommandSpan(LeaderCommandSpanRow),
LeaderCommands = 503 => LeaderCommand(LeaderCommandRow),
ThreatTotals = 504 => ThreatTotal(ThreatTotalRow),
FactionTotals = 505 => FactionTotal(FactionTotalRow),
AirRegionActivity = 506 => AirRegionActivity(AirRegionActivityRow),
AirTheatreRegions = 507 => AirTheatreRegion(AirTheatreRegionRow),
AirRegionDays = 508 => AirRegionDay(AirRegionDayRow),
AirOwnerDays = 509 => AirOwnerDay(AirOwnerDayRow),
TerritoryRegionTotals = 510 => TerritoryRegionTotal(TerritoryRegionTotalRow),
ProducedValues = 511 => ProducedValue(ProducedValueRow),
AirLossTotals = 512 => AirLossTotal(AirLossTotalRow),
BombingTotals = 513 => BombingTotal(BombingTotalRow),
GarrisonStrengths = 514 => GarrisonStrength(GarrisonStrengthRow),
}
recorded {
LandUnitOrder = 515 => LandUnitOrder(LandUnitOrderRow),
StrategicRegionWeights = 516 => StrategicRegionWeight(StrategicRegionWeightRow),
StateBuildingInputs = 517 => StateBuildingInput(StateBuildingInputRow),
}
derived {
PowerSpendDays = 518 => PowerSpendDay(PowerSpendDayRow),
}
recorded {
CombatEngagementRefreshes = 519 => CombatEngagementRefresh(CombatEngagementRefreshRow),
LandCombatEdges = 520 => LandCombatEdge(LandCombatEdgesRow),
FuelAwardRecipients = 521 => FuelAwardRecipient(FuelAwardRecipientRow),
ScriptVariableNames = 522 => ScriptVariableName(ScriptVariableNameRow),
ScriptVariableValues = 523 => ScriptVariableValue(ScriptVariableValueRow),
LandCombatResultObservers = 524 => LandCombatResultObserver(CombatLogObserverRow),
LandDivisionDamage = 525 => LandDivisionDamage(LandDivisionDamageRow),
}
derived {
DivisionKills = 526 => DivisionKill(DivisionKillsRow),
PowerSpendPayments = 527 => PowerSpendPayment(PowerSpendPaymentRow),
PowerSpendGains = 528 => PowerSpendGain(PowerSpendGainRow),
}
recorded {
ProductionLineConversions = 529 => ProductionLineConversion(ProductionLineConversionRow),
SubunitDesigns = 530 => SubunitDesign(SubunitDesignRow),
}
derived {
ArmyGroupTotals = 531 => ArmyGroupTotal(ArmyGroupTotalRow),
TemperatureContent = 532 => TemperatureContent(TemperatureContentRow),
}
recorded {
CountryEquipmentModules = 533 => CountryEquipmentModule(CountryEquipmentModuleRow),
EquipmentAvailability = 534 => EquipmentAvailability(EquipmentAvailabilityRow),
}
}

impl TableId {
    pub fn skip_snapshot(&self, fields: usize, input: &mut Decoder<'_>) -> io::Result<()> {
        let schema = &self.schema()[..fields];
        let minimum = 1 + schema
            .iter()
            .map(|kind| kind.minimum_row_bytes())
            .sum::<usize>();
        let count = input.count(minimum)?;
        if count > 1 && self.key_bits() == 0 {
            return Err(invalid("singleton table cannot contain multiple rows"));
        }
        let mut previous = 0;
        for index in 0..count {
            let key = self.decode_key(previous, input)?;
            if index != 0 && key <= previous {
                return Err(invalid("row keys did not advance"));
            }
            previous = key;
            for kind in schema {
                kind.decode(input)?;
            }
        }
        Ok(())
    }

    pub fn skip_delta(&self, fields: usize, input: &mut Decoder<'_>) -> io::Result<()> {
        let schema = &self.schema()[..fields];
        let width = fields.div_ceil(8);
        let count = input.count(1 + width)?;
        let mut previous = 0;
        for index in 0..count {
            let key = self.decode_key(previous, input)?;
            if index != 0 && key <= previous {
                return Err(invalid("delta keys did not advance"));
            }
            previous = key;
            let mut bytes = [0; 8];
            bytes[..width].copy_from_slice(input.take(width)?);
            let mask = u64::from_le_bytes(bytes);
            if mask == 0 || mask & !full_mask(fields) != 0 {
                return Err(invalid("invalid discarded delta mask"));
            }
            for (i, kind) in schema.iter().enumerate() {
                if mask & (1 << i) != 0 {
                    kind.decode_change(input)?;
                }
            }
        }
        let count = input.count(1)?;
        previous = 0;
        for index in 0..count {
            let key = self.decode_key(previous, input)?;
            if index != 0 && key <= previous {
                return Err(invalid("deleted keys did not advance"));
            }
            previous = key;
        }
        Ok(())
    }

    pub fn byte_field(self, field: usize) -> bool {
        matches!(
            self.schema().get(field),
            Some(Kind::Bytes | Kind::U32List | Kind::U64List | Kind::Opaque)
        )
    }

    pub fn field_span<'a>(self, field: usize, input: &mut Decoder<'a>) -> io::Result<&'a [u8]> {
        let before = input.rest();
        self.schema()[field].decode(input)?;
        Ok(&before[..before.len() - input.remaining()])
    }

    pub fn change_span<'a>(self, field: usize, input: &mut Decoder<'a>) -> io::Result<&'a [u8]> {
        let before = input.rest();
        self.schema()[field].decode_change(input)?;
        Ok(&before[..before.len() - input.remaining()])
    }

    pub fn walk_update<'a>(
        self,
        bytes: &'a [u8],
        format: u16,
        visit: &mut dyn FnMut(Token, &'a [u8]),
    ) -> io::Result<()> {
        let mut input = Decoder::new(bytes);
        input.format = format;
        let fields = self.field_count();
        let (status, token) = span(&mut input, |input| input.u8())?;
        visit(Token::Status, token);
        match status {
            0 | 3 => {
                if status == 3 {
                    let (missing, token) = span(&mut input, |input| input.u32())?;
                    if missing == 0 {
                        return Err(invalid("truncated table has no missing rows"));
                    }
                    visit(Token::Missing, token);
                }
                let minimum = self.minimum_row_bytes();
                self.walk_rows(fields, WalkRows::Snapshot, minimum, &mut input, visit)?;
            }
            1 => {
                let (_, token) = span(&mut input, |input| input.i32())?;
                visit(Token::Baseline, token);
                let minimum = self.minimum_delta_bytes();
                self.walk_rows(fields, WalkRows::Changed, minimum, &mut input, visit)?;
                self.walk_rows(fields, WalkRows::Deleted, 1, &mut input, visit)?;
            }
            2 => {
                let (_, token) = span(&mut input, |input| input.i32())?;
                visit(Token::Baseline, token);
            }
            4 => {
                let (reason, token) = span(&mut input, |input| input.string())?;
                if reason.is_empty() {
                    return Err(invalid("unavailable table needs a reason"));
                }
                visit(Token::Reason, token);
            }
            5 => {}
            _ => return Err(invalid("unknown table status")),
        }
        input.finish()
    }

    fn walk_rows<'a>(
        self,
        fields: usize,
        rows: WalkRows,
        minimum: usize,
        input: &mut Decoder<'a>,
        visit: &mut dyn FnMut(Token, &'a [u8]),
    ) -> io::Result<()> {
        let schema = &self.schema()[..fields];
        let width = fields.div_ceil(8);
        let (count, token) = span(input, |input| input.count(minimum))?;
        visit(Token::Count, token);
        let mut previous = 0;
        for index in 0..count {
            let (key, token) = span(input, |input| self.decode_key(previous, input))?;
            if index != 0 && key <= previous {
                return Err(invalid("row keys did not advance"));
            }
            previous = key;
            visit(Token::Key(key), token);
            match rows {
                WalkRows::Snapshot => {
                    for (field, kind) in schema.iter().enumerate() {
                        let (_, token) = span(input, |input| kind.decode(input).map(|_| ()))?;
                        visit(Token::Field(field), token);
                    }
                }
                WalkRows::Changed => {
                    let (mask, token) = span(input, |input| {
                        let mut bytes = [0; 8];
                        bytes[..width].copy_from_slice(input.take(width)?);
                        Ok(u64::from_le_bytes(bytes))
                    })?;
                    if mask == 0 || mask & !full_mask(fields) != 0 {
                        return Err(invalid("invalid recorded delta mask"));
                    }
                    visit(Token::Mask, token);
                    for (field, kind) in schema.iter().enumerate() {
                        if mask & (1 << field) != 0 {
                            let (_, token) =
                                span(input, |input| kind.decode_change(input).map(|_| ()))?;
                            visit(Token::Field(field), token);
                        }
                    }
                }
                WalkRows::Deleted => {}
            }
        }
        Ok(())
    }

    pub const fn field_count(self) -> usize {
        self.schema().len()
    }

    pub const fn mask_width(self) -> usize {
        self.field_count().div_ceil(8)
    }

    pub const fn full_mask(self) -> u64 {
        full_mask(self.field_count())
    }

    pub fn minimum_row_bytes(self) -> usize {
        1 + self.schema()[..self.field_count()]
            .iter()
            .map(|kind| kind.minimum_row_bytes())
            .sum::<usize>()
    }

    pub fn minimum_delta_bytes(self) -> usize {
        1 + self.field_count().div_ceil(8)
            + self.schema()[..self.field_count()]
                .iter()
                .map(|kind| kind.minimum_change_bytes())
                .min()
                .unwrap_or(0)
    }

    pub fn check_key(self, key: u128) -> io::Result<()> {
        if self.key_bits() < 128 && key >> self.key_bits() != 0 {
            return Err(invalid("row key exceeds native width"));
        }
        if matches!(
            self,
            Self::Clock | Self::Campaign | Self::GameScoreMultipliers
        ) && key != 0
        {
            return Err(invalid("singleton row key must be zero"));
        }
        Ok(())
    }

    pub fn encode_key(self, key: u128, previous: u128, output: &mut Vec<u8>) -> io::Result<()> {
        self.check_key(key)?;
        let difference = key
            .checked_sub(previous)
            .ok_or_else(|| invalid("row keys decreased"))?;
        allocation::reserve(output, 19)?;
        put_varint(output, difference);
        Ok(())
    }

    pub fn decode_key(self, previous: u128, decoder: &mut Decoder<'_>) -> io::Result<u128> {
        let difference = decoder.varint()?;
        let key = previous
            .checked_add(difference)
            .ok_or_else(|| invalid("row key addition overflow"))?;
        self.check_key(key)?;
        Ok(key)
    }

    fn check_mask(self, mask: u64) -> io::Result<()> {
        if mask == 0 || mask & !self.full_mask() != 0 {
            return Err(invalid("delta field mask is empty or has unknown bits"));
        }
        Ok(())
    }
}

impl TableRows {
    pub fn field_gaps(&self) -> impl Iterator<Item = (&'static str, usize)> + use<> {
        let (fields, nested) = self.field_gaps_by_level();
        fields.chain(nested)
    }

    pub fn field_gaps_by_level(
        &self,
    ) -> (
        impl Iterator<Item = (&'static str, usize)> + use<>,
        impl Iterator<Item = (&'static str, usize)> + use<>,
    ) {
        let table = self.table();
        let mut missing = [0_usize; u64::BITS as usize];
        let mut nested = std::collections::BTreeMap::<&'static str, usize>::new();
        for row in self {
            let mut fields = row.not_recorded_fields();
            while fields != 0 {
                missing[fields.trailing_zeros() as usize] += 1;
                fields &= fields - 1;
            }
            row.visit_nested_field_gaps(&mut |name| {
                *nested.entry(name).or_default() += 1;
            });
        }
        let fields = missing
            .into_iter()
            .enumerate()
            .filter(|&(_, count)| count != 0)
            .map(move |(field, count)| (table.field_name(field).unwrap_or("unnamed field"), count));
        (fields, nested.into_iter())
    }

    pub fn supports_optional_i32_fill(&self, column: usize) -> bool {
        matches!(self, Self::RailCooldowns(_) if column == 3)
    }

    pub fn fill_optional_i32(&mut self, column: usize, value: Option<i32>) -> io::Result<bool> {
        match self {
            Self::RailCooldowns(rows) if column == 3 => {
                let target = Recorded::Value(value);
                let mut changed = false;
                for row in rows {
                    if row.selection_hour != target {
                        row.selection_hour = target;
                        changed = true;
                    }
                }
                Ok(changed)
            }
            _ => Err(invalid("uniform optional i32 fill targets an unsupported column")),
        }
    }
}

#[cfg(feature = "test-support")]
impl TableRows {
    pub fn fixture_prefix(&self, fields: usize) -> Vec<u8> {
        let table = self.table();
        let mut current = Vec::new();
        self.encode_rows(&mut current).unwrap();
        let mut input = Decoder::new(&current);
        let mut prefix = Vec::new();
        let mut previous = 0;
        for _ in 0..self.len() {
            let start = current.len() - input.remaining();
            previous = table.decode_key(previous, &mut input).unwrap();
            for kind in &table.schema()[..fields] {
                kind.decode(&mut input).unwrap();
            }
            let end = current.len() - input.remaining();
            prefix.extend_from_slice(&current[start..end]);
            for kind in &table.schema()[fields..] {
                kind.decode(&mut input).unwrap();
            }
        }
        input.finish().unwrap();
        prefix
    }
}

impl TryFrom<u16> for TableId {
    type Error = io::Error;

    fn try_from(value: u16) -> io::Result<Self> {
        Self::ALL
            .iter()
            .find(|id| **id as u16 == value)
            .copied()
            .ok_or_else(|| invalid("unknown table id"))
    }
}

#[derive(Clone, Copy)]
enum WalkRows {
    Snapshot,
    Changed,
    Deleted,
}

fn span<'a, T>(
    input: &mut Decoder<'a>,
    read: impl FnOnce(&mut Decoder<'a>) -> io::Result<T>,
) -> io::Result<(T, &'a [u8])> {
    let before = input.rest();
    let value = read(input)?;
    Ok((value, &before[..before.len() - input.remaining()]))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Status,
    Baseline,
    Count,
    Missing,
    Reason,
    Key(u128),
    Mask,
    Field(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct RowChanges {
    rows: TableRows,
    deleted: Vec<u128>,
}

impl RowChanges {
    pub fn new(rows: TableRows, deleted: Vec<u128>) -> Self {
        Self { rows, deleted }
    }

    pub fn rows(&self) -> &TableRows {
        &self.rows
    }

    pub fn deleted(&self) -> &[u128] {
        &self.deleted
    }

    pub fn heap_bytes(&self) -> usize {
        self.rows.heap_bytes() + self.deleted.capacity() * size_of::<u128>()
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            rows: self.rows.try_clone_validated()?,
            deleted: allocation::copy_vec(&self.deleted)?,
        })
    }
}

pub fn field_from_wire<T: NativeValue>(
    table: TableId,
    column: usize,
    field: Field<'_>,
) -> io::Result<T> {
    from_wire_field(field, table.display_step(column))
}

pub fn encode_delta(
    table: TableId,
    delta: &DeltaRow,
    previous_key: u128,
    output: &mut Vec<u8>,
) -> io::Result<()> {
    if delta.recorded_fields != table.field_count() || delta.format != crate::FORMAT_VERSION {
        return Err(invalid("historical fields cannot be re-encoded"));
    }
    table.check_key(delta.key)?;
    table.check_mask(delta.mask)?;
    let mut decoder = Decoder::new(&delta.values);
    for (index, kind) in table.schema().iter().enumerate() {
        if delta.mask & (1_u64 << index) != 0 {
            kind.decode_change(&mut decoder)?;
        }
    }
    decoder.finish()?;
    table.encode_key(delta.key, previous_key, output)?;
    allocation::reserve(
        output,
        allocation::add(table.mask_width(), delta.values.len())?,
    )?;
    output.extend_from_slice(&delta.mask.to_le_bytes()[..table.mask_width()]);
    output.extend_from_slice(&delta.values);
    Ok(())
}

pub fn decode_delta(
    table: TableId,
    previous_key: u128,
    decoder: &mut Decoder<'_>,
) -> io::Result<DeltaRow> {
    let (key, mask, fields, values) = decode_delta_with(table, previous_key, decoder)?;
    let values = allocation::copy_vec(values)?;
    #[cfg(feature = "test-support")]
    delta_decode_ownership::record();
    Ok(DeltaRow {
        format: decoder.format,
        key,
        mask,
        values,
        recorded_fields: fields,
    })
}

pub fn validate_delta_row(
    table: TableId,
    previous_key: u128,
    decoder: &mut Decoder<'_>,
) -> io::Result<u128> {
    decode_delta_with(table, previous_key, decoder).map(|(key, ..)| key)
}

fn decode_delta_with<'a>(
    table: TableId,
    previous_key: u128,
    decoder: &mut Decoder<'a>,
) -> io::Result<(u128, u64, usize, &'a [u8])> {
    let key = table.decode_key(previous_key, decoder)?;
    let mut mask_bytes = [0; 8];
    let fields = table.field_count();
    let width = fields.div_ceil(8);
    mask_bytes[..width].copy_from_slice(decoder.take(width)?);
    let mask = u64::from_le_bytes(mask_bytes);
    if mask == 0 || mask & !full_mask(fields) != 0 {
        return Err(invalid("invalid recorded delta mask"));
    }
    let values = decoder.rest();
    for (index, kind) in table.schema().iter().enumerate() {
        if mask & (1_u64 << index) != 0 {
            kind.decode_change(decoder)?;
        }
    }
    Ok((
        key,
        mask,
        fields,
        &values[..values.len() - decoder.remaining()],
    ))
}

#[cfg(feature = "test-support")]
pub mod delta_decode_ownership {
    use std::cell::Cell;

    thread_local! {
        static OWNED_ROWS: Cell<Option<usize>> = const { Cell::new(None) };
    }

    pub(super) fn record() {
        OWNED_ROWS.with(|count| {
            if let Some(value) = count.get() {
                count.set(Some(value + 1));
            }
        });
    }

    pub fn count<T>(read: impl FnOnce() -> T) -> (T, usize) {
        struct Reset(Option<usize>);
        impl Drop for Reset {
            fn drop(&mut self) {
                OWNED_ROWS.with(|count| count.set(self.0));
            }
        }
        let _reset = Reset(OWNED_ROWS.with(|count| count.replace(Some(0))));
        let result = read();
        let count = OWNED_ROWS.with(|count| count.get().unwrap());
        (result, count)
    }
}

pub const PACKET_HOUR_HOSTS: [TableId; 10] = [
    TableId::DivisionMovement,
    TableId::CountryCounterInputs,
    TableId::ReservedCountryNaming,
    TableId::TaskForceCounterInputs,
    TableId::TaskForceMapMotion,
    TableId::RailwayGunCounterInputs,
    TableId::SimulationFeatures,
    TableId::RelationLinks,
    TableId::CountryWars,
    TableId::DivisionTemplateIcons,
];
#[cfg(feature = "test-support")]
pub fn packet_hours(rows: &TableRows) -> Vec<PacketHour> {
    fn some<T>(field: &Recorded<Option<T>>, hour: impl Fn(&T) -> PacketHour) -> Option<PacketHour> {
        match field {
            Recorded::Value(Some(packet)) => Some(hour(packet)),
            _ => None,
        }
    }
    fn value<T>(field: &Recorded<T>, hour: impl Fn(&T) -> PacketHour) -> Option<PacketHour> {
        match field {
            Recorded::Value(packet) => Some(hour(packet)),
            Recorded::NotRecorded => None,
        }
    }
    let mut hours = Vec::new();
    match rows {
        TableRows::DivisionMovement(rows) => {
            for row in rows {
                hours.extend(some(&row.combat_references, |p| p.sample_hour));
            }
        }
        TableRows::CountryCounterInputs(rows) => {
            for row in rows {
                hours.extend(some(&row.directed_wars, |p| p.sample_hour));
            }
        }
        TableRows::ReservedCountryNaming(rows) => {
            for row in rows {
                hours.extend(some(&row.launch_sources, |p| p.sample_hour));
                hours.extend(some(&row.reverse_visibility, |p| p.sample_hour));
            }
        }
        TableRows::TaskForceCounterInputs(rows) => {
            for row in rows {
                hours.extend(some(&row.port_mission, |p| p.sample_hour));
            }
        }
        TableRows::TaskForceMapMotion(rows) => {
            for row in rows {
                hours.extend(some(&row.fresh, |p| p.sample_hour));
            }
        }
        TableRows::RailwayGunCounterInputs(rows) => {
            for row in rows {
                hours.extend(some(&row.fresh, |p| p.sample_hour));
                hours.extend(some(&row.combat_references, |p| p.sample_hour));
            }
        }
        TableRows::SimulationFeatures(rows) => {
            for row in rows {
                hours.extend(value(&row.runtime_scalars, |p| p.sample_hour));
            }
        }
        TableRows::RelationLinks(rows) => {
            for row in rows {
                hours.extend(some(&row.transport_subject, |p| p.sample_hour));
            }
        }
        TableRows::CountryWars(rows) => {
            for row in rows {
                hours.extend(some(&row.ordered, |p| p.sample_hour));
            }
        }
        TableRows::DivisionTemplateIcons(rows) => {
            for row in rows {
                hours.extend(some(&row.display_name, |p| p.sample_hour));
            }
        }
        other => panic!("{:?} holds no packet hour", other.table()),
    }
    hours
}
pub const RESERVED_SPLIT_TABLES: [TableId; 9] = [
    TableId::TransportNavies,
    TableId::TransportLedgers,
    TableId::TransportReceivers,
    TableId::TransportSearchRegions,
    TableId::TransportSpottingOwners,
    TableId::TransportSpottingRegions,
    TableId::TransportAirRoots,
    TableId::TransportAirRegions,
    TableId::TransportRiskShips,
];
#[cfg(feature = "test-support")]
fn samples<T: RowCodec + Clone>(row: T, tick: usize, key: impl Fn(&mut T, u128)) -> Vec<T> {
    let last = (1u128 << T::KEY_BITS) - 1;
    [0, 1, last]
        .into_iter()
        .take(if tick % 17 < 5 { 3 } else { 2 })
        .map(|value| {
            let mut row = row.clone();
            key(&mut row, value);
            row
        })
        .collect()
}

#[cfg(feature = "test-support")]
pub fn sample_politics_table(table: TableId, tick: usize) -> Option<TableRows> {
    let epoch = tick as u64 + 1;
    let hour = (tick as i32).saturating_mul(24);
    let raw = [i64::MIN, -1, i64::MAX][tick % 3];
    let cost = [0, 1, -1][tick % 3];
    let integer = [0, 1, u32::MAX][tick % 3];
    let wide = [0, 1, u64::MAX][tick % 3];
    let maybe = (!tick.is_multiple_of(4)).then_some(integer);
    let identity = PowerIdentity {
        action: if tick.is_multiple_of(2) {
            PowerAction::Execute
        } else {
            PowerAction::Replace
        },
        item_token: maybe,
        item_key: vec![0xff, tick as u8, 0x80],
        slot_key: vec![tick as u8],
        character: maybe,
        object_kind: if tick.is_multiple_of(2) {
            PowerObjectKind::Leader
        } else {
            PowerObjectKind::Organisation
        },
        object_reference: Some(wide),
        target_country: maybe,
        target_state: maybe,
        target_region: maybe,
        origin_kind: if tick.is_multiple_of(2) {
            PowerOriginKind::Focus
        } else {
            PowerOriginKind::Event
        },
        origin_token: maybe,
        origin_key: vec![tick as u8],
    };
    let cause = [
        PowerCause::DailyGain,
        PowerCause::Diplomacy,
        PowerCause::AbilityUpkeep,
    ][tick % 3];
    let site = if tick.is_multiple_of(2) {
        PowerSite::AddPoliticalPower
    } else {
        PowerSite::AbilityUpkeep
    };
    Some(match table {
        TableId::CountryPowerDaily => TableRows::CountryPowerDaily(samples(
            CountryPowerDailyRow {
                country: 0,
                instance: integer,
                epoch,
                day_hour: hour,
                pp_gross_gain_raw: maybe.map(|_| raw),
                pp_cost_raw: maybe.map(|_| cost),
                pp_net_gain_raw: maybe.map(|_| raw.wrapping_sub(cost)),
                pp_realized_delta_raw: maybe.map(|_| raw),
                pp_sequence: maybe.map(|_| wide),
                cp_gain_raw: maybe.map(|_| raw),
                cp_realized_delta_raw: maybe.map(|_| raw),
                cp_sequence: maybe.map(|_| wide.wrapping_add(1)),
            },
            tick,
            |row, key| row.country = key as u32,
        )),
        TableId::CountryPowerChanges => TableRows::CountryPowerChanges(samples(
            CountryPowerChangeRow {
                country: 0,
                instance: integer,
                sequence: 0,
                epoch,
                hour,
                currency: if tick.is_multiple_of(2) {
                    PowerCurrency::Political
                } else {
                    PowerCurrency::Command
                },
                operation: if tick.is_multiple_of(2) {
                    PowerOperation::Subtract
                } else {
                    PowerOperation::Grant
                },
                balance_before_raw: raw.wrapping_add(1),
                balance_after_raw: RetiredI64(0),
                requested_delta_raw: maybe.map(|_| raw),
                cause,
                site,
                identity,
                realized_delta_raw: Recorded::Value(raw.wrapping_sub(raw.wrapping_add(1))),
            },
            tick,
            |row, key| {
                row.country = (key >> 64) as u32;
                row.sequence = key as u64;
            },
        )),
        TableId::CountryPowerDailyCosts => TableRows::CountryPowerDailyCosts(samples(
            CountryPowerDailyCostRow {
                country: 0,
                instance: integer,
                ordinal: 0,
                epoch,
                day_hour: hour,
                pp_sequence: wide,
                component: [
                    PowerDailyCostKind::MioProduction,
                    PowerDailyCostKind::Relation,
                    PowerDailyCostKind::PoliticalPowerCostModifier,
                ][tick % 3],
                cost_raw: raw,
                cause,
                site,
                identity,
            },
            tick,
            |row, key| {
                row.country = (key >> 32) as u32;
                row.ordinal = key as u32;
            },
        )),
        TableId::GovernmentChanges => TableRows::GovernmentChanges(samples(
            GovernmentChangeRow {
                country: 0,
                instance: integer,
                sequence: 0,
                epoch,
                hour,
                before_party: maybe,
                after_party: Some(integer),
                before_ideology: maybe,
                after_ideology: Some(integer.wrapping_add(1)),
                cause: if tick.is_multiple_of(2) {
                    GovernmentCause::SetPoliticsEffect
                } else {
                    GovernmentCause::ElectionOnAction
                },
                actor_country: maybe,
                origin_kind: if tick.is_multiple_of(2) {
                    PowerOriginKind::Event
                } else {
                    PowerOriginKind::Focus
                },
                origin_token: maybe,
                origin_key: vec![0xff, tick as u8, 0x80],
                site,
            },
            tick,
            |row, key| {
                row.country = (key >> 64) as u32;
                row.sequence = key as u64;
            },
        )),
        TableId::PoliticsCaptureCoverage => TableRows::PoliticsCaptureCoverage(samples(
            PoliticsCaptureCoverageRow {
                country: 0,
                instance: integer,
                epoch,
                since_hour: hour - 1,
                through_hour: hour,
                streams: [
                    0,
                    PoliticsCaptureCoverageRow::PP,
                    PoliticsCaptureCoverageRow::ALL_STREAMS,
                ][tick % 3],
            },
            tick,
            |row, key| row.country = key as u32,
        )),
        _ => return None,
    })
}

#[cfg(feature = "test-support")]
pub use fixtures::sample_extended_table;

#[cfg(feature = "test-support")]
#[path = "extended_rows/fixtures.rs"]
mod fixtures;
