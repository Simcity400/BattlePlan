use super::*;
use crate::acquisition_jobs::ClosedInputs;

fn note_slowest(slowest: &mut Option<(EarlyStep, u64)>, step: EarlyStep, ns: u64) {
    if slowest.is_none_or(|(_, held)| ns > held) {
        *slowest = Some((step, ns));
    }
}

impl<M: Memory> Hour<'_, M> {
    pub(super) fn run_steps(&mut self, presentation_inputs: &acquisition::PresentationInputs) {
        let mut handling: Option<(EarlyStep, i64)> = None;
        while !self.all_queued() {
            if self.done.verdicts && self.done.divisions {
                self.stitch_failure.reach(&self.batch);
            }
            self.arm_final_inputs();
            let mut closed_inputs = None;
            let waiting = qpc();
            if let Some((step, began)) = handling.take() {
                let ns = self.shared.ns(waiting - began);
                note_slowest(&mut self.phases.slowest_step, step, ns);
            }
            let step = self
                .batch
                .wait_ready(|batch| self.ready_step(batch, presentation_inputs, &mut closed_inputs));
            let handled = qpc();
            let ns = self.shared.ns(handled - waiting);
            note_slowest(&mut self.phases.slowest_ready, step, ns);
            handling = Some((step, handled));
            match step {
                EarlyStep::Presentation => {
                    // SAFETY: the batch owns the ready tickets and this callback holds the live-read
                    // lease; each is a published result or a parked rejection, and neither waits.
                    unsafe { self.presentation.advance(self.shared, &mut self.batch) };
                }
                EarlyStep::Roots => self.finish_order_roots(),
                EarlyStep::Inputs => {
                    self.finish_inputs(closed_inputs.take().expect("closed input handoff"));
                }
                EarlyStep::Ships => {
                    if !self.finish_ships() {
                        self.queue_ship_details();
                    }
                }
                EarlyStep::Countries => self.finish_countries(),
                EarlyStep::Characters => self.finish_character_roster(),
                EarlyStep::Wings => self.finish_wings(),
                EarlyStep::Orders => self.finish_orders(),
                EarlyStep::Divisions => self.finish_divisions(),
                EarlyStep::Verdicts => self.finish_verdicts(),
                EarlyStep::Stitch => self.finish_stitch(),
                EarlyStep::Naval => self.finish_naval(),
                EarlyStep::Map => self.finish_map(),
                EarlyStep::ChildFronts => self.finish_child_fronts(),
                EarlyStep::ArmyIcons => self.finish_army_icons(),
                EarlyStep::Missions => self.finish_missions(),
                EarlyStep::Late => self.queue_late(),
                EarlyStep::FinalSources => {
                    assert!(
                        final_sources_published(&self.batch, self.final_sources()),
                        "successful final input sources"
                    );
                    self.join_final_sources();
                    self.done.final_sources = true;
                }
                EarlyStep::FinalInputs => self.finish_final_inputs(),
            }
        }
        if let Some((step, began)) = handling {
            let ns = self.shared.ns(qpc() - began);
            note_slowest(&mut self.phases.slowest_step, step, ns);
        }
    }

    fn all_queued(&self) -> bool {
        self.jobs.late.is_some()
            && self.jobs.final_inputs.is_some()
            && self.done.inputs
            && self.done.ships
            && self.done.countries
            && self.done.characters
    }

    fn final_sources(&self) -> [Option<&PendingAcquisition>; 5] {
        [
            self.jobs.intel_residual.as_ref(),
            self.jobs.capitulation.as_ref(),
            self.jobs.session.as_ref(),
            self.jobs.relations.as_ref(),
            self.jobs.economy.as_ref(),
        ]
    }

    fn ready_step<'i>(
        &self,
        batch: &acquisition::Batch<'_>,
        presentation_inputs: &'i acquisition::PresentationInputs,
        closed_inputs: &mut Option<ClosedInputs<'i>>,
    ) -> Option<EarlyStep> {
        let Self { jobs, done, .. } = self;
        let finished = |pending: &PendingAcquisition| pending_complete(batch, pending);
        let ready = |pending: &Queued| pending.as_ref().is_some_and(finished);
        let settled = |pending: &Queued| pending.as_ref().is_none_or(finished);
        let all = |first: &Queued, parts: &[Queued]| ready(first) && parts.iter().all(settled);

        if all(&jobs.division_inputs, &jobs.division_input_parts) {
            *closed_inputs = presentation_inputs.try_close();
            if closed_inputs.is_some() {
                return Some(EarlyStep::Inputs);
            }
        }
        if self.presentation.ready(batch) {
            return Some(EarlyStep::Presentation);
        }
        if ready(&jobs.order_roots) {
            return Some(EarlyStep::Roots);
        }
        if ready(&jobs.divisions) {
            return Some(EarlyStep::Divisions);
        }
        if ready(&jobs.army_icons) {
            return Some(EarlyStep::ArmyIcons);
        }
        if all(&jobs.orders, &jobs.order_parts) {
            return Some(EarlyStep::Orders);
        }
        if ready(&jobs.ship_models) {
            return Some(EarlyStep::Ships);
        }
        if ready(&jobs.countries) {
            return Some(EarlyStep::Countries);
        }
        if !done.characters && settled(&jobs.characters[0]) {
            return Some(EarlyStep::Characters);
        }
        if all(&jobs.air_wings, &jobs.air_wing_parts) {
            return Some(EarlyStep::Wings);
        }
        if !done.verdicts
            && done.wings
            && settled(&jobs.radar)
            && settled(&jobs.players)
            && settled(&jobs.air_stats)
        {
            return Some(EarlyStep::Verdicts);
        }
        if jobs
            .stitch
            .as_ref()
            .is_some_and(|pending| stitch_can_advance(batch, pending, false))
        {
            return Some(EarlyStep::Stitch);
        }
        if (done.wings && self.stitched_orders.is_some() && ready(&jobs.naval))
            || self.stitch_failure.ready(
                batch,
                jobs.stitch.as_ref(),
                jobs.naval.as_ref(),
                done.wings,
            )
        {
            return Some(EarlyStep::Naval);
        }
        if done.verdicts && done.divisions && done.naval && !done.map && ready(&jobs.combats) {
            return Some(EarlyStep::Map);
        }
        if ready(&jobs.child_fronts) {
            return Some(EarlyStep::ChildFronts);
        }
        if done.map
            && !done.missions
            && ready(&jobs.air_missions)
            && ready(&jobs.scores_rails)
            && ready(&jobs.rails)
            && settled(&jobs.air_supply)
        {
            return Some(EarlyStep::Missions);
        }
        if !done.final_sources
            && done.verdicts
            && done.icons
            && !batch.stopped()
            && final_sources_published(batch, self.final_sources())
            && jobs.intel_residual_aux.as_ref().is_some_and(|pending| {
                matches!(
                    pending,
                    PendingAcquisition::Accepted(ticket)
                        if matches!(
                            batch.completed_report(*ticket),
                            Some(Ok(acquisition::Report::IntelResidualAux(())))
                        )
                )
            })
        {
            return Some(EarlyStep::FinalSources);
        }
        if jobs.late.is_none()
            && done.map
            && done.child_fronts
            && done.icons
            && done.missions
        {
            return Some(EarlyStep::Late);
        }
        if jobs.final_inputs.is_none()
            && done.characters
            && jobs.late.is_some()
            && self.final_sources().into_iter().flatten().all(finished)
            && settled(&jobs.intel_residual_aux)
            && jobs.characters[1..].iter().all(settled)
        {
            return Some(EarlyStep::FinalInputs);
        }
        None
    }

    #[inline(never)]
    fn arm_final_inputs(&mut self) {
        if !self.done.final_sources
            || !self.done.characters
            || self.jobs.late.is_none()
            || self.done.final_inputs_armed
            || self.batch.stopped()
            || collector_memory::terminal::failed()
        {
            return;
        }
        let context = self.intel_context();
        self.frame.extended.settle_intel_residual(context);
        let mut required = 0;
        for part in 1..CHARACTER_PARTS {
            if self.jobs.characters[part].is_some() {
                required |= 1 << part;
                self.mark_characters_raw(self.character_part(part));
            }
        }
        let request = self.take_final_inputs();
        self.final_inputs.arm(request, required);
        self.done.final_inputs_armed = true;
    }

    fn take_final_inputs(&mut self) -> crate::extended::FinalInputsRequest {
        let (base, state, hour, force_full) = self.at();
        self.frame.extended.take_final_inputs_request(
            &self.countries,
            base,
            state,
            hour,
            force_full,
        )
    }

    #[inline(never)]
    fn finish_order_roots(&mut self) {
        let (request, ticks, failure) =
            completed!(self, queued(&mut self.jobs.order_roots), OrderRoots);
        self.frame.map.orders = request.orders;
        let mut naval = request.naval;
        if let Some(reason) = failure {
            self.frame.map.orders.fail_roots(reason);
            naval.fail_roots(reason);
        }
        self.queue_orders();
        self.costs.naval_install_ticks = ticks;
        naval.defer_wings();
        let (base, state, hour, force_full) = self.at();
        let context = collector_naval_history::extended::naval_history::NavalCopyContext {
            base,
            game_state: state,
            hour,
            force_full,
        };
        self.jobs.naval = Some(queue!(
            self,
            acquisition::Job::Naval(raw_request(&self.countries, context, naval))
        ));
    }

    #[inline(never)]
    fn queue_orders(&mut self) {
        let base = self.shared.base;
        let mut request = self.frame.extended.take_orders_request(
            &self.countries,
            &mut self.frame.map.orders,
            base,
            self.state,
        );
        for index in 1..request.orders.part_count() {
            if let Some(part) = request.orders.take_part(index) {
                self.jobs.order_parts[index - 1] = Some(queue!(
                    self,
                    acquisition::Job::OrdersPart(acquisition::OrdersPartRequest {
                        base,
                        index,
                        part,
                        rejected: false,
                    })
                ));
            }
        }
        self.jobs.orders = Some(queue!(self, acquisition::Job::Orders(request)));
    }

    #[inline(never)]
    fn finish_orders(&mut self) {
        let orders = queued(&mut self.jobs.orders);
        let parts = std::mem::take(&mut self.jobs.order_parts);
        // SAFETY: the callback still owns the live boundary, and the batch owns every part's
        // ticket: each is published or a parked rejection.
        let orders = unsafe { collect_orders(self.shared, &mut self.batch, orders, parts) };
        self.jobs.stitch = Some(queue!(self, acquisition::Job::OrdersStitch(orders)));
    }

    #[inline(never)]
    fn finish_inputs(&mut self, mut closed: ClosedInputs<'_>) {
        let shared = self.shared;
        let (mut request, inputs_ok, mut failure) = completed!(
            self,
            queued(&mut self.jobs.division_inputs),
            DivisionInputs
        );
        let mut parts = [const { None }; DIVISION_PARTS];
        for (part, pending) in std::mem::take(&mut self.jobs.division_input_parts)
            .into_iter()
            .enumerate()
        {
            if let Some(pending) = pending {
                let (request, _, failure) = completed!(self, pending, DivisionInputParts);
                parts[part] = Some((request.census, failure));
            }
        }
        let (joined, join_failure) = closed.restore_master(&mut request.payload.census);
        request.payload.presentation = None;
        failure = failure.or(join_failure);
        let mut joining = failure.is_none();
        for (part, captured) in parts.into_iter().enumerate() {
            let Some((mut captured, part_failure)) = captured else {
                if joining && part < self.division_split {
                    failure = Some("division input part not dispatched");
                    joining = false;
                }
                continue;
            };
            closed.restore_part(part, &mut captured);
            if joining && !joined {
                let census = &mut request.payload.census;
                let result = match part_failure {
                    Some(reason) => Err(reason),
                    None => census.absorb(&mut captured),
                };
                if let Err(reason) = result {
                    failure = Some(reason);
                }
                joining = failure.is_none() && census.joinable();
            }
            // SAFETY: the part has joined; only this callback returns it.
            unsafe { (&mut *shared.division_parts.get())[part] = Some(captured) };
        }
        request.payload.overflowed |= request.payload.census.overflowed;
        let inputs_ok = inputs_ok && !request.payload.overflowed;
        unsafe {
            let (starts, split) = &mut *shared.division_part_starts.get();
            *split = request
                .payload
                .census
                .part_starts_within(starts, self.pool.active_workers());
            *shared.division_join_capacity.get() = request.payload.census.join_capacity();
        }
        self.unit_inputs = if inputs_ok && failure.is_none() {
            request.payload.census.unit_inputs().cloned()
        } else {
            request.payload.inputs_captured = false;
            None
        };
        self.frame
            .extended
            .install_unit_inputs(self.unit_inputs.clone());
        self.failures.division_inputs = failure;
        self.batch.hold();
        self.jobs.divisions = Some(queue!(self, acquisition::Job::Divisions(request)));
        self.queue_model_inputs();
        self.queue_presentation(closed);
        self.queue_intel(failure.or(
            (!inputs_ok).then_some("division input acquisition could not complete"),
        ));
        self.jobs.province_unit_order = Some(queue!(
            self,
            acquisition::Job::ProvinceUnitOrder(
                self.frame.extended.take_province_unit_order_request(
                    shared.base,
                    self.state,
                    self.unit_inputs.clone(),
                    unsafe { shared.province_unit_store.lend() },
                )
            )
        ));
        self.batch.release();
        self.done.inputs = true;
    }

    fn queue_model_inputs(&mut self) {
        if self.shared.capture_mode == replay_data::scope::CaptureMode::Map {
            self.jobs.model_inputs = Some(queue!(
                self,
                acquisition::Job::DivisionModelInputs(
                    self.frame.extended.take_division_model_inputs_request(
                        self.shared.base,
                        self.state,
                        self.unit_inputs.clone(),
                    )
                )
            ));
        }
    }

    fn queue_intel(&mut self, input_failure: Refusal) {
        if self.schedule.intel {
            self.jobs.intel = Some(queue!(
                self,
                acquisition::Job::Intel(acquisition::IntelRequest {
                    countries: engine_allocation::SharedBox::clone(&self.countries),
                    context: self.intel_context,
                    payload: decode::acquire_intel_job(),
                    inputs: self.unit_inputs.clone(),
                    input_failure,
                })
            ));
        }
    }

    #[inline(never)]
    fn queue_presentation(&mut self, mut closed: ClosedInputs<'_>) {
        let dispatched = closed.take_dispatched();
        let retained = closed.take_request();
        drop(closed);
        if let Some((pending, movement, speed_terms, split)) = dispatched {
            assert!(retained.is_none());
            let pending =
                PendingAcquisition::adopted(self.batch.adopt_presentation_ticket(pending));
            self.jobs.speed_terms = Some(queue!(
                self,
                acquisition::Job::PresentationSpeedTerms(speed_terms)
            ));
            self.jobs.movement =
                Some(queue!(self, acquisition::Job::PresentationMovement(movement)));
            self.expect_presentation(pending, split);
            return;
        }
        let mut request = retained.expect("presentation retained");
        if self.schedule.status && request.army_stats.is_none() {
            request.army_stats = self.shared.take_army_stat_store();
        }
        if request.army_stats.is_some() {
            request.captured.enable_owned_settlement();
        }
        request.inputs = self.unit_inputs.clone();
        request.captured.status_workers = self.pool.active_workers();
        let mut movement = request.take_movement();
        if !self.schedule.status {
            movement.pass.omit_status();
            self.jobs.movement =
                Some(queue!(self, acquisition::Job::PresentationMovement(movement)));
            self.presentation.omitted = Some(request);
            return;
        }
        let speed_terms = request.take_speed_terms();
        let divisions = request
            .inputs
            .as_deref()
            .map_or(0, |inputs| inputs.outcome().len().min(inputs.seeds().len()));
        let split = collector_divisions::extended::division_presentation::status_parts_for(
            divisions,
            self.pool.active_workers(),
        ) > 1;
        let pending = if split {
            self.batch.arm_presentation(&mut request);
            queue!(self, acquisition::Job::PresentationPrepare(request))
        } else {
            queue!(self, acquisition::Job::Presentation(request))
        };
        self.jobs.speed_terms = Some(queue!(
            self,
            acquisition::Job::PresentationSpeedTerms(speed_terms)
        ));
        self.jobs.movement =
            Some(queue!(self, acquisition::Job::PresentationMovement(movement)));
        self.expect_presentation(pending, split);
    }

    fn expect_presentation(&mut self, pending: PendingAcquisition, split: bool) {
        if split {
            self.presentation.prepare = Some(pending);
        } else {
            self.presentation.pending = Some(pending);
        }
    }

    #[inline(never)]
    fn finish_ships(&mut self) -> bool {
        // SAFETY: this thread still owns the live acquisition boundary.
        let (mut request, mut report) = unsafe {
            join_job!(
                self.shared, &mut self.batch, queued(&mut self.jobs.ship_models), ShipModels,
                acquisition::Report::ShipModels => ()
            )
        };
        let dispatched =
            request
                .details
                .take()
                .and_then(|details| match details.take(&mut request.captured) {
                    Ok(pending) => pending,
                    Err(failure) => {
                        report = Err(failure);
                        None
                    }
                });
        self.frame.map.naval = self
            .frame
            .extended
            .restore_ship_models_request(request, report);
        self.costs.naval_ns = self
            .frame
            .map
            .naval
            .ticks
            .map(|cost| self.shared.ns(cost as i64));
        self.done.ships = true;
        let Some(parts) = dispatched else {
            return false;
        };
        self.jobs.ship_details = parts.map(|pending| {
            pending.map(|pending| {
                PendingAcquisition::adopted(self.batch.adopt_presentation_ticket(pending))
            })
        });
        true
    }

    #[inline(never)]
    fn queue_ship_details(&mut self) {
        self.batch.hold();
        self.jobs.ship_details = self
            .frame
            .extended
            .take_ship_model_parts(&self.countries, self.shared.base)
            .map(|request| {
                request.map(|request| {
                    queue!(self, acquisition::Job::ShipModelDetails(request))
                })
            });
        self.batch.release();
    }

    #[inline(never)]
    fn finish_countries(&mut self) {
        let shared = self.shared;
        let (request, report, failure) =
            completed!(self, queued(&mut self.jobs.countries), Countries);
        let frame = &mut *self.frame;
        if let Some(store) = frame.extended.restore_countries_request(
            request,
            &mut frame.countries,
            &mut frame.links,
            failure,
        ) {
            // SAFETY: the Countries job has joined; no worker retains this store.
            unsafe {
                shared.appearance_store.give_back(
                    &shared.pool_bytes,
                    store.allocated_bytes(),
                    store,
                )
            };
        }
        frame.countries_result = report.countries;
        frame.table_ns[2] = shared.ns(report.countries_ticks);
        frame.links_result = report.links.result;
        frame.table_ns[3] = shared.ns(report.links_ticks);
        self.jobs.ordinary = Some(queue!(
            self,
            acquisition::Job::Ordinary({
                let mut request = self.frame.extended.take_ordinary_request(
                    &self.countries,
                    shared.base,
                    self.state,
                    self.clock.hour,
                );
                request.counters = unsafe { shared.counter_store.lend() };
                request
            })
        ));
        self.done.countries = true;
    }

    #[inline(never)]
    fn finish_character_roster(&mut self) {
        use collector_characters::extended::characters::Roles;
        self.join_characters(0);
        let (base, state, hour, force_full) = self.at();
        let roster = self.payloads.characters_payload[0].as_ref();
        for part in 0..PORTRAIT_PARTS {
            self.jobs.character_portraits[part] = Some(queue!(
                self,
                acquisition::Job::CharacterPortraits({
                    let mut request = self
                        .frame
                        .extended
                        .take_character_portraits_request(base, state, part);
                    request.census = roster.and_then(|job| job.portrait_census());
                    request
                })
            ));
        }
        let census = roster.and_then(|job| job.role_census());
        self.jobs.character_inputs = Some(queue!(
            self,
            acquisition::Job::CharacterInputs(self.frame.extended.take_character_inputs_request(
                base,
                state,
                hour,
                force_full,
                extended::CharacterInputRoles {
                    census: census.clone(),
                    store: unsafe { self.shared.character_role_store.lend() },
                },
            ))
        ));
        for part in 1..CHARACTER_PARTS {
            let active = self.character_part(part);
            if !self.schedule.characters || !active.contains(&true) {
                continue;
            }
            let recorded = decode::CHARACTERS
                .iter()
                .zip(collector_characters::extended::characters::PART_MASKS[part])
                .any(|(&table, member)| {
                    member && replay_data::scope::records(self.shared.capture_mode, table)
                });
            if !recorded {
                self.mark_characters_raw(active);
                self.failures.characters[part] = Some(NOT_RECORDED);
                continue;
            }
            let roles = census
                .as_ref()
                .map_or(Roles::Independent, |census| Roles::Borrow(census.clone()));
            self.queue_characters(part, active, Some(Arc::clone(&self.final_inputs)), roles);
        }
        self.done.characters = true;
    }

    #[inline(never)]
    fn join_characters(&mut self, part: usize) {
        let Some(pending) = self.jobs.characters[part].take() else {
            return;
        };
        let (request, report, failure) = completed!(self, pending, Characters);
        drop(request.roles);
        self.reports.characters[part] = report;
        self.mark_characters_raw(request.context.active);
        self.failures.characters[part] = keep_copy(
            request.payload,
            report.raw_ok && !report.plan_failed,
            failure,
            "character prepared acquisition failed",
            &mut self.payloads.characters_payload[part],
            decode::recycle_characters_job,
        );
    }

    #[inline(never)]
    fn finish_wings(&mut self) {
        let shared = self.shared;
        let (mut request, report, failure) =
            completed!(self, queued(&mut self.jobs.air_wings), AirWing);
        let mut failure = failure.or((!report.raw_ok)
            .then_some("AirWing owned acquisition could not complete"));
        self.reports.air_wing = report;
        let parts = unsafe { &mut *shared.air_wing_parts.get() };
        let mut joined = 0;
        for (part, pending) in std::mem::take(&mut self.jobs.air_wing_parts)
            .into_iter()
            .enumerate()
        {
            let Some(pending) = pending else {
                continue;
            };
            let (request, report, part_failure) = completed!(self, pending, AirWing);
            failure = failure
                .or(part_failure)
                .or((!report.raw_ok).then_some("AirWing owned acquisition part could not complete"));
            self.reports.air_wing.add(&report);
            parts[part] = request.payload;
            joined = part + 1;
        }
        let active = &mut parts[..joined];
        if failure.is_none() && request.payload.split {
            let began = qpc();
            failure = request.payload.join_identities(active).err();
            self.reports.air_wing.copy_ticks[0] += elapsed(began);
            if failure.is_none() && self.reports.air_wing.raw_ok {
                self.frame
                    .extended
                    .air_wing_pilot()
                    .install_owned_mission_identities(&mut request.payload);
                self.batch.hold();
                self.queue_air_missions();
                self.batch.release();
            }
            if failure.is_none() {
                let began = qpc();
                failure = request.payload.join_parts_after_identities(active).err();
                self.reports.air_wing.copy_ticks[0] += elapsed(began);
            }
        }
        if failure.is_none() {
            self.rebalance_wings(&request.payload, active);
        }
        let mut store = request.payload.wing_store.take();
        // SAFETY: the AirWing job has joined; no worker retains map_flags.
        unsafe { *shared.wing_map_flags.get() = std::mem::take(&mut request.payload.map_flags) };
        shared.wing_store.charge(
            &shared.pool_bytes,
            collector_air::extended::air::retained_store_bytes(
                store.as_deref_mut(),
                parts,
                failure.is_some(),
            ),
        );
        if let Some(store) = store {
            // SAFETY: the AirWing job has joined; no worker retains this store.
            unsafe { shared.wing_store.put(store) };
        }
        self.failures.air_wings = keep_copy(
            request.payload,
            self.reports.air_wing.raw_ok,
            failure,
            "AirWing owned acquisition could not complete",
            &mut self.payloads.air_wing_payload,
            decode::recycle_air_wing_job,
        );
        if self.jobs.air_missions.is_none()
            && let Some(wings) = self.payloads.air_wing_payload.as_mut()
        {
            self.frame
                .extended
                .air_wing_pilot()
                .install_owned_mission_identities(wings);
            self.batch.hold();
            self.queue_air_missions();
            self.batch.release();
        }
        self.done.wings = true;
    }

    fn rebalance_wings(
        &self,
        first: &collector_air::extended::air::AirWingJob,
        parts: &[collector_air::extended::air::AirWingJob],
    ) {
        let Some(planned) = collector_air::extended::air::part_starts_within(
            first,
            parts,
            self.pool.active_workers(),
        ) else {
            return;
        };
        let current = unsafe { &mut *self.shared.air_wing_part_starts.get() };
        let (min_cost, max_cost) = std::iter::once(first)
            .chain(parts)
            .fold((u32::MAX, 0_u32), |(low, high), job| {
                (low.min(job.cost), high.max(job.cost))
            });
        if current.1 != planned.1
            || current.1 == 0
            || max_cost > min_cost.saturating_add(max_cost / 5).saturating_add(32)
        {
            *current = planned;
        }
    }

    fn queue_air_missions(&mut self) {
        self.jobs.air_missions = Some(queue!(
            self,
            acquisition::Job::AirMissions(self.frame.extended.take_air_missions_request(
                &self.countries,
                self.shared.base,
                self.state,
                unsafe { self.shared.mission_store.lend() },
            ))
        ));
    }

    #[inline(never)]
    fn finish_divisions(&mut self) {
        let (mut request, report, failure) =
            completed!(self, queued(&mut self.jobs.divisions), Divisions);
        self.reports.divisions = report;
        let failure = self.failures.division_inputs.or(failure).or((!report.raw_ok)
            .then_some("division owned acquisition could not complete"));
        self.failures.divisions = failure;
        let began = qpc();
        request
            .payload
            .supply_sources(&mut self.frame.extended, failure);
        self.reports.divisions.copy_ticks[0] += elapsed(began);
        if request.context.details_active && failure.is_none() {
            let (sources, outcome, details) = request.payload.take_details_work();
            self.jobs.division_details = Some(queue!(
                self,
                acquisition::Job::DivisionDetails(acquisition::DivisionDetailsRequest {
                    workers: Default::default(),
                    countries: engine_allocation::SharedBox::clone(&self.countries),
                    base: request.context.base,
                    sources,
                    outcome,
                    capacities: request.context.detail_capacities,
                    details,
                })
            ));
        }
        self.payloads.divisions_payload = Some(request.payload);
        self.frame.extended.set_divisions_raw_mode(true);
        self.jobs.army_icons = Some(queue!(
            self,
            acquisition::Job::ArmyIcons(
                self.frame.extended.take_army_icons_request(self.shared.base)
            )
        ));
        self.frame.table_ns[6] = self
            .shared
            .ns(self.reports.divisions.copy_ticks[0] as i64);
        self.done.divisions = true;
    }

    #[inline(never)]
    fn finish_verdicts(&mut self) {
        if let Some(pending) = self.jobs.radar.take() {
            let (request, report, failure) = completed!(self, pending, Radar);
            self.reports.radar = report;
            self.failures.radar = keep_copy(
                request.payload,
                report.raw_ok,
                failure,
                "Radar owned acquisition could not complete",
                &mut self.payloads.radar_payload,
                decode::recycle_radar_job,
            );
        }
        self.join_players();
        if let Some(pending) = self.jobs.air_stats.take() {
            let (request, report, failure) = completed!(self, pending, AirStats);
            self.reports.air_stats = report;
            self.failures.air_stats = keep_copy(
                request.payload,
                report.raw_ok,
                failure,
                "AirStats owned acquisition could not complete",
                &mut self.payloads.air_stats_payload,
                decode::recycle_air_stats_job,
            );
            self.air_stats_joined = true;
        }
        if self.jobs.air_missions.is_none() {
            self.install_air_verdicts();
        }
        self.done.verdicts = true;
    }

    #[inline(never)]
    fn join_players(&mut self) {
        let (request, report, failure) =
            completed!(self, queued(&mut self.jobs.players), Players);
        self.reports.players = report;
        // SAFETY: The admitted frame owner just settled this hour's player job.
        *unsafe { self.frame.map.players_raw_mode_mut() } = true;
        self.failures.players = keep_copy(
            request.payload,
            report.raw_ok,
            failure,
            "Players owned acquisition could not complete",
            &mut self.payloads.players_payload,
            decode::recycle_players_job,
        );
    }

    fn install_air_verdicts(&mut self) {
        if std::mem::replace(&mut self.air_verdicts_installed, true) {
            return;
        }
        if self.air_stats_joined {
            self.frame.extended.air_stats_pilot().stats_raw_mode = true;
        }
        self.frame.extended.air_bases_pilot().bases_raw_mode = true;
    }

    #[inline(never)]
    fn finish_stitch(&mut self) {
        let (mut request, report, failure) =
            completed!(self, queued(&mut self.jobs.stitch), OrdersStitch);
        debug_assert!(!report.contained_panic && failure.is_none());
        self.plan_fronts(&mut request);
        let mut retained = Some(acquisition::Job::ChildFronts(request));
        self.stitched_orders = Some(
            self.batch
                .park(&mut retained)
                .expect("stitched order loan slot"),
        );
    }

    fn plan_fronts(&mut self, request: &mut acquisition::OrdersRequest) {
        unsafe { end_order_parts(self.shared, &request.orders) };
        if self.schedule.fronts {
            self.jobs.fronts = Some(queue!(
                self,
                acquisition::Job::Fronts(acquisition::FrontsRequest {
                    base: self.shared.base,
                    fronts: request.plans.take_fronts(),
                })
            ));
        }
    }

    #[inline(never)]
    fn finish_naval(&mut self) {
        let (mut request, mut report, failure) =
            completed!(self, queued(&mut self.jobs.naval), Naval);
        let (install_ticks, stands) = request
            .payload
            .install_wings_after(self.payloads.air_wing_payload.as_mut().map(wing_memberships));
        self.costs.naval_install_ticks += install_ticks;
        let install_ticks = self.costs.naval_install_ticks;
        if !stands {
            report = Default::default();
        }
        let failure = failure
            .or((!report.raw_ok).then_some("Naval owned acquisition could not complete"));
        if report.raw_ok {
            report.copy_ticks[0] += install_ticks;
        }
        if let Some(wings) = self.payloads.air_wing_payload.as_mut() {
            report.copy_ticks[0] += wings.membership_ticks;
            self.reports.air_wing.copy_ticks[0] +=
            // SAFETY: This is the completed air job being restored to its original frame once.
            unsafe { self.frame.map.install_owned_air(owned_air_wings(wings)) };
        }
        self.reports.naval = report;
        self.frame.extended.naval_pilot().raw_mode = true;
        let mut orders = self.take_stitched_orders();
        self.failures.naval = failure;
        if failure.is_none() {
            orders.group_source = Some(request.payload);
        } else {
            decode::recycle_naval_job(request.payload);
        }
        self.jobs.child_fronts = Some(queue!(self, acquisition::Job::ChildFronts(orders)));
        self.done.naval = true;
    }

    #[inline(never)]
    fn take_stitched_orders(&mut self) -> acquisition::OrdersRequest {
        if let Some(parked) = self.stitched_orders.take() {
            let acquisition::Job::ChildFronts(request) =
                self.batch.unpark(parked).expect("parked stitched orders")
            else {
                unreachable!("stitched orders retain their child-front request")
            };
            return request;
        }
        let (mut request, report, failure) =
            completed!(self, queued(&mut self.jobs.stitch), OrdersStitch);
        settle_stitch(
            &self.batch,
            &mut request,
            report,
            failure,
            self.stitch_failure
                .admissible
                .expect("pre-Naval admission"),
        );
        self.plan_fronts(&mut request);
        request
    }

    #[inline(never)]
    fn finish_map(&mut self) {
        let (base, state) = (self.shared.base, self.state);
        if let Some(reason) = self.failures.air_wings {
            self.frame.map.fail_air_capture(reason);
        }
        let (request, report, failure) =
            completed!(self, queued(&mut self.jobs.combats), MapCombats);
        let progress =
            // SAFETY: The admitted hour is settling its own combat request in the originating frame.
            unsafe { self.frame.map.restore_combat_request(request, report, failure) };
        self.frame
            .extended
            .restore_combat_progress(progress, report.progress_ticks);
        let cached = self.countries.view(self.memory);
        self.costs.map_ticks =
            // SAFETY: The admitted hour or isolated fixture owns this map, its own extended combat
            // buffers and the corresponding game image.
            unsafe {
                self.frame.map.sample(
                    &cached,
                    base,
                    state,
                    &mut self.frame.extended.sources(&cached, base),
                )
            };
        if self.jobs.air_missions.is_none() {
            self.queue_air_missions();
        }
        self.done.map = true;
    }

    #[inline(never)]
    fn finish_child_fronts(&mut self) {
        let (mut request, _, failure) =
            completed!(self, queued(&mut self.jobs.child_fronts), ChildFronts);
        self.payloads.naval_payload = request.group_source.take();
        if failure.is_some() {
            request.plans.fail_child_fronts();
        }
        self.frame.extended.restore_orders_request(
            request,
            true,
            &mut self.frame.map.orders,
        );
        self.costs.orders_ns = self.shared.ns(self.frame.map.orders.ticks as i64);
        self.done.child_fronts = true;
    }

    fn finish_army_icons(&mut self) {
        let (request, _, failure) =
            completed!(self, queued(&mut self.jobs.army_icons), ArmyIcons);
        self.frame
            .extended
            .restore_army_icons_request(request, failure.is_none());
        self.done.icons = true;
    }

    #[inline(never)]
    fn finish_missions(&mut self) {
        let shared = self.shared;
        let (mut scores_rails, _, scores_rails_failure) =
            completed!(self, queued(&mut self.jobs.scores_rails), ScoresRails);
        let (rails, _, rails_failure) = completed!(self, queued(&mut self.jobs.rails), Rails);
        scores_rails.restore_rails(rails, rails_failure.is_none());
        let (missions, _, missions_failure) =
            completed!(self, queued(&mut self.jobs.air_missions), AirMissions);
        if let Some(store) = self
            .frame
            .extended
            .restore_air_missions_request(missions, missions_failure.is_none())
        {
            // SAFETY: the AirMissions job has joined; no worker retains this store.
            unsafe {
                shared
                    .mission_store
                    .give_back(&shared.pool_bytes, store.allocated_bytes(), store)
            };
        }
        self.install_air_verdicts();
        if let Some(pending) = self.jobs.air_supply.take() {
            let (request, _, failure) = completed!(self, pending, AirSupply);
            self.frame
                .extended
                .restore_air_supply_request(request, failure.is_none());
        }
        let (air_scores, rail_store) = self
            .frame
            .extended
            .restore_scores_rails_request(scores_rails, scores_rails_failure.is_none());
        // SAFETY: the ScoresRails job has joined; no worker retains these stores.
        unsafe {
            shared.raid_air_scores.give_back(
                &shared.pool_bytes,
                air_scores.allocated_bytes(),
                air_scores,
            );
            if let Some(store) = rail_store {
                shared
                    .rail_store
                    .give_back(&shared.pool_bytes, store.allocated_bytes(), store);
            }
        }
        self.done.missions = true;
    }

    fn queue_late(&mut self) {
        let (base, state, hour, force_full) = self.at();
        self.jobs.late = Some(queue!(
            self,
            acquisition::Job::Late(self.frame.extended.take_late_request(
                &self.countries,
                &mut self.frame.map.orders,
                true,
                base,
                state,
                hour,
                force_full,
            ))
        ));
        if self.frame.extended.air_histories_all_quiet() {
            self.frame.extended.stage_air_histories_inline(
                self.memory,
                &self.countries,
                base,
                state,
            );
            return;
        }
        for part in 0..AIR_HISTORY_PARTS {
            self.jobs.air_histories[part] = Some(queue!(
                self,
                acquisition::Job::AirHistories(self.frame.extended.take_air_histories_request(
                    &self.countries,
                    base,
                    state,
                    part,
                ))
            ));
        }
    }

    fn join_final_sources(&mut self) {
        self.join_intel_residual();
        self.join_capitulation();
        self.join_session();
        self.join_relations();
        if let Some(pending) = self.jobs.economy.take() {
            let (request, report, failure) = completed!(self, pending, Economy);
            self.reports.economy = report;
            self.failures.economy = failure;
            settle_economy(
                self.frame.extended.economy_rest_pilot(),
                request,
                &mut self.reports.economy,
                failure,
                &mut self.payloads.economy_rest_payload,
            );
        }
    }

    #[inline(never)]
    fn join_intel_residual(&mut self) {
        let shared = self.shared;
        let (mut request, mut report) =
            collected!(self, queued(&mut self.jobs.intel_residual), IntelResidual);
        let (aux, _, aux_failure) = completed!(
            self,
            queued(&mut self.jobs.intel_residual_aux),
            IntelResidualAux
        );
        let aux_ticks = request.restore_aux(aux, aux_failure.is_none());
        if let Ok(report) = report.as_mut() {
            for (total, extra) in report.ticks.iter_mut().zip(aux_ticks) {
                *total += extra;
            }
        }
        if let Some(store) = self
            .frame
            .extended
            .restore_intel_residual_request(request, report)
        {
            // SAFETY: the IntelResidual job has joined; no worker retains this store.
            unsafe {
                shared.script_flag_store.give_back(
                    &shared.pool_bytes,
                    store.allocated_bytes(),
                    store,
                )
            };
        }
    }

    #[inline(never)]
    fn join_capitulation(&mut self) {
        let (request, report, failure) =
            completed!(self, queued(&mut self.jobs.capitulation), Capitulation);
        self.reports.capitulation = report;
        self.frame
            .extended
            .capitulation_pilot()
            .capitulation_raw_mode = true;
        self.failures.capitulation = keep_copy(
            request.payload,
            report.raw_ok,
            failure,
            "Capitulation owned acquisition could not complete",
            &mut self.payloads.capitulation_payload,
            decode::recycle_capitulation_job,
        );
    }

    #[inline(never)]
    fn join_session(&mut self) {
        let Some(pending) = self.jobs.session.take() else {
            return;
        };
        let (request, report, failure) = completed!(self, pending, Session);
        self.reports.session = report;
        self.frame.extended.session_pilot().raw_mode = true;
        self.failures.session = keep_copy(
            request.payload,
            report.raw_ok,
            failure,
            "Session owned acquisition could not complete",
            &mut self.payloads.session_payload,
            decode::recycle_session_job,
        );
    }

    #[inline(never)]
    fn join_relations(&mut self) {
        let Some(pending) = self.jobs.relations.take() else {
            return;
        };
        let (request, report, failure) = completed!(self, pending, Relations);
        let failure = failure.or((!report.raw_ok)
            .then_some("Relations original acquisition could not complete"));
        let (fingerprints, payload) = self
            .frame
            .extended
            .relations_pilot()
            .join_relations(request.payload, report, failure);
        if let Some(store) = fingerprints {
            unsafe { return_slice_store(self.shared, slicing::RELATIONS, store) };
        }
        self.reports.relations = report;
        self.failures.relations = failure;
        match payload {
            Ok(payload) => self.payloads.relations_payload = Some(payload),
            Err(payload) => decode::recycle_relations_job(payload),
        }
    }

    #[inline(never)]
    fn finish_final_inputs(&mut self) {
        let (dispatched, request) = self.final_inputs.take();
        if let Some(request) = request {
            self.frame.extended.return_final_inputs_request(request);
        }
        if !self.done.final_sources {
            self.join_final_sources();
        }
        for part in 1..CHARACTER_PARTS {
            self.join_characters(part);
        }
        self.jobs.final_inputs = Some(match dispatched {
            Some(pending) => {
                PendingAcquisition::adopted(self.batch.adopt_presentation_ticket(pending))
            }
            None => {
                let context = self.intel_context();
                self.frame.extended.settle_intel_residual(context);
                let request = self.take_final_inputs();
                queue!(self, acquisition::Job::FinalInputs(request))
            }
        });
    }
}
