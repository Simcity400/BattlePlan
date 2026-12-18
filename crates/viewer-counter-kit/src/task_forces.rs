use crate::flotilla::Flotilla;
use crate::{CounterInputs, CounterReport, Countries, JoinRules};
use std::sync::Arc;
use viewer_foundation::perspective::{Sight, Vision};
use viewer_gpu::province_admission::Admission;
use viewer_unit_reads::{counter_move, counter_order, task_force_visual::TaskForceMotions};

pub struct NavalUnit<'a> {
    pub force: &'a replay_data::rows::TaskForceRow,
    pub ordinal: u32,
    pub slot: u32,
    pub logical: Option<u32>,
    pub flag_owner: u32,
    pub sight: Sight,
    pub byte: u16,
    pub ships: Option<usize>,
    pub position: Option<counter_move::Position>,
    pub strength: i64,
}

pub struct NavalLinks<'a> {
    pub countries: &'a Arc<Countries>,
    pub vision: &'a Vision,
    pub order: Option<&'a counter_order::RecordedOrder>,
    pub task_forces: &'a TaskForceMotions,
}

pub trait TaskForces<'a> {
    fn add_task_forces(
        &self,
        inputs: &CounterInputs<'_>,
        owner: &impl Fn(u32) -> Option<u32>,
        tables: &NavalLinks<'a>,
        admission: &Admission,
        add: impl FnMut((u32, u32), NavalUnit<'a>),
        report: &mut CounterReport,
    );

    fn can_join(
        &self,
        rep: &NavalUnit<'_>,
        candidate: &NavalUnit<'_>,
        rules: JoinRules,
        countries: &Countries,
    ) -> bool;

    fn flotilla(&self, units: &[&NavalUnit<'_>], port: bool, coarse: bool) -> Flotilla;
}
