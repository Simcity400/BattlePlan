use super::*;
use crate::kit::value::value_struct;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OrderedEnemyInputs {
    pub sample_hour: PacketHour,
    pub entries: Vec<u32>,
}

value_struct!(OrderedEnemyInputs { sample_hour: PacketHour, entries: Vec<u32> });
impl OpaqueValue for OrderedEnemyInputs {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControllerAreaNode {
    pub first_land: Option<u32>,
    pub neighbours: Option<Vec<u32>>,
}

value_struct!(ControllerAreaNode { first_land: Option<u32>, neighbours: Option<Vec<u32>> });
impl OpaqueValue for ControllerAreaNode {}
