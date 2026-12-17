use std::collections::HashMap;
use viewer_runtime::unit_handle::Unit;
use viewer_layers_forces::units::PickDivision;

pub(crate) const UNSETTLED: &str =
    "unit model pick: a division behind the model has no recorded stack kind, transfer, route hop or roster owner this hour";
pub(crate) const VIEWER_UNKNOWN: &str =
    "unit model pick: the viewing country, whose own unit list the game's picker walks, is not known this hour";
pub(crate) const ORDER_NOT_RECORDED: &str =
    "unit model pick: the models the pointer meets stand for more than one outcome, and the game takes the first in the viewing country's unit list, whose order this recording does not hold";
pub(crate) const ORDER_REFUSED: &str =
    "unit model pick: the models the pointer meets stand for more than one outcome, and the game takes the first in the viewing country's unit list, whose order was refused when read";
pub(crate) const ORDER_LOADING: &str =
    "unit model pick: the models the pointer meets stand for more than one outcome, and the game takes the first in the viewing country's unit list, whose order is loading";
pub(crate) const CLIENT_UNKNOWN: &str =
    "unit model pick: the models the pointer meets stand for more than one outcome, and the game takes the first in the viewing country's unit list, whose order is held for the recording client's country, which this hour does not name";
pub(crate) const OTHER_VIEWPOINT: &str =
    "unit model pick: the models the pointer meets stand for more than one outcome, and the game takes the first in the viewing country's unit list, whose order is held only for the recording client's country, and the map is viewed as another";
pub(crate) const TASK_FORCE_START: &str =
    "unit model pick: the models the pointer meets stand for more than one outcome, and the click's walk starts just after the one selected task force, whose place in the unit list recordings skip";
