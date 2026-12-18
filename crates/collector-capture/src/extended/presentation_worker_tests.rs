use collector_divisions::extended::division_presentation::{
    N, TABLES,
    tests::{PRESENTED, Populated, },
};
use collector_production::production::Sources;
use engine_native_memory::walk::Outcome;
use replay_frame::frame::TableView;

#[test]
fn a_failed_presentation_job_publishes_no_presentation_table() {
    use collector_workers::acquisition::Failure;
    let populated = Populated::new();
    let inputs = engine_allocation::SharedBox::clone(populated.census.unit_inputs().unwrap());
    let sources = || Sources {
        rows: inputs.seeds(),
        outcome: inputs.outcome(),
    };
    let memory = populated.world.live();
    let countries = engine_allocation::shared(
        engine_native_intelligence::country_memory::Cache::try_with_capacity(0).unwrap(),
    )
    .unwrap();
    for (status_failure, movement_failure, speed_failure) in [
        (Some(Failure::Stopped), None, None),
        (None, Some(Failure::Panicked), None),
        (None, Some(Failure::Stopped), None),
        (None, None, Some(Failure::Panicked)),
        (None, None, Some(Failure::Stopped)),
        (
            Some(Failure::Stopped),
            Some(Failure::Stopped),
            Some(Failure::Stopped),
        ),
    ] {
        let mut captured =
            crate::extended::Captured::with_capacities(&crate::extended::Capacities::default());
        captured.division_presentation = populated.capture();
        captured.install_unit_inputs(Some(engine_allocation::SharedBox::clone(&inputs)));
        let context = populated.context();
        let mut request = captured.take_presentation_request(
            &countries,
            context.base,
            context.game_state,
            context.hour,
            None,
        );
        let mut movement = request.take_movement();
        let mut terms = request.take_speed_terms();
        let speed_ticks = terms
            .pass
            .capture(&memory, context.base, context.game_state, sources());
        let speed_bytes = terms.allocated_bytes();
        let ticks = movement.pass.capture(
            &memory,
            context.base,
            context.game_state,
            sources(),
            Some(context.hour),
        );
        let status = request
            .captured
            .capture_status_holding(&memory, context, sources(), None);
        assert_eq!(
            movement.pass.movement.outcome,
            Outcome::Rows { len: PRESENTED }
        );
        assert_eq!(
            request.captured.status.outcome,
            Outcome::Rows { len: PRESENTED }
        );
        let report = request.restore_movement(
            movement,
            movement_failure.map_or(Ok(ticks), Err),
            status_failure.map_or(Ok(status), Err),
        );
        let report =
            request.restore_speed_terms(terms, speed_failure.map_or(Ok(speed_ticks), Err), report);
        assert_eq!(request.captured.speed_terms.allocated_bytes(), speed_bytes);
        assert!(report.is_err());
        captured.restore_presentation_request(request, report);
        assert_eq!(captured.acquire_presentation().ticks, [0; N]);
        captured.decode_division_presentation_inputs();
        for (id, view) in TABLES
            .into_iter()
            .zip(captured.division_presentation.tables())
        {
            assert!(
                matches!(view, TableView::Unavailable { .. }),
                "{id:?} published after {status_failure:?} {movement_failure:?} {speed_failure:?}"
            );
        }
    }
}
