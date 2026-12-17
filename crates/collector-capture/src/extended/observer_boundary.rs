use super::{
    Captured, construction_ic, event_feed, fuel_awards, line_output, peace_settlements, politics,
};
use collector_land_events::extended::land_events;
use collector_operation_outcomes::extended::operation_outcomes;
use collector_primitives::clock::qpc;
use replay_data::rows::TableId;

const N: usize = 8;

#[derive(Clone, Copy, Default)]
pub(crate) struct ObserverBoundaryReport {
    pub ticks: [u64; N],
}
pub(crate) struct ObserverBoundaryRequest {
    hour: i32,
    continuous: bool,
    recovery: bool,
    pub(crate) market_clock: Option<engine_native::cgame_state::Clock<u64>>,
    pub(crate) market_refresh: bool,
    land: land_events::Captured,
    feed: event_feed::Captured,
    lines: line_output::Captured,
    fuel: fuel_awards::Captured,
    construction: construction_ic::Captured,
    peace: peace_settlements::Captured,
    operations: operation_outcomes::Captured,
    politics: politics::Captured,
    finished: [bool; N],
}
impl ObserverBoundaryRequest {
    pub fn capture(&mut self) -> ObserverBoundaryReport {
        let mut report = ObserverBoundaryReport::default();
        let boundaries = qpc();
        let invalidate = !self.continuous || self.recovery;
        // SAFETY: observer boundary runs first inside the quiescent capture lease before any
        // acquisition worker starts, so no certificate query or concurrent boundary can run,
        // and market, naval, and faction watches live for the full admitted hour.
        unsafe {
            collector_certificates::watch_registry::with_quiescent_growth(|| {
                collector_observers::market_changes::boundary(
                    self.market_clock,
                    invalidate || self.market_refresh,
                );
                collector_air_relations::relation_changes::boundary(invalidate);
                collector_air_histories::history_changes::boundary(invalidate);
                collector_intel::flag_changes::boundary(invalidate);
                collector_intel::propaganda_changes::boundary(invalidate);
                collector_intel::network_auxiliary::boundary(invalidate);
                collector_intel::source_changes::boundary(invalidate);
                collector_intel::intel::network_summary_boundary(invalidate);
                collector_construction::building_changes::boundary(invalidate);
                collector_observers::advisor_pool_changes::boundary(invalidate);
                collector_governance::party_leader_changes::boundary(invalidate);
                collector_intel::variable_changes::boundary(invalidate);
                collector_governance::party_changes::boundary(invalidate);
                collector_observers::roster_changes::boundary(invalidate);
                collector_observers::political_status_changes::boundary(invalidate);
                collector_observers::wing_changes::boundary(invalidate);
                collector_missions::mission_changes::boundary(invalidate);
                collector_observers::rail_changes::boundary(invalidate);
                collector_observers::territory_changes::boundary(invalidate);
                collector_division_parts::army_stat_changes::boundary(invalidate);
                collector_observers::country_input_changes::boundary(invalidate);
                collector_observers::raid_changes::boundary(invalidate);
                collector_observers::naval_tree_changes::boundary(invalidate);
                collector_observers::unit_leader_changes::boundary(invalidate);
                collector_naval_management::changes::boundary(invalidate);
                collector_observers::census_changes::boundary(invalidate);
                collector_observers::orders_group_changes::boundary(invalidate);
                collector_observers::unit_leader_trait_changes::boundary(invalidate);
                collector_observers::world_input_changes::boundary(invalidate);
                collector_observers::retreat_ban_changes::boundary(invalidate);
                collector_model_inputs::local_subunit_changes::boundary(invalidate);
                collector_production::production::design_changes::boundary(invalidate);
                collector_division_templates::template_changes::boundary(invalidate);
                collector_factions::faction_goal_changes::boundary(invalidate);
                collector_factions::faction_companion_changes::boundary(invalidate);
                collector_ship_models::ship_model_changes::boundary(invalidate);
                collector_divisions::province_unit_changes::boundary(invalidate);
                collector_observers::province_combat_changes::boundary(invalidate);
                collector_observers::air_base_carry_changes::boundary(invalidate);
                collector_observers::character_changes::boundary(invalidate);
                collector_observers::war_changes::boundary(invalidate);
            });
        }
        // SAFETY: Runs on the admitted hour's sole observer boundary while land-event storage lives.
        unsafe { self.land.drain(self.hour, !self.continuous) };
        self.finished[0] = true;
        report.ticks[0] = elapsed(boundaries);
        let begin = qpc();
        // SAFETY: Runs on the admitted hour's sole observer boundary with teardown excluded
        // (event-feed hooks may be stably disabled/absent).
        unsafe {
            self.feed
                .drain(self.hour, !self.continuous || self.recovery);
        }
        self.finished[1] = true;
        report.ticks[1] = elapsed(begin);
        let begin = qpc();
        // SAFETY: Admitted hour's sole observer boundary drains the line-output interval once.
        unsafe { self.lines.drain() };
        self.finished[2] = true;
        report.ticks[2] = elapsed(begin);
        let begin = qpc();
        self.fuel.drain();
        collector_fuel_awards::fuel_awards::install_offered();
        self.finished[3] = true;
        report.ticks[3] = elapsed(begin);
        let begin = qpc();
        // SAFETY: Admitted hour's sole observer boundary drains construction-IC and installs
        // offered output logs under the capture gate.
        unsafe {
            self.construction.drain();
            collector_output::construction_ic::install_offered();
            collector_output::line_output::install_offered();
        }
        self.finished[4] = true;
        report.ticks[4] = elapsed(begin);
        let begin = qpc();
        self.peace.drain(self.continuous && !self.recovery);
        collector_peace::peace_settlements::install_offered();
        self.finished[5] = true;
        report.ticks[5] = elapsed(begin);
        // SAFETY: Admitted hour's sole observer boundary seals operation-outcome and politics
        // handoffs while their global staging logs remain live.
        report.ticks[6] = unsafe { self.operations.capture() };
        self.finished[6] = true;
        // SAFETY: Admitted hour's sole observer boundary seals the politics handoff while staging lives.
        report.ticks[7] = unsafe { self.politics.capture() };
        self.finished[7] = true;
        report
    }
    fn fail_pending(&mut self, reason: &'static str) {
        if !self.finished[0] {
            collector_air_relations::relation_changes::boundary(true);
            collector_air_histories::history_changes::boundary(true);
            collector_intel::flag_changes::boundary(true);
            collector_intel::propaganda_changes::boundary(true);
            collector_intel::source_changes::boundary(true);
            collector_intel::network_auxiliary::boundary(true);
            collector_intel::intel::network_summary_boundary(true);
            collector_construction::building_changes::boundary(true);
            collector_observers::advisor_pool_changes::boundary(true);
            collector_governance::party_leader_changes::boundary(true);
            collector_intel::variable_changes::boundary(true);
            collector_governance::party_changes::boundary(true);
            collector_observers::roster_changes::boundary(true);
            collector_observers::political_status_changes::boundary(true);
            collector_observers::wing_changes::boundary(true);
            collector_missions::mission_changes::boundary(true);
            collector_observers::rail_changes::boundary(true);
            collector_observers::territory_changes::boundary(true);
            collector_division_parts::army_stat_changes::boundary(true);
            collector_observers::country_input_changes::boundary(true);
            collector_observers::raid_changes::boundary(true);
            collector_observers::naval_tree_changes::boundary(true);
            collector_observers::unit_leader_changes::boundary(true);
            // SAFETY: Admitted hour's sole observer boundary invalidates naval watches on failure.
            unsafe { collector_naval_management::changes::boundary(true) };
            collector_observers::census_changes::boundary(true);
            collector_observers::orders_group_changes::boundary(true);
            collector_observers::unit_leader_trait_changes::boundary(true);
            collector_observers::world_input_changes::boundary(true);
            collector_observers::retreat_ban_changes::boundary(true);
            collector_model_inputs::local_subunit_changes::boundary(true);
            collector_production::production::design_changes::boundary(true);
            collector_division_templates::template_changes::boundary(true);
            // SAFETY: Admitted hour's sole observer boundary invalidates faction watches on failure.
            unsafe {
                collector_factions::faction_goal_changes::boundary(true);
                collector_factions::faction_companion_changes::boundary(true);
            }
            collector_ship_models::ship_model_changes::boundary(true);
            collector_divisions::province_unit_changes::boundary(true);
            collector_observers::province_combat_changes::boundary(true);
            collector_observers::air_base_carry_changes::boundary(true);
            collector_observers::character_changes::boundary(true);
            collector_observers::war_changes::boundary(true);
        }
        let lane_reason = lane_reason(&self.finished, reason);
        for (index, finished) in self.finished.into_iter().enumerate() {
            if !finished {
                // SAFETY: Observer-boundary failure path owns invalidating unfinished live lanes.
                match index {
                    0 => unsafe { self.land.fail(self.hour, reason) },
                    1 => unsafe { self.feed.fail(self.hour, reason) },
                    2 => {
                        unsafe { collector_output::line_output::invalidate() };
                        self.lines.fail(reason);
                    }
                    3 => self.fuel.fail(reason),
                    4 => {
                        unsafe { collector_output::construction_ic::invalidate() };
                        self.construction.fail(reason);
                    }
                    5 => {
                        collector_peace::peace_settlements::lost_drain();
                        self.peace.fail(reason);
                    }
                    6 => unsafe { self.operations.fail(lane_reason) },
                    7 => unsafe { self.politics.fail(lane_reason) },
                    _ => unreachable!(),
                }
            }
        }
    }
}
fn lane_reason(finished: &[bool; N], reason: &'static str) -> &'static str {
    if finished[..6].iter().all(|&finished| finished) {
        reason
    } else {
        crate::sampling::acquisition_failure_reason(
            collector_workers::acquisition::Failure::Stopped,
        )
    }
}
fn elapsed(begin: i64) -> u64 {
    qpc().saturating_sub(begin).max(0) as u64
}
impl Captured {
    pub(crate) fn take_observer_boundary_request(
        &mut self,
        hour: i32,
        continuous: bool,
        recovery: bool,
    ) -> ObserverBoundaryRequest {
        ObserverBoundaryRequest {
            hour,
            continuous,
            recovery,
            market_clock: None,
            market_refresh: false,
            land: std::mem::replace(&mut self.land_events, land_events::Captured::vacant()),
            feed: std::mem::replace(&mut self.event_feed, event_feed::Captured::vacant()),
            lines: std::mem::replace(&mut self.line_output, line_output::Captured::vacant()),
            fuel: std::mem::replace(&mut self.fuel_awards, fuel_awards::Captured::vacant()),
            construction: std::mem::replace(
                &mut self.construction_ic,
                construction_ic::Captured::vacant(),
            ),
            peace: std::mem::replace(
                &mut self.peace_settlements,
                peace_settlements::Captured::vacant(),
            ),
            operations: std::mem::replace(
                &mut self.operation_outcomes,
                operation_outcomes::Captured::vacant(),
            ),
            politics: std::mem::replace(&mut self.politics, politics::Captured::vacant()),
            finished: [false; N],
        }
    }
    pub(crate) fn restore_observer_boundary_request(
        &mut self,
        mut request: ObserverBoundaryRequest,
        report: ObserverBoundaryReport,
        failure: Option<&'static str>,
    ) {
        if let Some(reason) = failure {
            request.fail_pending(reason);
        }
        self.land_events = request.land;
        self.event_feed = request.feed;
        self.line_output = request.lines;
        self.fuel_awards = request.fuel;
        self.construction_ic = request.construction;
        self.peace_settlements = request.peace;
        self.operation_outcomes = request.operations;
        self.politics = request.politics;
        for (table, ticks) in [
            (TableId::LandEventCoverage, report.ticks[0]),
            (TableId::EventFeedHistory, report.ticks[1]),
            (TableId::ProductionLineOutput, report.ticks[2]),
            (TableId::ConstructionLineOutput, report.ticks[4]),
            (TableId::PeaceSettlements, report.ticks[5]),
            (TableId::OperationCompletions, report.ticks[6]),
            (TableId::PoliticsCaptureCoverage, report.ticks[7]),
        ] {
            self.overhead[table.index()] = self.overhead[table.index()].saturating_add(ticks);
        }
    }
}
