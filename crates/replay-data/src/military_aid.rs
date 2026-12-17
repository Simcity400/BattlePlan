use crate::rows::{DivisionRow, SentVolunteerRow};

pub fn owner(division: &DivisionRow) -> u32 {
    if division.expeditionary_owner as i32 > 0 {
        division.expeditionary_owner
    } else {
        division.roster_owner
    }
}

pub fn volunteer_host(division: &DivisionRow) -> u32 {
    division.logical_owner
}

pub fn volunteer_list<'a>(
    lists: impl IntoIterator<Item = &'a [SentVolunteerRow]>,
) -> Result<&'a [SentVolunteerRow], String> {
    volunteer_list_by(lists, |row| row.ordinal)
}

pub fn volunteer_list_by<'a, T>(
    lists: impl IntoIterator<Item = &'a [T]>,
    ordinal: impl Fn(&T) -> u32,
) -> Result<&'a [T], String> {
    let mut lists = lists.into_iter().filter(|list| !list.is_empty());
    let list = lists.next().unwrap_or_default();
    if lists.next().is_some() {
        return Err("sent volunteers holds two lists for the sender".into());
    }
    if list
        .iter()
        .enumerate()
        .any(|(at, row)| ordinal(row) as usize != at)
    {
        return Err("sent volunteers ordinals are not contiguous".into());
    }
    Ok(list)
}

pub fn live_division(divisions: &[DivisionRow], reference: u64) -> Option<&DivisionRow> {
    if reference == 0 {
        return None;
    }
    divisions
        .binary_search_by_key(&reference, |row| row.id)
        .ok()
        .map(|at| &divisions[at])
}

pub fn listed_manpower(
    references: impl IntoIterator<Item = u64>,
    divisions: &[DivisionRow],
    ordinary: impl FnMut(&DivisionRow) -> Option<bool>,
    contribution: impl FnMut(u64) -> Option<i32>,
) -> Option<i32> {
    listed_manpower_with(
        references,
        |reference| live_division(divisions, reference),
        ordinary,
        contribution,
    )
}

pub fn listed_manpower_with<D>(
    references: impl IntoIterator<Item = u64>,
    mut live: impl FnMut(u64) -> Option<D>,
    mut ordinary: impl FnMut(D) -> Option<bool>,
    mut contribution: impl FnMut(u64) -> Option<i32>,
) -> Option<i32> {
    let mut total = 0_i32;
    for reference in references {
        if reference != 0
            && let Some(division) = live(reference)
            && ordinary(division)?
        {
            total = total.wrapping_add(contribution(reference)?);
        }
    }
    Some(total)
}
