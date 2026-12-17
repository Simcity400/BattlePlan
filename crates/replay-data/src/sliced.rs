
use crate::rows::{
    AirCountryRelationRow, AirNavalPatrolHistoryRow, AvailableAdvisorRow, CombatLogEquipmentRow,
    CompletedFocusRow, CountryBuildingResourceRow, CountryMarketRow, CountryStabilityInputRow,
    CountryStabilityLineRow, FocusRow, LendLeaseAgreementRow, MarketContractTermsRow,
    NavalMissionCommanderRow, NavalMissionCountryRow, ProjectHistoryRow, ProjectRow,
    RaidAirSiteRow, RelationOpinionRow, RelationTupleRow, ResearchAppliedBonusRow,
    ResearchInputRow, ResearchModifierRow, ResearchTechnologyRow, SliceReadRow, StateCoreRow,
    StateDynamicModifierRow, StateResourceInputRow, StateResourceRow, SupplyNodeRow, TableId,
    TableRows, TradeRouteRow, TrainInventoryRow,
};
use crate::{codec::invalid_static as invalid, rows::RowCodec};
use engine_allocation as allocation;
use std::io;

#[macro_use]
mod update;
pub use update::{SliceUpdate, takes_keyed_updates};

pub trait SlicedRow: RowCodec {
    fn owner(&self) -> u32;
}

macro_rules! sliced_by {
    ($owner:ident: $($row:ty),+) => {$(
        impl SlicedRow for $row {
            fn owner(&self) -> u32 { self.$owner }
        }
    )+};
}
sliced_by!(
    country: CountryMarketRow, MarketContractTermsRow, LendLeaseAgreementRow, ResearchInputRow,
    ResearchAppliedBonusRow,
    ResearchModifierRow,
    ResearchTechnologyRow,
    CountryBuildingResourceRow,
    CountryStabilityInputRow,
    CountryStabilityLineRow,
    CombatLogEquipmentRow,
    NavalMissionCountryRow,
    NavalMissionCommanderRow,
    SupplyNodeRow,
    TradeRouteRow,
    TrainInventoryRow,
    AvailableAdvisorRow,
    FocusRow,
    CompletedFocusRow
);
sliced_by!(owner: ProjectRow, ProjectHistoryRow);
sliced_by!(
    canonical_slot: RaidAirSiteRow
);
sliced_by!(country: AirCountryRelationRow, AirNavalPatrolHistoryRow);
sliced_by!(state: StateResourceInputRow, StateResourceRow, StateDynamicModifierRow, StateCoreRow);

macro_rules! sliced_by_owner_country {
    ($($row:ty),+) => {$(
        impl SlicedRow for $row {
            fn owner(&self) -> u32 { self.owner_country }
        }
    )+};
}
sliced_by_owner_country!(RelationOpinionRow, RelationTupleRow);

pub fn merge_slice(
    previous: &TableRows,
    fresh: TableRows,
    read: impl Fn(u32) -> bool,
    live: impl Fn(u32) -> bool,
) -> io::Result<TableRows> {
    if let (TableRows::TechnologyDefinitions(old), TableRows::TechnologyDefinitions(new)) =
        (previous, &fresh)
    {
        if new.windows(2).any(|pair| pair[0].key() >= pair[1].key()) {
            return Err(invalid("keyed sliced read is not in key order"));
        }
        let mut rows = allocation::vec(allocation::add(old.len(), new.len())?)?;
        let mut old = old.iter().peekable();
        let mut new = new.iter().peekable();
        loop {
            match (old.peek(), new.peek()) {
                (Some(a), Some(b)) if a.key() < b.key() => {
                    rows.push(RowCodec::try_clone(old.next().unwrap())?)
                }
                (Some(a), Some(b)) if a.key() == b.key() => {
                    old.next();
                    rows.push(RowCodec::try_clone(new.next().unwrap())?);
                }
                (_, Some(_)) => rows.push(RowCodec::try_clone(new.next().unwrap())?),
                (Some(_), None) => rows.push(RowCodec::try_clone(old.next().unwrap())?),
                (None, None) => return Ok(TableRows::TechnologyDefinitions(rows)),
            }
        }
    }
    fn merge<R: SlicedRow>(
        old: &[R],
        new: Vec<R>,
        key: impl Fn(&R) -> u128,
        read: impl Fn(u32) -> bool,
        live: impl Fn(u32) -> bool,
    ) -> io::Result<Vec<R>> {
        if new.iter().any(|row| !read(row.owner()))
            || new.windows(2).any(|pair| key(&pair[0]) >= key(&pair[1]))
        {
            return Err(invalid(
                "sliced read holds an unread owner's row or is not in key order",
            ));
        }
        let mut rows = allocation::vec(allocation::add(old.len(), new.len())?)?;
        let mut old = old
            .iter()
            .filter(|row| !read(row.owner()) && live(row.owner()))
            .peekable();
        let mut new = new.into_iter().peekable();
        loop {
            match (old.peek(), new.peek()) {
                (Some(a), Some(b)) if key(a) < key(b) => {
                    rows.push(RowCodec::try_clone(old.next().unwrap())?)
                }
                (Some(a), Some(b)) if key(a) == key(b) => {
                    return Err(invalid("sliced read repeats a kept row's key"));
                }
                (_, Some(_)) => rows.push(new.next().unwrap()),
                (Some(_), None) => rows.push(RowCodec::try_clone(old.next().unwrap())?),
                (None, None) => return Ok(rows),
            }
        }
    }
    sliced_pair!(
        previous,
        fresh,
        |old, new, wrap| Ok(wrap(merge(old, new, |row| row.key(), &read, &live)?)),
        Err(invalid("cannot merge different sliced table types"))
    )
}

pub fn read_hour(reads: &[SliceReadRow], table: TableId, owner: u32) -> Option<i32> {
    let key = (table.index() as u32, owner);
    reads
        .binary_search_by_key(&key, |row| (row.table, row.owner))
        .ok()
        .map(|index| reads[index].sample_hour)
}

pub fn is_keyed(table: TableId) -> bool {
    table == TableId::TechnologyDefinitions
}

pub fn replaces_whole(fresh: &TableRows) -> bool {
    matches!(fresh, TableRows::TechnologyDefinitions(rows) if !rows.is_empty())
}

pub fn owners(rows: &TableRows) -> Vec<u32> {
    try_owners(rows).expect("sliced owner allocation failed")
}

pub fn try_owners(rows: &TableRows) -> io::Result<Vec<u32>> {
    fn collect<R: SlicedRow>(rows: &[R]) -> io::Result<Vec<u32>> {
        let mut owners = allocation::vec(rows.len())?;
        owners.extend(rows.iter().map(SlicedRow::owner));
        owners.dedup();
        Ok(owners)
    }
    sliced_pair!(
        rows,
        rows,
        |held, _same, _wrap| collect(held),
        Ok(Vec::new())
    )
}
