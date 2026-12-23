use super::edit::{self, LINE, REGIMENTAL, SUPPORT, Slot};
use native_land::template_stats::Rows;
use replay_data::rows::{EquipmentAvailabilityRow, LendLeaseAgreementRow, LogisticsEquipmentRow, Recorded, SubunitDesignRow, TemplateLayout};
use std::collections::{BTreeSet, HashMap};

pub(crate) const NO_LIST: &str = "The recording holds no list of this country's own sub-units at this hour";
pub(crate) const NO_SUBUNITS: &str = "The recording holds no sub-units at this hour";
pub const NO_STOCK: &str = "Whether the country holds this equipment in its stockpile is read from its daily logistics row, which the recording does not hold for this country at this hour";
pub const UNMAPPED: &str = "The country receives lend-lease of a design the recording holds no definition of, so whether its monthly shipments name this equipment type is not known";
pub(crate) const UNDECIDED_STOCK: &str = "Whether the country holds this equipment is its convoy pool's free convoys, which the game had yet to count when the recording read the country's stockpile";
pub(crate) const NO_INCOMING: &str = "Whether the country receives this equipment through lend-lease is read from the recorded lend-lease agreements, which are not complete at this hour";
const AVAILABLE_ROSTER: u8 = 0;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Fielding {
    Fielded,
    Lacking,
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Listed {
    pub token: u32,
    pub local: u8,
    pub key: String,
    pub group: u32,
    pub group_key: String,
    pub support: bool,
    pub needs: Vec<u32>,
    pub fielding: Fielding,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Incoming {
    pub archetypes: BTreeSet<u32>,
    pub unmapped: bool,
}

pub struct Supply<'a> {
    pub country: u32,
    pub available: BTreeSet<u32>,
    pub every: Option<HashMap<u32, u8>>,
    pub stock: Result<&'a [LogisticsEquipmentRow], String>,
    pub incoming: Result<Incoming, String>,
}

impl<'a> Supply<'a> {
    pub fn of(
        rows: &Rows<'_>,
        country: u32,
        every: Result<&[EquipmentAvailabilityRow], String>,
        stock: Result<&'a [LogisticsEquipmentRow], String>,
        agreements: Result<&[LendLeaseAgreementRow], String>,
    ) -> Self {
        let archetypes: HashMap<u64, u32> = rows.variants.iter().map(|variant| (variant.id, variant.archetype_token)).collect();
        let available = rows.rosters.iter().filter(|row| row.country == country && row.roster_kind == AVAILABLE_ROSTER).filter_map(|row| archetypes.get(&row.variant).copied()).collect();
        let incoming = agreements.map(|agreements| {
            let mut incoming = Incoming::default();
            for item in agreements.iter().filter(|agreement| agreement.receiver == country).flat_map(|agreement| &agreement.monthly.items) {
                match archetypes.get(&item.variant) {
                    Some(&archetype) => {
                        incoming.archetypes.insert(archetype);
                    }
                    None => incoming.unmapped = true,
                }
            }
            incoming
        });
        let every = every.ok().map(|rows| rows.iter().filter(|row| row.country == country).map(|row| (row.token, row.state)).collect());
        Self { country, available, every, stock, incoming }
    }

    fn stocked(&self, archetype: u32) -> Result<bool, String> {
        if let Some(states) = &self.every {
            return match states.get(&archetype).copied() {
                Some(EquipmentAvailabilityRow::UNDECIDED) => Err(UNDECIDED_STOCK.to_owned()),
                state => Ok(state == Some(EquipmentAvailabilityRow::AVAILABLE)),
            };
        }
        match &self.stock {
            Ok(rows) => match rows.iter().find(|row| row.country == self.country && row.token == archetype).map(|row| &row.available_raw) {
                Some(Recorded::Value(Some(available))) => Ok(*available > 0),
                _ => Err(NO_STOCK.to_owned()),
            },
            Err(why) => Err(format!("{NO_STOCK}: {why}")),
        }
    }

    fn fields(&self, archetype: u32) -> Result<bool, String> {
        if self.available.contains(&archetype) {
            return Ok(true);
        }
        let stock = self.stocked(archetype);
        let incoming = match &self.incoming {
            Ok(incoming) if incoming.archetypes.contains(&archetype) => Ok(true),
            Ok(Incoming { unmapped: true, .. }) => Err(UNMAPPED.to_owned()),
            Ok(_) => Ok(false),
            Err(why) => Err(format!("{NO_INCOMING}: {why}")),
        };
        match (stock, incoming) {
            (Ok(true), _) | (_, Ok(true)) => Ok(true),
            (Ok(false), Ok(false)) => Ok(false),
            (Err(why), _) | (_, Err(why)) => Err(why),
        }
    }

    pub(crate) fn fielding(&self, needs: &[u32]) -> Fielding {
        let mut unknown = None;
        for &need in needs {
            match self.fields(need) {
                Ok(true) => {}
                Ok(false) => return Fielding::Lacking,
                Err(why) => unknown = unknown.or(Some(why)),
            }
        }
        unknown.map_or(Fielding::Fielded, Fielding::Unknown)
    }
}

pub fn field(listed: &mut [Listed], supply: Option<&Supply<'_>>) {
    for unit in listed {
        unit.fielding = supply.map_or(Fielding::Fielded, |supply| supply.fielding(&unit.needs));
    }
}

pub fn listing(rows: &Rows<'_>, scope: u32, support_category: u64, unlocked_only: bool, spell: impl Fn(u32) -> Result<String, String>) -> Result<Vec<Listed>, String> {
    let ordinal = |row: &SubunitDesignRow| match &row.listing {
        Recorded::Value(listing) => Some((listing.ordinal, listing.unlocked)),
        _ => None,
    };
    let mut own: Vec<(&SubunitDesignRow, u32, bool)> = rows
        .designs
        .iter()
        .filter(|row| row.scope == scope && scope != SubunitDesignRow::GLOBAL)
        .filter_map(|row| ordinal(row).map(|(ordinal, unlocked)| (row, ordinal, unlocked)))
        .collect();
    if unlocked_only && own.is_empty() {
        return Err(NO_LIST.to_owned());
    }
    own.sort_by_key(|&(row, ordinal, _)| (ordinal, row.token));
    let mut chosen: Vec<(&SubunitDesignRow, u8)> = own.iter().filter(|&&(_, _, unlocked)| unlocked || !unlocked_only).map(|&(row, _, _)| (row, 1)).collect();
    if !unlocked_only {
        let mut held: Vec<u32> = own.iter().map(|&(row, _, _)| row.token).collect();
        held.sort_unstable();
        let mut global: Vec<(&SubunitDesignRow, u32)> = rows
            .designs
            .iter()
            .filter(|row| row.scope == SubunitDesignRow::GLOBAL && row.design.group != 0 && held.binary_search(&row.token).is_err())
            .map(|row| (row, ordinal(row).map_or(u32::MAX, |(ordinal, _)| ordinal)))
            .collect();
        global.sort_by_key(|&(row, ordinal)| (ordinal, row.token));
        chosen.extend(global.into_iter().map(|(row, _)| (row, 0)));
        if chosen.is_empty() {
            return Err(NO_SUBUNITS.to_owned());
        }
    }
    chosen
        .into_iter()
        .map(|(row, local)| {
            Ok(Listed {
                token: row.token,
                local,
                key: spell(row.token)?,
                group: row.design.group,
                group_key: if row.design.group == 0 { String::new() } else { spell(row.design.group)? },
                support: row.design.types & support_category != 0,
                needs: row.design.requirements.iter().map(|need| need.archetype_token).collect(),
                fielding: Fielding::Fielded,
            })
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Rules {
    pub army_hq: bool,
    pub non_army_hq: bool,
    pub divisional: bool,
    pub regimental: bool,
    pub battalion_groups: Vec<String>,
    pub support_types: Vec<String>,
}

impl Default for Rules {
    fn default() -> Self {
        Self { army_hq: false, non_army_hq: true, divisional: true, regimental: true, battalion_groups: Vec::new(), support_types: Vec::new() }
    }
}

impl Rules {
    pub fn takes(&self, hq: bool) -> bool {
        if hq { self.army_hq } else { self.non_army_hq }
    }

    fn names(&self, key: &str) -> bool {
        self.support_types.iter().any(|kind| kind.eq_ignore_ascii_case(key))
    }
}

pub(crate) fn clash(key: &str, rules: &Rules, other_key: &str, other: &Rules) -> bool {
    key.eq_ignore_ascii_case(other_key) || rules.names(other_key) || other.names(key) || rules.support_types.iter().any(|kind| other.names(kind))
}

pub trait Know {
    fn group(&self, token: u32, local: u8) -> Option<u32>;
    fn key(&self, token: u32) -> Option<String>;
    fn rules(&self, key: &str) -> Option<Rules>;
}

pub(crate) fn rules_for(listed: &[Listed], know: &dyn Know) -> Vec<Rules> {
    listed.iter().map(|unit| know.rules(&unit.key).unwrap_or_default()).collect()
}

pub(crate) fn fits_column(rules: &Rules, layout: &TemplateLayout, column: u32, know: &dyn Know) -> bool {
    rules.battalion_groups.is_empty()
        || (0..layout.regiments.rows).filter_map(|row| edit::cell(&layout.regiments, column, row)).any(|cell| {
            know.group(cell.token, cell.local).and_then(|group| know.key(group)).is_some_and(|group| rules.battalion_groups.iter().any(|allowed| allowed.eq_ignore_ascii_case(&group)))
        })
}

pub fn exclusive(listed: &[Listed], rules: &[Rules], at: usize) -> Vec<usize> {
    let (Some(unit), Some(own)) = (listed.get(at), rules.get(at)) else { return Vec::new() };
    listed
        .iter()
        .zip(rules)
        .enumerate()
        .filter(|&(other, (candidate, theirs))| other != at && candidate.support && clash(&unit.key, own, &candidate.key, theirs))
        .map(|(other, _)| other)
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Entry {
    Remove,
    Group(usize),
    Unit(usize),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Picker {
    pub slot: Slot,
    pub current: Option<(u32, u8)>,
    pub entries: Vec<Entry>,
}

pub fn picker(slot: Slot, group: Option<u32>, layout: &TemplateLayout, listed: &[Listed], rules: &[Rules], hq: bool, know: &dyn Know) -> Picker {
    let (kind, column, row) = (slot.0, u32::from(slot.1), u32::from(slot.2));
    let grid = edit::grid(layout, kind);
    let cell = |column: u32, row: u32| grid.and_then(|grid| edit::cell(grid, column, row)).map(|cell| (cell.token, cell.local));
    let current = cell(column, row);
    let mut entries = Vec::new();
    if current.is_some() {
        entries.push(Entry::Remove);
    }
    let takes = |at: usize| rules.get(at).is_some_and(|own| own.takes(hq)) && listed.get(at).is_some_and(|unit| unit.fielding != Fielding::Lacking);
    let takes = &takes;
    match kind {
        LINE => {
            let offered = || listed.iter().enumerate().filter(move |&(at, unit)| !unit.support && unit.group != 0 && takes(at));
            let decided = group.or_else(|| if row > 0 { cell(column, 0).and_then(|(token, local)| know.group(token, local)) } else { only_group(listed, false) });
            match decided {
                Some(group) => entries.extend(offered().filter(|(_, unit)| unit.group == group).map(|(at, _)| Entry::Unit(at))),
                None => {
                    let mut groups: Vec<(u32, usize)> = Vec::new();
                    for (at, unit) in offered() {
                        if !groups.iter().any(|&(group, _)| group == unit.group) {
                            groups.push((unit.group, at));
                        }
                    }
                    entries.extend(groups.into_iter().map(|(_, at)| Entry::Group(at)));
                }
            }
        }
        SUPPORT | REGIMENTAL => {
            let Some(grid) = grid else { return Picker { slot, current, entries } };
            let decided = if row > 0 { cell(column, 0).and_then(|(token, local)| know.group(token, local)) } else { only_group(listed, true) };
            let Some(decided) = decided else { return Picker { slot, current, entries } };
            let placed: Vec<(String, Rules)> = (0..grid.columns)
                .flat_map(|across| (0..grid.rows).map(move |down| (across, down)))
                .filter(|&(across, down)| kind == SUPPORT || (across == column && down != row))
                .filter_map(|(across, down)| edit::cell(grid, across, down))
                .filter(|cell| kind != SUPPORT || current.is_none_or(|(token, _)| token != cell.token))
                .filter_map(|cell| know.key(cell.token))
                .map(|key| {
                    let theirs = know.rules(&key).unwrap_or_default();
                    (key, theirs)
                })
                .collect();
            for (at, (unit, own)) in listed.iter().zip(rules).enumerate() {
                let slot_takes = if kind == SUPPORT { own.divisional } else { own.regimental && fits_column(own, layout, column, know) };
                if unit.support
                    && unit.group == decided
                    && own.takes(hq)
                    && unit.fielding != Fielding::Lacking
                    && slot_takes
                    && current.is_none_or(|(token, _)| token != unit.token)
                    && !placed.iter().any(|(key, theirs)| clash(&unit.key, own, key, theirs))
                {
                    entries.push(Entry::Unit(at));
                }
            }
        }
        _ => {}
    }
    Picker { slot, current, entries }
}

fn only_group(listed: &[Listed], support: bool) -> Option<u32> {
    let mut groups = listed.iter().filter(|unit| unit.support == support && unit.group != 0).map(|unit| unit.group);
    let first = groups.next()?;
    groups.all(|group| group == first).then_some(first)
}
