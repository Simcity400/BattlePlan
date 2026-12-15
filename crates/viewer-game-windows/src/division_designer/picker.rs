use super::edit::{self, LINE, SUPPORT, Slot};
use native_land::template_stats::Rows;
use replay_data::rows::{Recorded, SubunitDesignRow, TemplateLayout};

pub const NO_LIST: &str = "The recording holds no list of this country's own sub-units at this hour";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Listed {
    pub token: u32,
    pub key: String,
    pub group: u32,
    pub group_key: String,
    pub support: bool,
}

pub fn listing(rows: &Rows<'_>, scope: u32, support_category: u64, spell: impl Fn(u32) -> Result<String, String>) -> Result<Vec<Listed>, String> {
    let mut own: Vec<(&SubunitDesignRow, u32, bool)> = rows
        .designs
        .iter()
        .filter(|row| row.scope == scope && scope != SubunitDesignRow::GLOBAL)
        .filter_map(|row| match &row.listing {
            Recorded::Value(listing) => Some((row, listing.ordinal, listing.unlocked)),
            _ => None,
        })
        .collect();
    if own.is_empty() {
        return Err(NO_LIST.to_owned());
    }
    own.sort_by_key(|&(row, ordinal, _)| (ordinal, row.token));
    own.into_iter()
        .filter(|&(_, _, unlocked)| unlocked)
        .map(|(row, _, _)| {
            Ok(Listed {
                token: row.token,
                key: spell(row.token)?,
                group: row.design.group,
                group_key: if row.design.group == 0 { String::new() } else { spell(row.design.group)? },
                support: row.design.types & support_category != 0,
            })
        })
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

pub fn picker(slot: Slot, group: Option<u32>, layout: &TemplateLayout, listed: &[Listed], group_of: impl Fn(u32, u8) -> Option<u32>, allowed: impl Fn(&Listed) -> bool) -> Picker {
    let (kind, column, row) = slot;
    let cell = |column: u32, row: u32| edit::grid(layout, kind).and_then(|grid| edit::cell(grid, column, row)).map(|cell| (cell.token, cell.local));
    let current = cell(u32::from(column), u32::from(row));
    let mut entries = Vec::new();
    if current.is_some() {
        entries.push(Entry::Remove);
    }
    let allowed = &allowed;
    let offered = |support: bool| listed.iter().enumerate().filter(move |(_, unit)| unit.support == support && allowed(unit));
    match kind {
        SUPPORT => entries.extend(offered(true).map(|(at, _)| Entry::Unit(at))),
        LINE => {
            let decided = group.or_else(|| cell(u32::from(column), 0).and_then(|(token, local)| group_of(token, local)));
            match decided {
                Some(group) => entries.extend(offered(false).filter(|(_, unit)| unit.group == group).map(|(at, _)| Entry::Unit(at))),
                None => {
                    let mut groups: Vec<(u32, usize)> = Vec::new();
                    for (at, unit) in offered(false) {
                        if !groups.iter().any(|&(group, _)| group == unit.group) {
                            groups.push((unit.group, at));
                        }
                    }
                    if groups.len() > 1 {
                        entries.extend(groups.into_iter().map(|(_, at)| Entry::Group(at)));
                    } else {
                        entries.extend(offered(false).map(|(at, _)| Entry::Unit(at)));
                    }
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
            20 => "infantry_group",
            21 => "mobile",
            22 => "support",
            _ => return Err(format!("token {token} is not named")),
        }
        .to_owned())
    }

    fn listed() -> Vec<Listed> {
        let designs = [
            row(SubunitDesignRow::GLOBAL, 1, 20, false, 0, true),
            row(OWN, 3, 21, false, 4, true),
            row(OWN, 1, 20, false, 0, true),
            row(OWN, 4, 22, true, 2, true),
            row(OWN, 2, 20, false, 1, true),
            row(OWN, 5, 21, false, 5, false),
            row(OWN, 6, 22, true, 3, true),
            row(OWN + 1, 6, 22, true, 0, true),
        ];
        let mut designs = designs.to_vec();
        designs.sort_by_key(|row| (row.scope, row.token));
        let rows = Rows { designs: &designs, variants: &[], lanes: &[], upgrades: &[], modules: &[], rosters: &[], features: &[], lexical: &[], links: &[] };
        listing(&rows, OWN, SUPPORT_TYPE, spelled).unwrap()
    }

    fn layout(first_column: &[u32]) -> TemplateLayout {
        let mut cells = vec![TemplateCell::default(); 25];
        for (at, &token) in first_column.iter().enumerate() {
            cells[at] = TemplateCell { token, local: 1, occupied: true };
        }
        TemplateLayout { regiments: TemplateGrid { columns: 5, rows: 5, cells }, support: TemplateGrid { columns: 1, rows: 5, cells: vec![TemplateCell { token: 4, local: 1, occupied: true }, TemplateCell::default(), TemplateCell::default(), TemplateCell::default(), TemplateCell::default()] }, regimental_support: TemplateGrid::default() }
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
        let listed = listed();
        assert_eq!(listed.iter().map(|unit| unit.key.as_str()).collect::<Vec<_>>(), ["infantry", "artillery_brigade", "engineer", "recon", "motorized"], "the country's own list in its order, locked sub-units hidden");
        assert!(listed[2].support && !listed[0].support, "support is the support unit type");
        let group_of = |token: u32, _| listed.iter().find(|unit| unit.token == token).map(|unit| unit.group);
        let every = |_: &Listed| true;
        let empty = layout(&[]);
        let fresh = picker((LINE, 0, 0), None, &empty, &listed, group_of, every);
        assert_eq!(keys(&fresh, &listed), ["group infantry_group", "group mobile"], "an undecided column offers the groups in the order the list first names them");
        let chosen = picker((LINE, 0, 0), Some(21), &empty, &listed, group_of, every);
        assert_eq!(keys(&chosen, &listed), ["motorized"], "a chosen group lists its sub-units");
        let filled = layout(&[1, 2]);
        let below = picker((LINE, 0, 2), None, &filled, &listed, group_of, every);
        assert_eq!(keys(&below, &listed), ["infantry", "artillery_brigade"], "a column takes its first battalion's group");
        assert_eq!(below.current, None);
        let change = picker((LINE, 0, 1), None, &filled, &listed, group_of, every);
        assert_eq!(keys(&change, &listed), ["remove", "infantry", "artillery_brigade"], "a filled slot can be emptied first");
        assert_eq!(change.current, Some((2, 1)));
        let support = picker((SUPPORT, 0, 0), None, &filled, &listed, group_of, |unit: &Listed| unit.key != "recon");
        assert_eq!(keys(&support, &listed), ["remove", "engineer"], "a support slot lists support companies the template may take");
        let rows = Rows { designs: &[], variants: &[], lanes: &[], upgrades: &[], modules: &[], rosters: &[], features: &[], lexical: &[], links: &[] };
        assert_eq!(listing(&rows, OWN, SUPPORT_TYPE, spelled), Err(NO_LIST.to_owned()), "a country whose own list was not recorded lists nothing, saying why");
    }
}
