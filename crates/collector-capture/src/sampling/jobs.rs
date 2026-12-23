use super::*;

macro_rules! join_job {
    ($shared:expr, $batch:expr, $pending:expr, $variant:ident) => {
        join_job!(
            $shared, $batch, $pending, $variant,
            acquisition::Report::$variant(report) => report
        )
    };
    ($shared:expr, $batch:expr, $pending:expr, $variant:ident, $report:pat => $value:expr) => {
        collect_acquisition(
            $shared,
            $batch,
            $pending,
            |job| {
                let acquisition::Job::$variant(request) = job else {
                    unreachable!("acquisition ticket retains its submitted job type")
                };
                request
            },
            |report| {
                let $report = report else {
                    unreachable!("acquisition report retains its submitted job type")
                };
                $value
            },
        )
    };
}

#[inline(never)]
pub(super) fn out_of_line<R>(work: impl FnOnce() -> R) -> R {
    work()
}

#[derive(Clone, Copy)]
pub(super) enum PendingAcquisition {
    Accepted(acquisition::Ticket),
    Rejected(acquisition::Ticket),
}

impl PendingAcquisition {
    pub(super) fn adopted((ticket, parked): (acquisition::Ticket, bool)) -> Self {
        if parked {
            Self::Rejected(ticket)
        } else {
            Self::Accepted(ticket)
        }
    }
}

/// Builds one request and submits it out of line: the job-sized request lives
/// only in this frame, never in the hourly body's.
///
/// # Safety
/// As `submit_acquisition`.
#[inline(never)]
pub(super) unsafe fn queue_acquisition(
    shared: &Shared,
    batch: &mut acquisition::Batch<'_>,
    request: impl FnOnce() -> acquisition::Job,
) -> PendingAcquisition {
    let mut retained = Some(request());
    unsafe { submit_retained(shared, batch, &mut retained) }
}

/// # Safety
/// `batch` belongs to this callback, which holds the live-read lease until the batch drains.
pub(super) unsafe fn submit_acquisition(
    shared: &Shared,
    batch: &mut acquisition::Batch<'_>,
    request: acquisition::Job,
) -> PendingAcquisition {
    unsafe { submit_retained(shared, batch, &mut Some(request)) }
}

/// # Safety
/// As [`submit_acquisition`].
pub(super) unsafe fn submit_retained(
    shared: &Shared,
    batch: &mut acquisition::Batch<'_>,
    retained: &mut Option<acquisition::Job>,
) -> PendingAcquisition {
    #[cfg(feature = "callback_profile")]
    let begin = qpc();
    // SAFETY: the caller's batch owns this callback's complete live lease.
    let pending = match unsafe { batch.submit(retained) } {
        Ok(ticket) => PendingAcquisition::Accepted(ticket),
        Err(_) => PendingAcquisition::Rejected(
            batch
                .park(retained)
                .expect("acquisition retains at most MAX_JOBS requests"),
        ),
    };
    #[cfg(feature = "callback_profile")]
    shared
        .profile
        .dispatch_ns
        .fetch_add(shared.ns(qpc() - begin), Ordering::Relaxed);
    #[cfg(not(feature = "callback_profile"))]
    let _ = shared;
    pending
}

/// Collects one join out of line: the completion, with its job-sized request
/// and read counts, lives only in this frame. The hourly body receives the
/// variant's request and report.
///
/// # Safety
/// As `finish_acquisition_into`. `request` must select the variant payload the completion owns
/// exclusively: it is moved out once and the completion is never dropped.
#[inline(never)]
pub(super) unsafe fn collect_acquisition<T, R>(
    shared: &Shared,
    batch: &mut acquisition::Batch<'_>,
    pending: PendingAcquisition,
    request: impl FnOnce(&acquisition::Job) -> &T,
    report: impl FnOnce(acquisition::Report) -> R,
) -> (T, Result<R, acquisition::Failure>) {
    let mut completed = std::mem::ManuallyDrop::new(None);
    unsafe { finish_acquisition_into(shared, batch, pending, &mut completed) };
    let completed = completed.as_ref().expect("every join yields a completion");
    // SAFETY: `completed` is never dropped, so the variant is read exactly once.
    let variant = unsafe { std::ptr::read(request(&completed.request)) };
    (variant, completed.report.map(report))
}