pub(crate) const PROVINCE_ORDER: &str =
    "unit model pick: the models the pointer meets in its province stand for more than one outcome, and the game takes the first in the province's unit order, which recordings do not hold";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnitOrder<'a> {
    Recorded(&'a [u64]),
    NotRecorded(&'static str),
}

pub(crate) fn order_for<'a>(list: Result<&'a [u64], &'static str>, client: Option<u32>, ours: Option<u32>) -> UnitOrder<'a> {
    match (list, client) {
        (Err(why), _) => UnitOrder::NotRecorded(why),
        (Ok(_), None) => UnitOrder::NotRecorded(CLIENT_UNKNOWN),
        (Ok(list), Some(client)) if Some(client) == ours => UnitOrder::Recorded(list),
        (Ok(_), Some(_)) => UnitOrder::NotRecorded(OTHER_VIEWPOINT),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Walk {
    pub candidates: Vec<PickDivision>,
    pub unordered: &'static str,
}

pub(crate) fn walk(met: Vec<PickDivision>, order: UnitOrder<'_>, ours: Option<u32>, after: Option<Unit>) -> Result<Walk, &'static str> {
    if met.is_empty() {
        return Ok(Walk { candidates: met, unordered: ORDER_NOT_RECORDED });
    }
    match order {
        UnitOrder::Recorded(list) => {
            let mut listed: Vec<(usize, PickDivision)> = met
                .into_iter()
                .filter_map(|division| Some((list.iter().position(|&handle| handle == division.id)?, division)))
                .collect();
            let start = match after {
                None => 0,
                Some(Unit::Division(handle) | Unit::RailwayGun(handle)) => list.iter().position(|&listed| listed == handle).map_or(0, |at| at + 1),
                Some(Unit::TaskForce(_)) => {
                    return Ok(Walk { candidates: listed.into_iter().map(|(_, division)| division).collect(), unordered: TASK_FORCE_START });
                }
            };
            let count = list.len();
            listed.sort_unstable_by_key(|&(at, _)| (at + count - start) % count);
            Ok(Walk { candidates: listed.into_iter().take(1).map(|(_, division)| division).collect(), unordered: ORDER_NOT_RECORDED })
        }
        UnitOrder::NotRecorded(why) => {
            let ours = ours.ok_or(VIEWER_UNKNOWN)?;
            let mut listed = Vec::new();
            for division in met {
                if division.roster.ok_or(UNSETTLED)? == ours {
                    listed.push(division);
                }
            }
            if let Some(Unit::Division(selected) | Unit::RailwayGun(selected)) = after
                && listed.len() > 1
            {
                listed.retain(|division| division.id != selected);
            }
            Ok(Walk { candidates: listed, unordered: why })
        }
    }
}

pub(crate) fn behind(
    met: &[(u32, u32)],
    divisions: &HashMap<u32, Vec<PickDivision>>,
    fallback: bool,
) -> Result<Vec<PickDivision>, &'static str> {
    let mut found: Vec<PickDivision> = Vec::new();
    for &(province, order) in met {
        if province <= u32::from(!fallback) {
            continue;
        }
        for division in divisions.get(&province).into_iter().flatten() {
            let kind = division.kind.ok_or(UNSETTLED)?;
            let unrouted = if fallback { false } else { division.unrouted.ok_or(UNSETTLED)? };
            if kind == order && !unrouted && !found.iter().any(|held| held.id == division.id) {
                found.push(*division);
            }
        }
    }
    Ok(found)
}

pub(crate) fn location(
    candidates: &[PickDivision],
    divisions: &HashMap<u32, Vec<PickDivision>>,
    unordered: &'static str,
) -> Result<u32, &'static str> {
    let mut provinces = candidates.iter().filter_map(|candidate| province_of(candidate.id, divisions));
    let first = provinces.next().ok_or(unordered)?;
    provinces.all(|province| province == first).then_some(first).ok_or(unordered)
}

fn province_of(id: u64, divisions: &HashMap<u32, Vec<PickDivision>>) -> Option<u32> {
    divisions.iter().find(|(_, list)| list.iter().any(|division| division.id == id)).map(|(&province, _)| province)
}

pub(crate) fn roster_owner(candidates: &[PickDivision]) -> Option<u32> {
    let first = candidates.first()?.roster?;
    candidates.iter().all(|candidate| candidate.roster == Some(first)).then_some(first)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Click {
    pub province: u32,
    pub picked: u64,
    pub selected: bool,
    pub ours: bool,
    pub mates: Vec<u64>,
}

pub(crate) fn click(
    candidates: &[PickDivision],
    divisions: &HashMap<u32, Vec<PickDivision>>,
    ours: Option<u32>,
    selected: &dyn Fn(u64) -> bool,
    unordered: &'static str,
) -> Result<Click, &'static str> {
    let first = candidates.first().ok_or(unordered)?;
    let province = location(candidates, divisions, unordered)?;
    let hop = first.hop.ok_or(UNSETTLED)?;
    for candidate in candidates {
        if candidate.hop.ok_or(UNSETTLED)? != hop || candidate.owner != first.owner {
            return Err(unordered);
        }
    }
    let picked_selected = selected(first.id);
    if candidates.iter().any(|candidate| selected(candidate.id) != picked_selected)
        || (picked_selected && candidates.len() > 1)
    {
        return Err(unordered);
    }
    let ours_of = |division: &PickDivision| division.roster.map(|roster| Some(roster) == ours);
    let picked_ours = ours_of(first).ok_or(UNSETTLED)?;
    if candidates.iter().any(|candidate| ours_of(candidate) != Some(picked_ours)) {
        return Err(unordered);
    }
    let mut mates = Vec::new();
    for division in divisions.get(&province).into_iter().flatten() {
        if division.owner != first.owner {
            continue;
        }
        if division.hop.ok_or(UNSETTLED)? == hop && ours_of(division).ok_or(UNSETTLED)? {
            mates.push(division.id);
        }
    }
    Ok(Click { province, picked: first.id, selected: picked_selected, ours: picked_ours, mates })
}
