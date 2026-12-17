
use super::counter_action::{self, Action};
use replay_data::rows::RailwayGunCounterInputRow;

pub fn join_action(row: &RailwayGunCounterInputRow) -> u8 {
    join_action_of(&GunOperands::of(row))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GunOperands {
    pub path: u32,
    pub combat_count: u32,
    pub reference_entry_count: i32,
    pub attacking: u8,
    pub target: u32,
    pub retreat: u8,
    pub strategic_redeployment: u8,
    pub naval_transfer: u8,
    pub transfer_action_status: u8,
    pub exiled: u8,
    pub railway_building_level: Option<i16>,
}

impl GunOperands {
    pub fn of(row: &RailwayGunCounterInputRow) -> Self {
        Self {
            path: row.ordinary_path.len() as u32,
            combat_count: row.combat_count,
            reference_entry_count: row.reference_entry_count,
            attacking: row.attacking,
            target: row.target,
            retreat: row.retreat,
            strategic_redeployment: row.strategic_redeployment,
            naval_transfer: row.naval_transfer,
            transfer_action_status: row.transfer_action_status,
            exiled: row.exiled,
            railway_building_level: row.railway_building_level,
        }
    }
}

pub fn join_action_of(row: &GunOperands) -> u8 {
    if !viewer_foundation::unit_rules::idle(row.path, row.combat_count) {
        2
    } else if row.reference_entry_count > 0 {
        12
    } else {
        1
    }
}

pub fn action_code(
    row: &RailwayGunCounterInputRow,
    destination_enemy: Result<bool, &'static str>,
) -> Action {
    action_code_of(&GunOperands::of(row), destination_enemy)
}

pub fn action_code_of(row: &GunOperands, destination_enemy: Result<bool, &'static str>) -> Action {
    if row.path == 0 {
        return if !viewer_foundation::unit_rules::idle(0, row.combat_count) {
            Ok(if row.attacking != 0 { 5 } else { 2 })
        } else {
            Ok(if row.reference_entry_count > 0 { 12 } else { 1 })
        };
    }
    if row.target != 0 {
        return Ok(3);
    }
    if row.retreat != 0 {
        return Ok(10);
    }
    if row.strategic_redeployment != 0 {
        return Ok(6);
    }
    if row.naval_transfer != 0 && row.transfer_action_status != 0 {
        return Ok(9);
    }
    counter_action::route_tail(destination_enemy, row.naval_transfer != 0, row.combat_count)
}

pub fn aggregate_actions(actions: impl IntoIterator<Item = Action>) -> Action {
    let mut actions = actions.into_iter();
    counter_action::aggregate_actions(
        actions.next().ok_or("railway gun action members")?,
        actions.map(|action| (true, action)),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RailStatus {
    pub neighbor_pairs: i32,
    pub cooldown_ticks: i32,
}

impl RailStatus {
    pub fn read(row: &replay_data::rows::RailCooldownRow, hour: i32) -> Result<Self, String> {
        Self::of(&row.selection_hour, &row.selection, row.cooldown_ticks, hour)
    }

    pub fn of(
        selection_hour: &replay_data::rows::Recorded<Option<i32>>,
        selection: &replay_data::rows::Recorded<Option<replay_data::rows::RailwaySelectionInputs>>,
        cooldown_ticks: i32,
        hour: i32,
    ) -> Result<Self, String> {
        if selection_hour
            .require("RailCooldowns.selection_hour")?
            .ok_or("railway raw pair-count sample hour capture refused")?
            != hour
        {
            return Err("railway raw pair-count sample is stale".into());
        }
        let inputs = selection
            .require("RailCooldowns.selection")?
            .as_ref()
            .ok_or("railway raw pair-count input capture refused")?;
        Ok(Self {
            neighbor_pairs: inputs
                .pair_count
                .ok_or("railway raw pair count capture refused")?,
            cooldown_ticks,
        })
    }
}

pub fn location_warning(
    row: &RailwayGunCounterInputRow,
    land: bool,
    rail: Option<RailStatus>,
) -> Option<bool> {
    location_warning_of(&GunOperands::of(row), land, rail)
}

pub fn location_warning_of(row: &GunOperands, land: bool, rail: Option<RailStatus>) -> Option<bool> {
    if row.path != 0 || row.naval_transfer != 0 || row.exiled != 0 || !land {
        return Some(false);
    }
    match row.railway_building_level {
        None | Some(..=0) => Some(true),
        Some(_) => rail.map(|rail| rail.neighbor_pairs == 0 || rail.cooldown_ticks != 0),
    }
}

pub fn strength_ratio(current: i64, maximum: i64) -> i64 {
    if maximum < 1 || (current as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd
    {
        100_000
    } else {
        (current.wrapping_mul(100_000) / maximum).clamp(0, 100_000)
    }
}