/// # Safety
/// `batch` owns `pending`'s uncollected ticket, whether [`submit_acquisition`] made it or the batch
/// adopted a worker's child ticket, and the callback still holds the live-read lease. An accepted
/// ticket joins its published completion; a rejected one completes its parked request here without
/// a worker, as a failure for most jobs, or run inline where the request is eligible.
pub(super) unsafe fn finish_acquisition_into(
    shared: &Shared,
    batch: &mut acquisition::Batch<'_>,
    pending: PendingAcquisition,
    out: &mut Option<acquisition::Completion<acquisition::Job, acquisition::Report>>,
) {
    match pending {
        PendingAcquisition::Accepted(ticket) => {
            let begin = qpc();
            assert!(batch.finish_into(ticket, out), "submitted acquisition job");
            let result = out.as_ref().expect("submitted acquisition job");
            let role = result.request.role() as usize;
            let wait = shared.ns(qpc() - begin);
            if SLOWEST_JOIN.get().is_none_or(|(_, slowest)| wait > slowest) {
                SLOWEST_JOIN.set(Some((role, wait)));
            }
            #[cfg(feature = "callback_profile")]
            {
                collector_workers::callback_profile_state::record_join(role, wait, result.profile);
                shared.profile.join_wait[role].fetch_add(wait, Ordering::Relaxed);
            }
        }
        PendingAcquisition::Rejected(ticket) => unsafe { finish_rejected(batch, ticket, out) },
    }
}

pub(super) fn pending_complete(batch: &acquisition::Batch<'_>, pending: &PendingAcquisition) -> bool {
    match pending {
        PendingAcquisition::Accepted(ticket) => batch.is_complete(*ticket),
        PendingAcquisition::Rejected(_) => true,
    }
}

/// A rejected request's join, out of line from the accepted path.
///
/// # Safety
/// As `finish_acquisition_into`.
#[inline(never)]
pub(super) unsafe fn finish_rejected(
    batch: &mut acquisition::Batch<'_>,
    ticket: acquisition::Ticket,
    out: &mut Option<acquisition::Completion<acquisition::Job, acquisition::Report>>,
) {
    let completed = batch.finish_parked_into(ticket, out, |request| {
        let report = match request {
            acquisition::Job::Governance(governance) => {
                let report = governance.fail("governance worker admission failed");
                acquisition::Report::Governance(report)
            }
            acquisition::Job::Variants(variants) => {
                let ticks = variants.fail("variant worker admission failed");
                acquisition::Report::Variants(ticks)
            }
            acquisition::Job::Orders(orders) => {
                let report = orders.fail("army order worker admission failed");
                acquisition::Report::Orders(report)
            }
            acquisition::Job::OrdersStitch(orders) => {
                if !orders.orders.failed() {
                    orders.fail("army order worker admission failed");
                }
                acquisition::Report::OrdersStitch(acquisition::StitchReport::default())
            }
            acquisition::Job::OrdersPart(part) => {
                part.rejected = true;
                acquisition::Report::OrdersPart(acquisition::OrdersReport)
            }
            acquisition::Job::AirRelations(relations) => {
                relations
                    .staging
                    .fail("air relation worker admission failed");
                collector_air_relations::air_relations::certificates(relations.part).forget();
                acquisition::Report::AirRelations(acquisition::AirRelationsReport)
            }
            acquisition::Job::AirHistories(histories) => {
                collector_air_histories::air_histories::refuse(&mut histories.staging);
                acquisition::Report::AirHistories(acquisition::AirHistoriesReport)
            }
            acquisition::Job::AirMissions(missions) => {
                missions.refuse();
                acquisition::Report::AirMissions(acquisition::AirMissionsReport)
            }
            acquisition::Job::Ordinary(ordinary) => {
                let report = ordinary.fail("ordinary worker admission failed");
                acquisition::Report::Ordinary(report)
            }
            acquisition::Job::OrdinaryPart(part) => {
                let report = part.fail("ordinary worker admission failed");
                acquisition::Report::OrdinaryPart(report)
            }
            acquisition::Job::Countries(countries) if countries.has_naming() => {
                let report = countries.fail_naming("country naming worker admission failed");
                acquisition::Report::Countries(report)
            }
            acquisition::Job::Templates(templates) => {
                let report = templates.fail("division template worker admission failed");
                acquisition::Report::Templates(report)
            }
            _ if request.worker_only() => return Some(Err(acquisition::Failure::Stopped)),
            _ => return None,
        };
        Some(Ok(report))
    });
    if !completed {
        // SAFETY: the unhandled request remains parked and is eligible inline.
        unsafe { finish_rejected_inline(batch, ticket, out) };
    }
}

/// # Safety
/// `batch` rejected and parked `ticket`'s request before it acquired any live state, and the
/// callback holds the batch's live-read lease.
#[inline(never)]
pub(super) unsafe fn finish_rejected_inline(
    batch: &mut acquisition::Batch<'_>,
    ticket: acquisition::Ticket,
    out: &mut Option<acquisition::Completion<acquisition::Job, acquisition::Report>>,
) {
    let request = batch
        .unpark(ticket)
        .expect("parked inline acquisition request");
    // SAFETY: this request was rejected before acquiring any live state.
    *out = Some(unsafe { batch.run_inline(request) });
}

pub(crate) fn acquisition_failure_reason(failure: acquisition::Failure) -> &'static str {
    match failure {
        acquisition::Failure::Panicked => "acquisition worker panicked",
        acquisition::Failure::Stopped => "acquisition worker stopped before completion",
    }
}
