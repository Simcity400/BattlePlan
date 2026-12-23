use super::*;

#[derive(Default)]
pub(super) struct PresentationPending {
    pub(super) prepare: Option<PendingAcquisition>,
    parts: [Option<PendingAcquisition>;
        collector_divisions::extended::division_presentation::MAX_STATUS_PARTS],
    prepared: Option<acquisition::Ticket>,
    failure: Option<acquisition::Failure>,
    pub(super) pending: Option<PendingAcquisition>,
    pub(super) omitted: Option<acquisition::PresentationRequest>,
}

impl PresentationPending {
    fn waiting(&self) -> bool {
        self.prepare.is_some()
            || (self.prepared.is_some()
                && (self.failure.is_none() || self.parts.iter().any(Option::is_some)))
    }

    pub(super) fn ready(&self, batch: &acquisition::Batch<'_>) -> bool {
        if let Some(prepare) = &self.prepare {
            pending_complete(batch, prepare)
        } else {
            self.prepared.is_some()
                && (self.failure.is_none() || self.parts.iter().any(Option::is_some))
                && self
                    .parts
                    .iter()
                    .flatten()
                    .all(|part| pending_complete(batch, part))
        }
    }

    /// Await an existing join, servicing published presentation edges meanwhile.
    /// A ready unrelated join wins over an unfinished preparation. Only `None`,
    /// at the original Presentation join, may wait for this chain alone.
    ///
    /// # Safety
    /// The callback retains its live acquisition boundary through the batch.
    pub(super) unsafe fn wait_for(
        &mut self,
        shared: &Shared,
        batch: &mut acquisition::Batch<'_>,
        pending: Option<&PendingAcquisition>,
    ) {
        while self.waiting() {
            let advance = batch.wait_ready(|batch| {
                if self.ready(batch) {
                    return Some(true);
                }
                pending
                    .is_some_and(|pending| pending_complete(batch, pending))
                    .then_some(false)
            });
            if !advance {
                break;
            }
            // SAFETY: readiness is proved above, a published result or a parked rejection, and
            // the same boundary is held.
            unsafe { self.advance(shared, batch) };
        }
    }

    /// Collect only ready producers, dispatching their consumer immediately.
    /// # Safety
    /// As `wait_for`; `ready` must hold, so each producer's ticket is a published result or a parked
    /// rejection that the batch owns.
    #[inline(never)]
    pub(super) unsafe fn advance(&mut self, shared: &Shared, batch: &mut acquisition::Batch<'_>) {
        assert!(self.ready(batch), "presentation producer published");
        if let Some(pending) = self.prepare.take() {
            unsafe { self.dispatch_ranges(shared, batch, pending) };
        } else {
            unsafe { self.dispatch_stitch(shared, batch) };
        }
    }

    #[inline(never)]
    fn park(
        &mut self,
        batch: &mut acquisition::Batch<'_>,
        request: acquisition::PresentationRequest,
    ) {
        self.prepared = Some(
            batch
                .park(&mut Some(acquisition::Job::Presentation(request)))
                .expect("presentation preparation slot"),
        );
    }

    #[inline(never)]
    fn unpark(&mut self, batch: &mut acquisition::Batch<'_>) -> acquisition::PresentationRequest {
        let acquisition::Job::Presentation(request) = batch
            .unpark(
                self.prepared
                    .take()
                    .expect("presentation preparation parked"),
            )
            .expect("presentation preparation retained")
        else {
            unreachable!("presentation preparation type")
        };
        request
    }

    /// # Safety
    /// `pending` is this hour's preparation on the callback's `batch`, either published or parked
    /// after a rejection (which completes as a failure), and the callback holds the live-read lease
    /// until the batch drains.
    #[inline(never)]
    unsafe fn dispatch_ranges(
        &mut self,
        shared: &Shared,
        batch: &mut acquisition::Batch<'_>,
        pending: PendingAcquisition,
    ) {
        // SAFETY: this preparation's ticket belongs to the callback's batch and the lease is held;
        // it is published, or parked after a rejection.
        let (mut request, report) = unsafe {
            collect_acquisition(
                shared,
                batch,
                pending,
                |job| {
                    let (acquisition::Job::PresentationPrepare(request)
                    | acquisition::Job::PresentationSettle(request)) = job
                    else {
                        unreachable!("presentation preparation type")
                    };
                    request
                },
                |report| {
                    let acquisition::Report::PresentationPrepare(report) = report else {
                        unreachable!("presentation preparation report")
                    };
                    report
                },
            )
        };
        self.failure = report.err();
        if request.dispatch.dispatched() {
            let count = request.dispatch.count;
            for index in 0..count {
                self.parts[index] =
                    batch
                        .adopt_presentation(&mut request, index)
                        .map(PendingAcquisition::adopted);
            }
        } else if self.failure.is_none() {
            batch.hold();
            for (index, pending) in self
                .parts
                .iter_mut()
                .enumerate()
                .take(request.captured.status_part_count())
            {
                // SAFETY: the batch drains every range before releasing the boundary.
                *pending = Some(unsafe {
                    queue_acquisition(shared, batch, || {
                        let part = request.captured.take_status_part(index);
                        acquisition::Job::PresentationStatus(
                            acquisition::PresentationStatusRequest {
                                countries: engine_allocation::SharedBox::clone(&request.countries),
                                context: request.context,
                                inputs: request.inputs.clone(),
                                preparation: matches!(
                                    &part,
                                    collector_divisions::extended::division_presentation::StatusWork::Preparation { .. }
                                ),
                                part: Some(part),
                                stitch: None,
                            },
                        )
                    })
                });
            }
            batch.release();
        }
        self.park(batch, request);
    }

