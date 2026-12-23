use super::*;

#[derive(Clone, Copy, Debug)]
pub enum EarlyStep {
    Presentation,
    Roots,
    Inputs,
    Ships,
    Countries,
    Characters,
    Wings,
    Orders,
    Divisions,
    Verdicts,
    Stitch,
    Naval,
    Map,
    ChildFronts,
    ArmyIcons,
    Missions,
    Late,
    FinalSources,
    FinalInputs,
}

pub(super) fn final_sources_published(
    batch: &acquisition::Batch<'_>,
    producers: [Option<&PendingAcquisition>; 5],
) -> bool {
    producers.into_iter().enumerate().all(|(index, pending)| {
        let Some(pending) = pending else {
            return matches!(index, 2 | 3);
        };
        let PendingAcquisition::Accepted(ticket) = pending else {
            return false;
        };
        let Some(Ok(report)) = batch.completed_report(*ticket) else {
            return false;
        };
        match (index, report) {
            (0, acquisition::Report::IntelResidual(_)) => true,
            (1, acquisition::Report::Capitulation(report)) => report.raw_ok,
            (2, acquisition::Report::Session(report)) => report.raw_ok,
            (3, acquisition::Report::Relations(report)) => report.raw_ok,
            (4, acquisition::Report::Economy(report)) => report.raw_ok,
            _ => false,
        }
    })
}

#[derive(Default)]
pub(super) struct StitchFailureBarrier {
    pub(super) admissible: Option<bool>,
}

impl StitchFailureBarrier {
    pub(super) fn reach(&mut self, batch: &acquisition::Batch<'_>) {
        self.admissible.get_or_insert_with(|| !batch.stopped());
    }
    pub(super) fn ready(
        &self,
        batch: &acquisition::Batch<'_>,
        stitch: Option<&PendingAcquisition>,
        naval: Option<&PendingAcquisition>,
        wings_done: bool,
    ) -> bool {
        self.admissible.is_some()
            && wings_done
            && stitch.is_some_and(|pending| pending_complete(batch, pending))
            && naval.is_some_and(|pending| pending_complete(batch, pending))
    }
}

pub(super) fn stitch_can_advance(
    batch: &acquisition::Batch<'_>,
    pending: &PendingAcquisition,
    settle_failure: bool,
) -> bool {
    if !pending_complete(batch, pending) {
        return false;
    }
    settle_failure
        || matches!(pending,
            PendingAcquisition::Accepted(ticket)
                if matches!(batch.completed_report(*ticket),
                    Some(Ok(acquisition::Report::OrdersStitch(acquisition::StitchReport {
                        contained_panic: false,
                    }))))
        )
}

/// Join the Orders job and its parts into the census the stitch takes. A
/// failed Orders job fails the census; each part returns, and the first that
/// did not run fails the census with the reason the single job would have
/// had, unless the census already failed.
///
/// # Safety
/// The caller still owns the live acquisition boundary.
pub(super) unsafe fn collect_orders(
    shared: &Shared,
    batch: &mut acquisition::Batch<'_>,
    orders: PendingAcquisition,
    parts: [Option<PendingAcquisition>; collector_divisions::orders_parts::MAX_PARTS - 1],
) -> acquisition::OrdersRequest {
    let (mut orders_request, report) = unsafe {
        join_job!(shared, batch, orders, Orders)
    };
    if report.is_err() {
        orders_request.fail("army order acquisition failed");
    }
    for pending in parts.into_iter().flatten() {
        let (request, report) = unsafe {
            join_job!(shared, batch, pending, OrdersPart)
        };
        let reason = request.failure(report.is_err());
        orders_request
            .orders
            .return_part(request.index, request.part);
        if let Some(reason) = reason
            && !orders_request.orders.failed()
        {
            orders_request.fail(reason);
        }
    }
    orders_request
}

pub(super) fn settle_stitch(
    batch: &acquisition::Batch<'_>,
    orders: &mut acquisition::OrdersRequest,
    report: acquisition::StitchReport,
    failure: Option<&'static str>,
    stitch_admissible: bool,
) {
    if report.contained_panic && stitch_admissible {
        batch.stop_for_contained_panic(collector_workers::roles::Role::OrdersStitch);
    }
    if (failure.is_none() && !report.contained_panic) || orders.orders.failed() {
        return;
    }
    orders.fail(if stitch_admissible {
        "army order acquisition failed"
    } else {
        "army order worker admission failed"
    });
}

/// Before this hour's root census job: its order census parts follow the
/// split the last stitched hour planned, whichever pooled frame either hour
/// uses. Returns the parts' storage before the job prepares them
/// ([`charge_order_parts`]).
///
/// # Safety
/// Only the capture reads and writes `shared`'s order split.
pub(super) unsafe fn begin_order_parts(shared: &Shared, orders: &mut collector_divisions::orders::Orders) {
    let split = unsafe { *shared.order_split.get() };
    orders.begin_parts(split, shared.frequency);
}

/// After this hour's stitch joins: the split it planned for the next hour,
/// or one part when it planned none.
///
/// # Safety
/// As [`begin_order_parts`].
pub(super) unsafe fn end_order_parts(shared: &Shared, orders: &collector_divisions::orders::Orders) {
    unsafe { *shared.order_split.get() = orders.next_split() };
}

pub(super) fn owned_air_wings(
    job: &mut collector_air::extended::air::AirWingJob,
) -> collector_map_capture::map_capture::OwnedAirWings<'_> {
    collector_map_capture::map_capture::OwnedAirWings {
        map_outcome: job.map_outcome,
        map_rows: &mut job.map_rows,
        names: &mut job.names,
        names_len: job.names_len,
        names_required: job.names_required,
        name_failures: job.name_failures,
    }
}
