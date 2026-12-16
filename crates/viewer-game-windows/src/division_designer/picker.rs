use super::edit::{self, LINE, REGIMENTAL, SUPPORT, Slot};
use native_land::template_stats::Rows;
use replay_data::rows::{EquipmentAvailabilityRow, LendLeaseAgreementRow, LogisticsEquipmentRow, Recorded, SubunitDesignRow, TemplateLayout};
use std::collections::{BTreeSet, HashMap};

pub const NO_LIST: &str = "The recording holds no list of this country's own sub-units at this hour";
pub const NO_SUBUNITS: &str = "The recording holds no sub-units at this hour";
pub const NO_STOCK: &str = "Whether the country holds this equipment in its stockpile is read from its daily logistics row, which the recording does not hold for this country at this hour";
pub const UNMAPPED: &str = "The country receives lend-lease of a design the recording holds no definition of, so whether its monthly shipments name this equipment type is not known";
pub const UNDECIDED_STOCK: &str = "Whether the country holds this equipment is its convoy pool's free convoys, which the game had yet to count when the recording read the country's stockpile";
pub const NO_INCOMING: &str = "Whether the country receives this equipment through lend-lease is read from the recorded lend-lease agreements, which are not complete at this hour";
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

    pub fn fielding(&self, needs: &[u32]) -> Fielding {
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

pub fn clash(key: &str, rules: &Rules, other_key: &str, other: &Rules) -> bool {
    key.eq_ignore_ascii_case(other_key) || rules.names(other_key) || other.names(key) || rules.support_types.iter().any(|kind| other.names(kind))
}

pub trait Know {
    fn group(&self, token: u32, local: u8) -> Option<u32>;
    fn key(&self, token: u32) -> Option<String>;
    fn rules(&self, key: &str) -> Option<Rules>;
}

pub fn rules_for(listed: &[Listed], know: &dyn Know) -> Vec<Rules> {
    listed.iter().map(|unit| know.rules(&unit.key).unwrap_or_default()).collect()
}

pub fn fits_column(rules: &Rules, layout: &TemplateLayout, column: u32, know: &dyn Know) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;
    use replay_data::rows::{SubunitDesign, SubunitListing, TemplateCell, TemplateGrid};

    const OWN: u32 = 100;
    const SUPPORT_TYPE: u64 = 4;

    fn row(scope: u32, token: u32, group: u32, support: bool, ordinal: u32, unlocked: bool) -> SubunitDesignRow {
        let design = SubunitDesign { group, types: if support { SUPPORT_TYPE } else { 1 }, ..SubunitDesign::default() };
        SubunitDesignRow { scope, token, design, listing: Recorded::Value(SubunitListing { ordinal, unlocked, module_needs: Vec::new() }), cost_modifier: Recorded::NotRecorded, adjusters: Recorded::NotRecorded }
    }

    fn spelled(token: u32) -> Result<String, String> {
        Ok(match token {
            1 => "infantry",
            2 => "artillery_brigade",
            3 => "motorized",
            4 => "engineer",
            5 => "light_armor",
            6 => "recon",
            7 => "fire_support",
            9 => "hq_infantry",
            10 => "hq_signal",
            12 => "mot_recon",
            20 => "infantry_group",
            21 => "mobile",
            22 => "support",
            _ => return Err(format!("token {token} is not named")),
        }
        .to_owned())
    }

    fn designs() -> Vec<SubunitDesignRow> {
        let mut designs = vec![
            row(SubunitDesignRow::GLOBAL, 1, 20, false, 0, true),
            row(SubunitDesignRow::GLOBAL, 7, 22, true, 9, false),
            row(SubunitDesignRow::GLOBAL, 8, 0, false, 10, false),
            row(OWN, 3, 21, false, 4, true),
            row(OWN, 1, 20, false, 0, true),
            row(OWN, 4, 22, true, 2, true),
            row(OWN, 2, 20, false, 1, true),
            row(OWN, 5, 21, false, 5, false),
            row(OWN, 6, 22, true, 3, true),
            row(OWN, 9, 20, false, 6, true),
            row(OWN, 10, 22, true, 7, true),
            row(OWN, 12, 22, true, 8, true),
            row(OWN + 1, 6, 22, true, 0, true),
        ];
        designs.sort_by_key(|row| (row.scope, row.token));
        designs
    }

    fn listed(unlocked_only: bool) -> Vec<Listed> {
        let designs = designs();
        let rows = Rows { designs: &designs, variants: &[], lanes: &[], upgrades: &[], modules: &[], rosters: &[], features: &[], lexical: &[], links: &[] };
        listing(&rows, OWN, SUPPORT_TYPE, unlocked_only, spelled).unwrap()
    }

    struct Content {
        listed: Vec<Listed>,
    }

    impl Know for Content {
        fn group(&self, token: u32, _: u8) -> Option<u32> {
            self.listed.iter().find(|unit| unit.token == token).map(|unit| unit.group)
        }

        fn key(&self, token: u32) -> Option<String> {
            spelled(token).ok()
        }

        fn rules(&self, key: &str) -> Option<Rules> {
            let support = |kind: &str| vec![kind.to_owned()];
            Some(match key {
                "engineer" => Rules { regimental: false, support_types: support("engineer"), ..Rules::default() },
                "recon" => Rules { regimental: false, support_types: support("recon"), ..Rules::default() },
                "mot_recon" => Rules { regimental: false, support_types: support("recon"), ..Rules::default() },
                "fire_support" => Rules { divisional: false, battalion_groups: vec!["Infantry_Group".to_owned()], ..Rules::default() },
                "hq_infantry" | "hq_signal" => Rules { army_hq: true, non_army_hq: false, ..Rules::default() },
                _ => return None,
            })
        }
    }

    fn layout(first_column: &[u32]) -> TemplateLayout {
        let mut cells = vec![TemplateCell::default(); 25];
        for (at, &token) in first_column.iter().enumerate() {
            cells[at] = TemplateCell { token, local: 1, occupied: true };
        }
        let support = TemplateGrid { columns: 1, rows: 5, cells: vec![TemplateCell { token: 4, local: 1, occupied: true }, TemplateCell::default(), TemplateCell::default(), TemplateCell::default(), TemplateCell::default()] };
        TemplateLayout { regiments: TemplateGrid { columns: 5, rows: 5, cells }, support, regimental_support: TemplateGrid { columns: 5, rows: 1, cells: vec![TemplateCell::default(); 5] } }
    }

    fn keys(picker: &Picker, listed: &[Listed]) -> Vec<String> {
        picker
            .entries
            .iter()
            .map(|entry| match *entry {
                Entry::Remove => "remove".to_owned(),
                Entry::Group(at) => format!("group {}", listed[at].group_key),
                Entry::Unit(at) => listed[at].key.clone(),
            })
            .collect()
    }

    #[test]
    fn the_picker_lists_the_country_s_own_unlocked_sub_units_in_its_order_and_asks_for_a_group_first() {
        let listed = listed(true);
        assert_eq!(
            listed.iter().map(|unit| unit.key.as_str()).collect::<Vec<_>>(),
            ["infantry", "artillery_brigade", "engineer", "recon", "motorized", "hq_infantry", "hq_signal", "mot_recon"],
            "the country's own list in its order, locked sub-units hidden"
        );
        assert!(listed.iter().all(|unit| unit.local == 1), "every unlocked pick is the country's own clone");
        assert!(listed[2].support && !listed[0].support, "support is the support unit type");
        let know = Content { listed: listed.clone() };
        let rules = rules_for(&listed, &know);
        let empty = layout(&[]);
        let fresh = picker((LINE, 0, 0), None, &empty, &listed, &rules, false, &know);
        assert_eq!(keys(&fresh, &listed), ["group infantry_group", "group mobile"], "an undecided column offers the groups in the order the list first names them");
        let chosen = picker((LINE, 0, 0), Some(21), &empty, &listed, &rules, false, &know);
        assert_eq!(keys(&chosen, &listed), ["motorized"], "a chosen group lists its sub-units");
        let filled = layout(&[1, 2]);
        let below = picker((LINE, 0, 2), None, &filled, &listed, &rules, false, &know);
        assert_eq!(keys(&below, &listed), ["infantry", "artillery_brigade"], "a column takes its first battalion's group, without the army headquarters' battalions");
        assert_eq!(below.current, None);
        let first = picker((LINE, 0, 0), None, &filled, &listed, &rules, false, &know);
        assert_eq!(keys(&first, &listed), ["remove", "group infantry_group", "group mobile"], "a filled first battalion asks for a group again, as the game decides a first row's group from the country's list and not from the battalion there");
        let change = picker((LINE, 0, 1), None, &filled, &listed, &rules, false, &know);
        assert_eq!(keys(&change, &listed), ["remove", "infantry", "artillery_brigade"], "a filled slot can be emptied first");
        assert_eq!(change.current, Some((2, 1)));
        let support = picker((SUPPORT, 0, 0), None, &filled, &listed, &rules, false, &know);
        assert_eq!(keys(&support, &listed), ["remove", "recon", "mot_recon"], "a support slot lists the other support companies, never the one it holds or an army headquarters' own");
        let headquarters = picker((LINE, 0, 0), None, &empty, &listed, &rules, true, &know);
        assert_eq!(keys(&headquarters, &listed), ["group infantry_group"], "the first battalion asks for a group whenever the country's line sub-units span several, and an army headquarters is offered only the groups of battalions marked allow_in_army_hq");
        let hq_battalions = picker((LINE, 0, 0), Some(20), &empty, &listed, &rules, true, &know);
        assert_eq!(keys(&hq_battalions, &listed), ["hq_infantry"], "an army headquarters takes only the battalions marked allow_in_army_hq");
        let hq_support = picker((SUPPORT, 0, 1), None, &filled, &listed, &rules, true, &know);
        assert_eq!(keys(&hq_support, &listed), ["hq_signal"], "and only the support companies marked so");
        let rows = Rows { designs: &[], variants: &[], lanes: &[], upgrades: &[], modules: &[], rosters: &[], features: &[], lexical: &[], links: &[] };
        assert_eq!(listing(&rows, OWN, SUPPORT_TYPE, true, spelled), Err(NO_LIST.to_owned()), "a country whose own list was not recorded lists nothing, saying why");
        assert_eq!(listing(&rows, OWN, SUPPORT_TYPE, false, spelled), Err(NO_SUBUNITS.to_owned()));
    }

    #[test]
    fn free_choice_offers_every_sub_unit_the_slot_takes_under_the_game_s_support_rules() {
        let unlocked = listed(true);
        let listed = listed(false);
        assert_eq!(
            listed.iter().map(|unit| (unit.key.as_str(), unit.local)).collect::<Vec<_>>(),
            [("infantry", 1), ("artillery_brigade", 1), ("engineer", 1), ("recon", 1), ("motorized", 1), ("light_armor", 1), ("hq_infantry", 1), ("hq_signal", 1), ("mot_recon", 1), ("fire_support", 0)],
            "free choice keeps the country's own order, adds what it has not unlocked, then every sub-unit the mod stack defines that it holds no clone of, from the global rows; ships and planes have no group and are never offered"
        );
        assert_ne!(listed, unlocked, "the setting changes the listing, so it changes the composition");
        let know = Content { listed: listed.clone() };
        let rules = rules_for(&listed, &know);
        let chosen = picker((LINE, 0, 0), Some(21), &layout(&[]), &listed, &rules, false, &know);
        assert_eq!(keys(&chosen, &listed), ["motorized", "light_armor"], "a locked battalion is offered when the setting is off");
        let mut grids = layout(&[1, 1, 1]);
        grids.regiments.cells[5] = TemplateCell { token: 3, local: 1, occupied: true };
        grids.support.cells[0] = TemplateCell { token: 6, local: 1, occupied: true };
        let support = picker((SUPPORT, 0, 1), None, &grids, &listed, &rules, false, &know);
        assert_eq!(keys(&support, &listed), ["engineer"], "a company that shares a same_support_type with a placed one, or names it, is not offered, nor is one marked divisional = no");
        let regimental = picker((REGIMENTAL, 0, 0), None, &grids, &listed, &rules, false, &know);
        assert_eq!(keys(&regimental, &listed), ["fire_support"], "regimental support lists the companies marked regimental whose allowed_battalion_groups the column holds");
        let mobile = picker((REGIMENTAL, 1, 0), None, &grids, &listed, &rules, false, &know);
        assert!(mobile.entries.is_empty(), "a column of another group takes none of them");
        grids.regimental_support.cells[0] = TemplateCell { token: 7, local: 0, occupied: true };
        let replace = picker((REGIMENTAL, 0, 0), None, &grids, &listed, &rules, false, &know);
        assert_eq!(keys(&replace, &listed), ["remove"], "the company a slot holds is not offered again");
        let at = |key: &str| listed.iter().position(|unit| unit.key == key).unwrap();
        assert_eq!(exclusive(&listed, &rules, at("mot_recon")), [at("recon")], "a company's hover names the companies it excludes");
        assert!(exclusive(&listed, &rules, at("engineer")).is_empty());
        assert!(clash("helicopter_brigade", &Rules { support_types: vec!["recon".to_owned()], ..Rules::default() }, "recon", &Rules::default()), "a company that names another excludes it");
        assert!(!fits_column(&rules[at("fire_support")], &grids, 2, &know), "an empty column holds no allowed battalion group");
    }

    const OLDER: &str = "EquipmentAvailability is not in this recording";

    fn logistics(country: u32, token: u32, available: Recorded<Option<i64>>) -> LogisticsEquipmentRow {
        LogisticsEquipmentRow { country, archetype: 0, token, balance_raw: 0, stock_raw: 0, available_raw: available }
    }

    #[test]
    fn a_sub_unit_is_listed_only_when_the_country_can_field_every_equipment_type_it_needs() {
        use replay_data::rows::{AvailableEquipmentVariantRow, MarketEquipment, MarketPool, SharedMarketPool, VariantDefinitionRow};
        let variants = [VariantDefinitionRow { id: 70, archetype_token: 30, ..Default::default() }, VariantDefinitionRow { id: 71, archetype_token: 31, ..Default::default() }];
        let rosters = [AvailableEquipmentVariantRow { country: OWN, roster_kind: 0, ordinal: 0, variant: 70 }, AvailableEquipmentVariantRow { country: OWN, roster_kind: 2, ordinal: 0, variant: 71 }];
        let rows = Rows { designs: &[], variants: &variants, lanes: &[], upgrades: &[], modules: &[], rosters: &rosters, features: &[], lexical: &[], links: &[] };
        let stock = [logistics(OWN, 32, Recorded::Value(Some(500_000))), logistics(OWN, 33, Recorded::Value(Some(0))), logistics(OWN, 34, Recorded::Value(None))];
        let supply = Supply::of(&rows, OWN, Err(OLDER.to_owned()), Ok(&stock[..]), Ok(&[][..]));
        assert_eq!(supply.fielding(&[30]), Fielding::Fielded, "a type the country has a researched design of is fielded");
        assert_eq!(supply.fielding(&[31]), Fielding::Unknown(NO_STOCK.to_owned()), "only the country's own available designs count, not its best-variant candidates");
        assert_eq!(supply.fielding(&[30, 32]), Fielding::Fielded, "a type held in the stockpile is fielded");
        assert_eq!(supply.fielding(&[30, 33]), Fielding::Lacking, "a type with no design, no stock and no lend-lease leaves the sub-unit out");
        assert_eq!(supply.fielding(&[34, 33]), Fielding::Lacking, "one type the country lacks is enough, whatever the others");
        assert_eq!(supply.fielding(&[34]), Fielding::Unknown(NO_STOCK.to_owned()), "a stock the recording did not read is not guessed");
        assert_eq!(supply.fielding(&[]), Fielding::Fielded, "a sub-unit that needs no equipment is always fielded");
        let shipped = |receiver: u32, variant: u64| {
            let pool = |variant: Option<u64>| SharedMarketPool::from(MarketPool { allow_zero: false, items: variant.map(|variant| MarketEquipment { variant, amount_raw: 100_000 }).into_iter().collect() });
            LendLeaseAgreementRow { receiver, monthly: pool(Some(variant)), percentage: pool(None), once: pool(None), ..Default::default() }
        };
        let lent = [VariantDefinitionRow { id: 72, archetype_token: 33, ..Default::default() }, VariantDefinitionRow { id: 73, archetype_token: 35, ..Default::default() }];
        let shipping = Rows { variants: &lent, ..rows };
        let agreements = [shipped(OWN, 72), shipped(OWN + 1, 73)];
        let receiving = Supply::of(&shipping, OWN, Err(OLDER.to_owned()), Ok(&stock[..]), Ok(&agreements[..]));
        assert_eq!(receiving.fielding(&[33]), Fielding::Fielded, "a type the country's incoming lend-lease ships each month is fielded, as the game matches a shipped design's archetype");
        assert_eq!(receiving.fielding(&[35]), Fielding::Unknown(NO_STOCK.to_owned()), "lend-lease shipped to another country fields nothing here");
        let mut once = shipped(OWN, 72);
        std::mem::swap(&mut once.monthly, &mut once.once);
        let one_shipment = Supply::of(&shipping, OWN, Err(OLDER.to_owned()), Ok(&stock[..]), Ok(std::slice::from_ref(&once)));
        assert_eq!(one_shipment.fielding(&[33]), Fielding::Lacking, "the game tests only the monthly terms, so a one-time shipment fields nothing");
        let unknown = Supply::of(&shipping, OWN, Err(OLDER.to_owned()), Ok(&stock[..]), Ok(&[shipped(OWN, 99)][..]));
        assert_eq!(unknown.fielding(&[33]), Fielding::Unknown(UNMAPPED.to_owned()), "a shipped design the recording does not define is not guessed");
        let held = |country, archetype, token, state| EquipmentAvailabilityRow { country, archetype, token, state };
        let every = [
            held(OWN - 1, 0, 32, EquipmentAvailabilityRow::AVAILABLE),
            held(OWN, 2, 32, EquipmentAvailabilityRow::AVAILABLE),
            held(OWN, 4, 34, EquipmentAvailabilityRow::UNDECIDED),
            held(OWN + 1, 3, 33, EquipmentAvailabilityRow::AVAILABLE),
        ];
        let recorded = Supply::of(&rows, OWN, Ok(&every[..]), Err("an AI country has no logistics row".to_owned()), Ok(&[][..]));
        assert_eq!(recorded.fielding(&[30, 32]), Fielding::Fielded, "every country's own available stockpile decides, an AI country's included");
        assert_eq!(recorded.fielding(&[33]), Fielding::Lacking, "another country's stock is not this country's");
        assert_eq!(recorded.fielding(&[31]), Fielding::Lacking, "a type without a row has nothing available, where an older recording could not decide");
        assert_eq!(recorded.fielding(&[34]), Fielding::Unknown(UNDECIDED_STOCK.to_owned()), "free convoys the game had not counted are not guessed");
        let mut listed = listed(true);
        for unit in &mut listed {
            unit.needs = if unit.key == "artillery_brigade" { vec![33] } else { vec![30] };
        }
        field(&mut listed, Some(&supply));
        let know = Content { listed: listed.clone() };
        let rules = rules_for(&listed, &know);
        let below = picker((LINE, 0, 2), None, &layout(&[1, 1]), &listed, &rules, false, &know);
        assert_eq!(keys(&below, &listed), ["infantry"], "a battalion whose equipment the country cannot field is left out of the list");
        field(&mut listed, None);
        let free = picker((LINE, 0, 2), None, &layout(&[1, 1]), &listed, &rules, false, &know);
        assert_eq!(keys(&free, &listed), ["infantry", "artillery_brigade"], "with the designer limit off the equipment filter does not apply, like the other unlock limits");
    }
}