    /// # Safety
    /// Every range this dispatch submitted is on the callback's `batch`, and the callback holds the
    /// live-read lease until the batch drains.
    #[inline(never)]
    unsafe fn dispatch_stitch(&mut self, shared: &Shared, batch: &mut acquisition::Batch<'_>) {
        let mut request = self.unpark(batch);
        let worker_stitch = request.dispatch.continuation();
        for (index, pending) in self.parts.iter_mut().enumerate() {
            let Some(pending) = pending.take() else {
                continue;
            };
            out_of_line(|| {
                // SAFETY: the batch owns each range's ticket and the callback holds the live-read
                // lease; a published range is collected here, a parked one completes as a failure.
                let (mut part, report) = unsafe {
                    join_job!(shared, batch, pending, PresentationStatus)
                };
                if let Err(failure) = report {
                    self.failure = self.failure.or(Some(failure));
                }
                if let Some(stitch) = &worker_stitch {
                    if part.part.is_some() {
                        stitch.store_part(
                            index,
                            part.part.take(),
                            report.map(acquisition::Report::PresentationStatus),
                        );
                    }
                    return;
                }
                let mut work = part.part.take().expect("presentation range retained");
                if report.is_err() {
                    work.fail("division presentation part acquisition failed");
                }
                request
                    .captured
                    .restore_status_part(index, work, report.unwrap_or_default());
            });
        }
        if let Some(stitch) = worker_stitch {
            let (pending, retained, failure) = stitch.take();
            self.failure = self.failure.or(failure);
            if let Some(pending) = pending {
                let pending = Some(PendingAcquisition::adopted(
                    batch.adopt_presentation_ticket(pending),
                ));
                if request.dispatch.final_ranges() {
                    self.pending = pending;
                } else {
                    self.prepare = pending;
                }
                return;
            }
            request = retained.expect("presentation stitch retained");
        }
        request
            .captured
            .restore_preparation_store(request.army_stats.as_deref_mut());
        if self.failure.is_none() {
            if request.captured.preparation_pending() {
                batch.arm_presentation(&mut request);
                self.prepare = Some(unsafe {
                    submit_acquisition(shared, batch, acquisition::Job::PresentationSettle(request))
                });
            } else {
                // SAFETY: all shared leases were dropped above; the batch owns the stitch.
                self.pending = Some(unsafe {
                    submit_acquisition(shared, batch, acquisition::Job::Presentation(request))
                });
            }
        } else {
            self.park(batch, request);
        }
    }

    /// # Safety
    /// As `wait_for`; called only at the original Presentation join.
    #[inline(never)]
    pub(super) unsafe fn finish(
        &mut self,
        shared: &Shared,
        batch: &mut acquisition::Batch<'_>,
    ) -> (
        acquisition::PresentationRequest,
        Result<
            collector_divisions::extended::division_presentation::CaptureReport,
            acquisition::Failure,
        >,
    ) {
        if let Some(mut request) = self.omitted.take() {
            let report = request
                .captured
                .omit_status(collector_extended_support::outcomes::NOT_RECORDED);
            return (request, Ok(report));
        }
        unsafe { self.wait_for(shared, batch, None) };
        if let Some(pending) = self.pending.take() {
            unsafe {
                join_job!(shared, batch, pending, Presentation)
            }
        } else {
            let mut request = self.unpark(batch);
            request
                .captured
                .restore_preparation_store(request.army_stats.as_deref_mut());
            (request, Err(self.failure.expect("presentation failed")))
        }
    }
}
