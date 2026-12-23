use super::*;

/// # Safety
/// The caller holds the original native boundary through the join.
pub(super) unsafe fn submit_observer_boundary(
    shared: &Shared,
    batch: &mut acquisition::Batch<'_>,
    request: extended::observer_boundary::ObserverBoundaryRequest,
) -> PendingAcquisition {
    unsafe { submit_acquisition(shared, batch, acquisition::Job::ObserverBoundary(request)) }
}

/// # Safety
/// As [`submit_observer_boundary`].
pub(super) unsafe fn finish_observer_boundary(
    shared: &Shared,
    batch: &mut acquisition::Batch<'_>,
    frame: &mut Captured,
    pending: PendingAcquisition,
) {
    let (request, report) = unsafe {
        join_job!(shared, batch, pending, ObserverBoundary)
    };
    let failure = report
        .as_ref()
        .err()
        .copied()
        .map(acquisition_failure_reason);
    frame
        .extended
        .restore_observer_boundary_request(request, report.unwrap_or_default(), failure);
}
