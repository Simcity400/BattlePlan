use super::edit::{self, LINE, REGIMENTAL, SUPPORT, Slot};
use native_land::template_stats::Rows;
use replay_data::rows::{Recorded, SubunitDesignRow, TemplateLayout};

pub const NO_LIST: &str = "The recording holds no list of this country's own sub-units at this hour";
pub const NO_SUBUNITS: &str = "The recording holds no sub-units at this hour";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Listed {
    pub token: u32,
    pub local: u8,
    pub key: String,
    pub group: u32,
    pub group_key: String,
    pub support: bool,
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
    let takes = |at: usize| rules.get(at).is_some_and(|own| own.takes(hq));
    let takes = &takes;
    match kind {
        LINE => {
            let offered = || listed.iter().enumerate().filter(move |&(at, unit)| !unit.support && unit.group != 0 && takes(at));
            let decided = group.or_else(|| cell(column, 0).and_then(|(token, local)| know.group(token, local)));
            match decided {
                Some(group) => entries.extend(offered().filter(|(_, unit)| unit.group == group).map(|(at, _)| Entry::Unit(at))),
                None => {
                    let mut groups: Vec<(u32, usize)> = Vec::new();
                    for (at, unit) in offered() {
                        if !groups.iter().any(|&(group, _)| group == unit.group) {
                            groups.push((unit.group, at));
                        }
                    }
                    if groups.len() > 1 {
                        entries.extend(groups.into_iter().map(|(_, at)| Entry::Group(at)));
                    } else {
                        entries.extend(offered().map(|(at, _)| Entry::Unit(at)));
                    }
                }
            }
        }
        SUPPORT | REGIMENTAL => {
            let Some(grid) = grid else { return Picker { slot, current, entries } };
            let decided = (row > 0).then(|| cell(column, 0)).flatten().and_then(|(token, local)| know.group(token, local)).or_else(|| {
                let mut groups = listed.iter().filter(|unit| unit.support && unit.group != 0).map(|unit| unit.group);
                let first = groups.next()?;
                groups.all(|group| group == first).then_some(first)
            });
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

#[cfg(test)]
mod tests {
    use super::*;
    use replay_data::rows::{SubunitDesign, SubunitListing, TemplateCell, TemplateGrid};

    const OWN: u32 = 100;
    const SUPPORT_TYPE: u64 = 4;

    fn row(scope: u32, token: u32, group: u32, support: bool, ordinal: u32, unlocked: bool) -> SubunitDesignRow {
        let design = SubunitDesign { group, types: if support { SUPPORT_TYPE } else { 1 }, ..SubunitDesign::default() };
        SubunitDesignRow { scope, token, design, listing: Recorded::Value(SubunitListing { ordinal, unlocked, module_needs: Vec::new() }) }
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
        let change = picker((LINE, 0, 1), None, &filled, &listed, &rules, false, &know);
        assert_eq!(keys(&change, &listed), ["remove", "infantry", "artillery_brigade"], "a filled slot can be emptied first");
        assert_eq!(change.current, Some((2, 1)));
        let support = picker((SUPPORT, 0, 0), None, &filled, &listed, &rules, false, &know);
        assert_eq!(keys(&support, &listed), ["remove", "recon", "mot_recon"], "a support slot lists the other support companies, never the one it holds or an army headquarters' own");
        let headquarters = picker((LINE, 0, 0), None, &empty, &listed, &rules, true, &know);
        assert_eq!(keys(&headquarters, &listed), ["hq_infantry"], "an army headquarters takes only the battalions marked allow_in_army_hq");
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
}
