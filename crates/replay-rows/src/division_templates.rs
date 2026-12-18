use super::*;
use crate::value::value_struct;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct DivisionTemplateRow {
    pub template: u64,
    pub owner: u32,
    pub name: Vec<u8>,
    pub name_key: Recorded<Vec<u8>>,
    pub unit_type: i32,
}
typed_codec!(DivisionTemplateRow, 64, |row| row.template as u128,
 |key| Self { template: key as u64, ..Default::default() },
 { 0 => (owner): U32, 1 => (name): Bytes, 2 => (unit_type): I32, 3 => (name_key): Bytes }, |_row| Ok(()));

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemplateHqContext {
    pub target: u64,
    pub deployed: u8,
    pub queued: u8,
    pub deployment: Option<HqDeployment>,
    pub equipment: Vec<HqEquipment>,
    pub required: Vec<HqRequirement>,
}
value_struct!(TemplateHqContext {target:u64, deployed:u8, queued:u8, deployment:Option<HqDeployment>, equipment:Vec<HqEquipment>, required:Vec<HqRequirement>});
#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct HqDeployment {
    pub country: u32,
    pub priority: i32,
    pub allow_zero: u8,
    pub assembled_manpower: i32,
    pub requested_manpower: i32,
    pub order: i32,
    pub requisitioned: u8,
}
value_struct!(HqDeployment {
    country: u32,
    priority: i32,
    allow_zero: u8,
    assembled_manpower: i32,
    requested_manpower: i32,
    order: i32,
    requisitioned: u8
});
#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct HqEquipment {
    pub variant: u64,
    pub amount: i64,
}
value_struct!(HqEquipment {
    variant: u64,
    amount: i64
});
#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct HqRequirement {
    pub token: u32,
    pub amount: i64,
}
value_struct!(HqRequirement {
    token: u32,
    amount: i64
});
impl OpaqueValue for TemplateHqContext {}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemplateSubunit {
    pub token: u32,
    pub local: u8,
    pub count: i32,
}
value_struct!(TemplateSubunit {
    token: u32,
    local: u8,
    count: i32
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemplateCell {
    pub token: u32,
    pub local: u8,
    pub occupied: bool,
}
value_struct!(TemplateCell {
    token: u32,
    local: u8,
    occupied: bool
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemplateGrid {
    pub columns: u32,
    pub rows: u32,
    pub cells: Vec<TemplateCell>,
}
value_struct!(TemplateGrid { columns: u32, rows: u32, cells: Vec<TemplateCell> });

impl TemplateGrid {
    pub fn cell(&self, column: i16, row: i16) -> Option<&TemplateCell> {
        let index = (self.rows as i16).wrapping_mul(column).wrapping_add(row);
        self.cells.get(usize::try_from(index).ok()?)
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemplateLayout {
    pub regiments: TemplateGrid,
    pub support: TemplateGrid,
    pub regimental_support: TemplateGrid,
}
value_struct!(TemplateLayout {
    regiments: TemplateGrid,
    support: TemplateGrid,
    regimental_support: TemplateGrid
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemplateSettings {
    pub roster_ordinal: u32,
    pub names_group: Option<Vec<u8>>,
    pub priority: i32,
    pub is_army_hq: u8,
    pub locked: u8,
    pub obsolete: u8,
    pub obsolete_change_date: i32,
    pub force_allow_recruiting: u8,
    pub allow_new_equipment: u8,
    pub allow_foreign_equipment: u8,
    pub parent: u64,
    pub creator_country: i32,
    pub origin_type: i32,
    pub fake_intel: u8,
    pub division_cap: Option<i32>,
    pub equipment_niche: u8,
    pub role: Option<u32>,
    pub ai_role: Option<u32>,
    pub ai_role_fallback: u32,
    pub total_manpower: i32,
    pub command_power_cost: i64,
    pub training_time: i32,
    pub forbidden_equipment: Option<Vec<u32>>,
}
value_struct!(TemplateSettings {
    roster_ordinal: u32,
    names_group: Option<Vec<u8>>,
    priority: i32, is_army_hq: u8, locked: u8, obsolete: u8,
    obsolete_change_date: i32, force_allow_recruiting: u8,
    allow_new_equipment: u8, allow_foreign_equipment: u8,
    parent: u64, creator_country: i32, origin_type: i32, fake_intel: u8,
    division_cap: Option<i32>, equipment_niche: u8,
    role: Option<u32>, ai_role: Option<u32>, ai_role_fallback: u32,
    total_manpower: i32, command_power_cost: i64, training_time: i32,
    forbidden_equipment: Option<Vec<u32>>
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemplateGrids {
    pub regiments: Vec<TemplateSubunit>,
    pub support: Vec<TemplateSubunit>,
    pub regimental_support: Vec<TemplateSubunit>,
}
value_struct!(TemplateGrids {
    regiments: Vec<TemplateSubunit>,
    support: Vec<TemplateSubunit>,
    regimental_support: Vec<TemplateSubunit>
});

impl TemplateGrids {
    pub fn ambience_slots(&self) -> impl Iterator<Item = &TemplateSubunit> {
        self.regiments
            .iter()
            .chain(&self.support)
            .filter(|slot| slot.token != 0)
    }
}

impl OpaqueValue for TemplateSubunit {}
opaque_value!(TemplateGrids);
opaque_value!(TemplateLayout);
impl OpaqueValue for TemplateLayout {}
opaque_value!(TemplateSettings);
impl OpaqueValue for TemplateSettings {}

#[cfg(test)]
mod template_grid_tests {
    use super::*;

    #[test]
    fn spatial_lookup_keeps_column_major_holes_and_refuses_outside_cells() {
        let grid = TemplateGrid {
            columns: 2,
            rows: 3,
            cells: (0..6)
                .map(|index| TemplateCell {
                    token: index + 10,
                    local: 0,
                    occupied: index != 2,
                })
                .collect(),
        };
        assert_eq!(grid.cell(1, 0).unwrap().token, 13);
        assert!(!grid.cell(0, 2).unwrap().occupied);
        assert!(grid.cell(2, 0).is_none());
        assert_eq!(grid.cell(0, 3).unwrap().token, 13);
        assert!(grid.cell(-1, 0).is_none());
    }

    #[test]
    fn ambience_slots_count_regiments_and_support_but_not_regimental_support() {
        let entry = |token, count| TemplateSubunit {
            token,
            local: 0,
            count,
        };
        let grids = TemplateGrids {
            regiments: vec![entry(1, 4), entry(2, 1)],
            support: vec![entry(3, 1), entry(0, 2), entry(1, 1)],
            regimental_support: vec![entry(1, 2), entry(4, 1)],
        };
        let slots: Vec<_> = grids
            .ambience_slots()
            .map(|slot| (slot.token, slot.count))
            .collect();
        assert_eq!(slots, [(1, 4), (2, 1), (3, 1), (1, 1)]);
    }
}
