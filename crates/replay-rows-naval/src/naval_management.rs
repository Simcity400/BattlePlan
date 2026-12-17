use super::*;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct NavalRepairCountryRow {
    pub country: u32,
    pub max_factories_for_repair: i32,
    pub max_allowed_dockyards_to_repair: i32,
    pub num_used_dockyards: i32,
}
typed_codec!(NavalRepairCountryRow, 32, |row| row.country as u128, |key| Self { country: key as u32, ..Default::default() },
 { 0 => (max_factories_for_repair): I32, 1 => (max_allowed_dockyards_to_repair): I32, 2 => (num_used_dockyards): I32 }, |_row| Ok(()));

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct NavalRepairFleetRow {
    pub fleet: u64,
    pub automated_homebase: u8,
}
typed_codec!(NavalRepairFleetRow, 64, |row| row.fleet as u128, |key| Self { fleet: key as u64, ..Default::default() },
 { 0 => (automated_homebase): U8 }, |_row| Ok(()));

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct NavalRepairTaskForceRow {
    pub task_force: u64,
    pub repair_mode: i32,
    pub repair_split: u8,
    pub repair_target: u32,
    pub auto_reinforcement: u8,
    pub refit_variant: u64,
    pub refit_after_repair: u64,
    pub composition_token: u32,
    pub merge_after_repair: u64,
}
typed_codec!(NavalRepairTaskForceRow, 64, |row| row.task_force as u128, |key| Self { task_force: key as u64, ..Default::default() },
 { 0 => (repair_mode): I32, 1 => (repair_split): U8, 2 => (repair_target): U32, 3 => (auto_reinforcement): U8, 4 => (refit_variant): U64, 5 => (refit_after_repair): U64, 6 => (composition_token): U32, 7 => (merge_after_repair): U64 }, |_row| Ok(()));

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct NavalTaskForceCompositionRow {
    pub task_force: u64,
    pub kind: u8,
    pub ordinal: u32,
    pub sub_unit: i32,
    pub role: i32,
    pub definition: i32,
    pub amount: i32,
}
typed_codec!(NavalTaskForceCompositionRow, 104, |row| (row.task_force as u128) << 40 | (row.kind as u128) << 32 | row.ordinal as u128, |key| Self { task_force: (key >> 40) as u64, kind: (key >> 32) as u8, ordinal: key as u32, ..Default::default() },
 { 0 => (sub_unit): I32, 1 => (role): I32, 2 => (definition): I32, 3 => (amount): I32 }, |_row| Ok(()));

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct NavalRepairBaseRow {
    pub province: u32,
    pub priority: i32,
    pub allocated_dockyards: i32,
}
typed_codec!(NavalRepairBaseRow, 32, |row| row.province as u128, |key| Self { province: key as u32, ..Default::default() },
 { 0 => (priority): I32, 1 => (allocated_dockyards): I32 }, |_row| Ok(()));

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct NavalRepairQueueRow {
    pub province: u32,
    pub ordinal: u32,
    pub ship: u64,
}
typed_codec!(NavalRepairQueueRow, 64, |row| (row.province as u128) << 32 | row.ordinal as u128, |key| Self { province: (key >> 32) as u32, ordinal: key as u32, ..Default::default() },
 { 0 => (ship): U64 }, |_row| Ok(()));

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct NavalRefitShipRow {
    pub ship: u64,
    pub line: u64,
}
typed_codec!(NavalRefitShipRow, 64, |row| row.ship as u128, |key| Self { ship: key as u64, ..Default::default() },
 { 0 => (line): U64 }, |_row| Ok(()));

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct NavalRefitProgressRow {
    pub line: u64,
    pub progress_raw: i64,
}
typed_codec!(NavalRefitProgressRow, 64, |row| row.line as u128, |key| Self { line: key as u64, ..Default::default() },
 { 0 => (progress_raw): I64 }, |_row| Ok(()));

impl NavalRefitShipRow {
    pub fn resolve_line<'a>(
        &self,
        lines: &'a [NavalRefitProgressRow],
    ) -> Option<&'a NavalRefitProgressRow> {
        if self.line == 0 {
            return None;
        }
        lines
            .binary_search_by_key(&self.line, |row| row.line)
            .ok()
            .map(|index| &lines[index])
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct NavalRepairChildRow {
    pub task_force: u64,
    pub ordinal: u32,
    pub child: u64,
}
typed_codec!(NavalRepairChildRow, 96, |row| (row.task_force as u128) << 32 | row.ordinal as u128,
    |key| Self { task_force: (key >> 32) as u64, ordinal: key as u32, ..Default::default() },
    { 0 => (child): U64 }, |_row| Ok(()));
