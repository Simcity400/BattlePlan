use crate::setup::Mission;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetLine {
    pub id: u64,
    pub tag: String,
    pub country: String,
    pub name: String,
    pub mission: Option<Mission>,
    pub ships: u32,
    pub region: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BattleLine {
    pub start_hour: i32,
    pub end_hour: i32,
    pub region: String,
    pub sides: [Vec<String>; 2],
    pub ships: [u32; 2],
    pub sunk: [u32; 2],
    pub convoys: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recorded {
    pub branch: u64,
    pub hour: i32,
    pub fleets: Vec<FleetLine>,
    pub battles: Vec<BattleLine>,
    pub fleet_gaps: Vec<String>,
    pub battle_gaps: Vec<String>,
}
