use super::*;
use std::sync::Weak;

pub struct Request {
    pub base: usize,
    pub(crate) part: Work,
}
pub enum Work {
    Variant(production::VariantPart),
    #[cfg(test)]
    Probe(Arc<std::sync::atomic::AtomicUsize>),
    Context(production::DesignContextPart),
    Setup(production::ColdSetupPart),
    Snapshots(production::SnapshotPart),
    Storage {
        part: production::ColdStorage,
        workers: Dispatch,
    },
    Technology(governance::TechnologyPart),
    Focus(governance::FocusPart),
    DelayedCensus(governance::DelayedCensusPart),
    CountryIntel {
        part: Box<intel::CountryIntelPart>,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    NetworkAux {
        part: Box<intel::NetworkAuxPart>,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    ProductionRestChunk(production::ProductionRestChunk),
    ConstructionRestPart {
        part: construction::ConstructionRestPart,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    RaidTempWeights {
        part: Box<crate::extended::resource_map::TempWeightsPart>,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    RaidRegional {
        part: Box<crate::extended::resource_map::RegionalPart>,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    Projects {
        part: projects::ProjectPart,
        game_state: usize,
        countries: Option<engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>>,
    },
    Stability {
        part: collector_stability::country_stability::StabilityPart,
        game_state: usize,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    TemplateWalk(collector_division_templates::extended::division_templates::WalkPart),
    Variables(intel::VariableShard),
    NaviesBegin(Box<super::NaviesBeginPart>),
    SupplyTrainsNodesAux(Box<super::SupplyTrainsNodesAuxPart>),
    SupplyTrainsTrains(Box<super::SupplyTrainsTrainsPart>),
    MovementLand {
        part: Box<division_presentation::MovementLandWork>,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
        inputs: Option<
            engine_allocation::SharedBox<collector_divisions::division_census::UnitInputs>,
        >,
    },
    MovementDigIn {
        part: Box<division_presentation::MovementDigInWork>,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
        inputs: Option<
            engine_allocation::SharedBox<collector_divisions::division_census::UnitInputs>,
        >,
    },
    IndustrialOrganisations {
        part: collector_production_daily::industrial_organisations::MioPart,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    FuelDemand {
        part: collector_economy::fuel_demand::FuelWork,
        game_state: usize,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    DivisionEquipment {
        part: Box<crate::division_detail::DivisionEquipmentPart>,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    Research {
        part: governance::ResearchChunk,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    CountryIntelShard {
        part: intel::CountryIntelShard,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    ScriptFlags {
        part: Box<intel::ScriptFlagsPart>,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    AirBasesShard {
        part: Box<air::AirBasesShard>,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    RelationsShard {
        part: intel::RelationsShard,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    SlowLaneA {
        part: Box<crate::extended::SlowLaneA>,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    SlowLaneB {
        part: Box<crate::extended::SlowLaneB>,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    SlowLaneC {
        part: Box<crate::extended::SlowLaneC>,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    BuildingRefreshShard {
        part: construction::BuildingRefreshShard,
        countries: engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    },
    OccupationShard(Box<acquisition_states::OccupationShard>),
    AdvisorDefShard(Box<characters::AdvisorDefShard>),
    AdvisorModShard(Box<characters::AdvisorModShard>),
    RoleCensusShard(characters::RoleCensusShard),
}
impl Work {
    pub(super) fn role(&self) -> Role {
        match self {
            Self::Technology(_) | Self::Focus(_) | Self::DelayedCensus(_) => Role::Governance,
            Self::CountryIntel { .. }
            | Self::CountryIntelShard { .. }
            | Self::ScriptFlags { .. }
            | Self::NetworkAux { .. } => Role::IntelResidual,
            Self::AirBasesShard { .. } => Role::AirBases,
            Self::ProductionRestChunk(_) | Self::ConstructionRestPart { .. } => Role::World,
            Self::RaidTempWeights { .. } | Self::RaidRegional { .. } => Role::RaidState,
            Self::Projects { .. } => Role::GatedProjects,
            Self::Stability { .. } => Role::Stability,
            Self::TemplateWalk(_) => Role::Templates,
            Self::Variables(_) => Role::ScriptVariables,
            Self::NaviesBegin(_) => Role::OrdinaryNavies,
            Self::SupplyTrainsNodesAux(_) | Self::SupplyTrainsTrains(_) => Role::SupplyTrains,
            Self::MovementLand { .. } | Self::MovementDigIn { .. } => Role::PresentationMovement,
            Self::IndustrialOrganisations { .. } => Role::IndustrialOrganisations,
            Self::FuelDemand { .. } => Role::FuelDemand,
            Self::DivisionEquipment { .. } => Role::Divisions,
            Self::Research { .. } => Role::Research,
            Self::RelationsShard { .. } => Role::Relations,
            Self::SlowLaneA { .. } | Self::SlowLaneB { .. } | Self::SlowLaneC { .. } => Role::Slow,
            Self::BuildingRefreshShard { .. } => Role::Buildings,
            Self::OccupationShard(_) => Role::States,
            Self::AdvisorDefShard(_) | Self::AdvisorModShard(_) => Role::AdvisorRoles,
            Self::RoleCensusShard(_) => Role::Characters,
            _ => Role::Variants,
        }
    }
    pub(super) fn capture(&mut self, memory: &impl engine_native_memory::Memory, base: usize) {
        match self {
            Self::Variant(part) => part.capture(memory, base),
            Self::Variables(part) => part.capture(memory, base),
            #[cfg(test)]
            Self::Probe(calls) => {
                calls.fetch_add(1, Ordering::Relaxed);
            }
            Self::Context(part) => part.capture(memory, base),
            Self::Setup(part) => part.capture(),
            Self::Snapshots(part) => part.capture(),
            Self::Storage { part, workers } => {
                part.capture(&mut |parts| workers.setup(parts, memory, base));
            }
            Self::Technology(part) => part.capture(memory, base),
            Self::Focus(part) => part.capture(memory, base),
            Self::DelayedCensus(part) => part.capture(memory),
            Self::CountryIntel { part, countries } => {
                let cached = countries.view(memory);
                part.capture(&cached);
            }
            Self::NetworkAux { part, countries } => {
                let cached = countries.view(memory);
                part.capture(&cached);
            }
            Self::ProductionRestChunk(part) => part.capture(memory),
            Self::ConstructionRestPart { part, countries } => {
                let cached = countries.view(memory);
                part.capture(&cached);
            }
            Self::RaidTempWeights { part, countries } => {
                let cached = countries.roster_view(memory);
                part.capture(&cached);
            }
            Self::RaidRegional { part, countries } => {
                let cached = countries.roster_view(memory);
                part.capture(&cached);
            }
            Self::Projects {
                part,
                game_state,
                countries,
            } => {
                if let Some(countries) = countries {
                    let roster = countries.roster_view(memory);
                    part.capture(&roster, base, *game_state);
                } else {
                    part.capture(memory, base, *game_state);
                }
            }
            Self::Stability {
                part,
                game_state,
                countries,
            } => {
                let roster = countries.roster_view(memory);
                part.capture(&roster, base, *game_state);
            }
            Self::TemplateWalk(part) => part.capture(
                memory,
                base,
                &collector_division_templates::template_changes::Observer,
            ),
            Self::NaviesBegin(part) => part.capture(memory, base),
            Self::SupplyTrainsNodesAux(part) => part.capture(memory),
            Self::SupplyTrainsTrains(part) => part.capture(memory),
            Self::MovementLand {
                part,
                countries,
                inputs,
            } => {
                let cached = countries.roster_view(memory);
                let rows = inputs.as_deref().map_or(&[][..], |inputs| inputs.seeds());
                let len = part.outcome.len().min(rows.len());
                part.capture(&cached, base, &rows[..len]);
            }
            Self::MovementDigIn {
                part,
                countries,
                inputs,
            } => {
                let cached = countries.roster_view(memory);
                let rows = inputs.as_deref().map_or(&[][..], |inputs| inputs.seeds());
                let len = part.len.min(rows.len());
                part.capture(&cached, base, &rows[..len]);
            }
            Self::IndustrialOrganisations { part, countries } => {
                let cached = countries.roster_view(memory);
                part.capture(&cached, base);
            }
            Self::FuelDemand {
                part,
                game_state,
                countries,
            } => {
                let cached = countries.roster_view(memory);
                part.capture(&cached, base, *game_state);
            }
            Self::DivisionEquipment { part, countries } => {
                let cached = countries.view(memory);
                part.capture(&cached);
            }
            Self::Research { part, countries } => {
                let cached = countries.roster_view(memory);
                part.capture(&cached, base);
            }
            Self::CountryIntelShard { part, countries } => {
                let cached = countries.view(memory);
                part.capture(&cached);
            }
            Self::ScriptFlags { part, countries } => {
                let cached = countries.view(memory);
                part.capture(&cached);
            }
            Self::AirBasesShard { part, countries } => {
                let cached = countries.view(memory);
                part.capture(&cached);
            }
            Self::RelationsShard { part, countries } => {
                let cached = countries.view(memory);
                part.capture(&cached);
            }
            Self::SlowLaneA { part, countries } => {
                let cached = countries.roster_view(memory);
                part.capture(&cached, base);
            }
            Self::SlowLaneB { part, countries } => {
                let cached = countries.roster_view(memory);
                part.capture(&cached, base);
            }
            Self::SlowLaneC { part, countries } => {
                let cached = countries.roster_view(memory);
                part.capture(&cached, base);
            }
            Self::BuildingRefreshShard { part, countries } => {
                let cached = countries.roster_view(memory);
                part.capture(&cached);
            }
            Self::OccupationShard(part) => {
                part.capture(memory);
            }
            Self::AdvisorDefShard(part) => {
                part.capture(memory);
            }
            Self::AdvisorModShard(part) => {
                part.capture(memory);
            }
            Self::RoleCensusShard(part) => {
                part.capture(memory);
            }
        }
    }
}
#[derive(Default)]
pub struct Dispatch {
    executor: Weak<collector_workers::acquisition::Pool<Job, Report>>,
    calibration: Option<Arc<SharedCalibration>>,
    workers: usize,
    priority: u8,
}
impl Dispatch {
    pub(super) fn arm(&mut self, pool: &Pool) {
        self.executor = Arc::downgrade(&pool.executor);
        self.calibration = Some(Arc::clone(&pool.calibration));
        self.workers = pool.active_workers();
    }
    pub(super) fn arm_at(&mut self, pool: &Pool, priority: u8) {
        self.arm(pool);
        self.priority = priority;
    }
    fn fork(&self) -> Self {
        Self {
            executor: self.executor.clone(),
            calibration: self.calibration.clone(),
            workers: self.workers,
            priority: self.priority,
            ..Default::default()
        }
    }
    pub(super) fn storage_during(
        &self,
        part: production::ColdStorage,
        memory: &impl engine_native_memory::Memory,
        base: usize,
        run: &mut dyn FnMut(),
    ) {
        self.during(
            Work::Storage {
                part,
                workers: self.fork(),
            },
            memory,
            base,
            run,
        );
    }
    fn during(
        &self,
        mut work: Work,
        memory: &impl engine_native_memory::Memory,
        base: usize,
        run: &mut dyn FnMut(),
    ) {
        let lanes = self.lanes();
        let executor = self.executor.upgrade().filter(|_| lanes > 1);
        let fanout = self
            .calibration
            .as_ref()
            .and_then(|calibration| Fanout::enter(&calibration.cold_parents, lanes));
        let tickets = engine_allocation::advisory(|| engine_allocation::vec(1).ok());
        if let (Some(executor), Some(_fanout), Some(tickets)) = (executor, fanout, tickets) {
            let mut pending = Children {
                executor: &executor,
                calibration: self.calibration.as_deref().unwrap(),
                tickets: TicketList::heap(tickets),
            };
            let mut request = Some(Job::VariantPart(Request { base, part: work }));
            // SAFETY: this parent drains the storage child before returning its live lease.
            match unsafe { executor.submit_with_priority(&mut request, self.priority, true, true) } {
                Ok(ticket) => {
                    pending.tickets.push(Some(ticket));
                    run();
                    executor.run_unclaimed_child(ticket);
                    let mut completed = None;
                    executor.finish_worker_into(pending.tickets.take(0).unwrap(), &mut completed);
                    if let Some(completed) = completed {
                        account_completion(pending.calibration, &completed);
                    }
                    return;
                }
                Err(_) => {
                    let Some(Job::VariantPart(request)) = request else {
                        unreachable!()
                    };
                    work = request.part;
                }
            }
        }
        work.capture(memory, base);
        run();
    }
    pub(super) fn beside(
        &self,
        mut work: Work,
        memory: &impl engine_native_memory::Memory,
        base: usize,
        wait: collector_workers::hour_stages::Part,
        run: &mut dyn FnMut(),
    ) -> Option<Work> {
        let lanes = self.lanes();
        let executor = self.executor.upgrade().filter(|_| lanes > 1);
        let fanout = self
            .calibration
            .as_ref()
            .and_then(|calibration| Fanout::enter(&calibration.cold_parents, lanes));
        if let (Some(executor), Some(_fanout)) = (executor, fanout) {
            let mut pending = Children {
                executor: &executor,
                calibration: self.calibration.as_deref().unwrap(),
                tickets: TicketList::inline(),
            };
            let role = work.role();
            let mut request = Some(Job::VariantPart(Request { base, part: work }));
            // SAFETY: this parent drains the child before returning its live lease.
            let submitted =
                unsafe { executor.submit_with_priority(&mut request, self.priority, true, true) };
            note_dispatch(&pending.calibration.roles[role as usize], submitted.is_ok());
            match submitted {
                Ok(ticket) => {
                    pending.tickets.push(Some(ticket));
                    run();
                    let waited = collector_primitives::clock::qpc();
                    executor.run_unclaimed_child(ticket);
                    let mut completed = None;
                    executor.finish_worker_into(pending.tickets.take(0).unwrap(), &mut completed);
                    collector_workers::hour_stages::record_part(
                        wait,
                        waited,
                        collector_primitives::clock::qpc(),
                    );
                    let completed = completed?;
                    account_completion(pending.calibration, &completed);
                    return match (completed.report, completed.request) {
                        (Ok(Report::VariantPart), Job::VariantPart(request)) => Some(request.part),
                        _ => None,
                    };
                }
                Err(_) => {
                    let Some(Job::VariantPart(request)) = request else {
                        unreachable!()
                    };
                    work = request.part;
                }
            }
        }
        work.capture(memory, base);
        run();
        Some(work)
    }
    pub(super) fn beside_pair(
        &self,
        mut first: Work,
        mut second: Work,
        memory: &impl engine_native_memory::Memory,
        base: usize,
        wait: collector_workers::hour_stages::Part,
        run: &mut dyn FnMut(),
    ) -> (Option<Work>, Option<Work>) {
        let lanes = self.lanes();
        let executor = self.executor.upgrade().filter(|_| lanes > 1);
        let fanout = self
            .calibration
            .as_ref()
            .and_then(|calibration| Fanout::enter(&calibration.cold_parents, lanes));
        if let (Some(executor), Some(_fanout)) = (executor, fanout) {
            let mut pending = Children {
                executor: &executor,
                calibration: self.calibration.as_deref().unwrap(),
                tickets: TicketList::inline(),
            };
            let mut local_first = None;
            let mut local_second = None;
            #[expect(
                clippy::result_large_err,
                reason = "refused work comes back by value to run on this thread without allocating"
            )]
            let submit_one = |work: Work| -> Result<Ticket, Work> {
                let role = work.role();
                let mut request = Some(Job::VariantPart(Request { base, part: work }));
                // SAFETY: this parent drains every submitted child before returning its live lease.
                let submitted = unsafe {
                    executor.submit_with_priority(&mut request, self.priority, true, true)
                };
                note_dispatch(&pending.calibration.roles[role as usize], submitted.is_ok());
                match submitted {
                    Ok(ticket) => Ok(ticket),
                    Err(_) => {
                        let Some(Job::VariantPart(request)) = request else {
                            unreachable!()
                        };
                        Err(request.part)
                    }
                }
            };
            let t0 = match submit_one(first) {
                Ok(ticket) => {
                    let index = pending.tickets.len();
                    pending.tickets.push(Some(ticket));
                    Some(index)
                }
                Err(work) => {
                    local_first = Some(work);
                    None
                }
            };
            let t1 = match submit_one(second) {
                Ok(ticket) => {
                    let index = pending.tickets.len();
                    pending.tickets.push(Some(ticket));
                    Some(index)
                }
                Err(work) => {
                    local_second = Some(work);
                    None
                }
            };
            if let Some(mut work) = local_first {
                work.capture(memory, base);
                local_first = Some(work);
            }
            if let Some(mut work) = local_second {
                work.capture(memory, base);
                local_second = Some(work);
            }
            run();
            let waited = collector_primitives::clock::qpc();
            for ticket in pending.tickets.as_slice().iter().flatten() {
                executor.run_unclaimed_child(*ticket);
            }
            let mut collect = |slot: Option<usize>, fallback: Option<Work>| -> Option<Work> {
                let Some(index) = slot else {
                    return fallback;
                };
                let mut completed = None;
                executor.finish_worker_into(pending.tickets.take(index).unwrap(), &mut completed);
                let completed = completed?;
                account_completion(pending.calibration, &completed);
                match (completed.report, completed.request) {
                    (Ok(Report::VariantPart), Job::VariantPart(request)) => Some(request.part),
                    _ => None,
                }
            };
            let out_first = collect(t0, local_first);
            let out_second = collect(t1, local_second);
            collector_workers::hour_stages::record_part(
                wait,
                waited,
                collector_primitives::clock::qpc(),
            );
            return (out_first, out_second);
        }
        first.capture(memory, base);
        second.capture(memory, base);
        run();
        (Some(first), Some(second))
    }
    pub(super) fn beside_many(
        &self,
        mut parts: Vec<Work>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
        wait: collector_workers::hour_stages::Part,
        run: &mut dyn FnMut(),
    ) -> Option<Vec<Work>> {
        let lanes = self.lanes();
        if let Some(executor) = self.executor.upgrade().filter(|_| lanes > 1 && !parts.is_empty())
            && let Some(calibration) = self.calibration.as_deref()
            && let Some(_fanout) = Fanout::enter(&calibration.cold_parents, lanes)
        {
            let count = parts.len();
            if count <= INLINE_CHILDREN {
                let mut pending = Children {
                    executor: &executor,
                    calibration,
                    tickets: TicketList::inline(),
                };
                let mut slots = [const { None::<Work> }; INLINE_CHILDREN];
                let mut ticket_indices = [0_usize; INLINE_CHILDREN];
                let mut local_indices = [0_usize; INLINE_CHILDREN];
                let mut local_len = 0_usize;
                for (index, work) in parts.drain(..).enumerate() {
                    let role = work.role();
                    let mut request = Some(Job::VariantPart(Request { base, part: work }));
                    // SAFETY: this parent drains every submitted child before returning its live lease.
                    let submitted = unsafe {
                        executor.submit_with_priority(&mut request, self.priority, true, true)
                    };
                    note_dispatch(&pending.calibration.roles[role as usize], submitted.is_ok());
                    match submitted {
                        Ok(ticket) => {
                            let ti = pending.tickets.len();
                            pending.tickets.push(Some(ticket));
                            ticket_indices[ti] = index;
                        }
                        Err(_) => {
                            let Some(Job::VariantPart(request)) = request else {
                                unreachable!()
                            };
                            slots[index] = Some(request.part);
                            local_indices[local_len] = index;
                            local_len += 1;
                        }
                    }
                }
                for &index in &local_indices[..local_len] {
                    slots[index].as_mut().unwrap().capture(memory, base);
                }
                run();
                let waited = collector_primitives::clock::qpc();
                for ticket in pending.tickets.as_slice().iter().flatten() {
                    executor.run_unclaimed_child(*ticket);
                }
                let mut ok = true;
                for i in 0..pending.tickets.len() {
                    let mut completed = None;
                    executor.finish_worker_into(pending.tickets.take(i).unwrap(), &mut completed);
                    let Some(completed) = completed else {
                        ok = false;
                        continue;
                    };
                    account_completion(pending.calibration, &completed);
                    match (completed.report, completed.request) {
                        (Ok(Report::VariantPart), Job::VariantPart(request)) => {
                            slots[ticket_indices[i]] = Some(request.part);
                        }
                        _ => ok = false,
                    }
                }
                collector_workers::hour_stages::record_part(
                    wait,
                    waited,
                    collector_primitives::clock::qpc(),
                );
                if !ok {
                    return None;
                }
                for slot in &mut slots[..count] {
                    parts.push(slot.take()?);
                }
                return Some(parts);
            }
            let prepared = engine_allocation::advisory(|| {
                let tickets = engine_allocation::vec(count)?;
                let mut slots: Vec<Option<Work>> = engine_allocation::vec(count)?;
                slots.resize_with(count, || None);
                let ticket_indices: Vec<usize> = engine_allocation::vec(count)?;
                let local_indices: Vec<usize> = engine_allocation::vec(count)?;
                Ok::<_, std::io::Error>((tickets, slots, ticket_indices, local_indices))
            });
            if let Ok((tickets, mut slots, mut ticket_indices, mut local_indices)) = prepared {
                let mut pending = Children {
                    executor: &executor,
                    calibration,
                    tickets: TicketList::heap(tickets),
                };
                for (index, work) in parts.drain(..).enumerate() {
                    let role = work.role();
                    let mut request = Some(Job::VariantPart(Request { base, part: work }));
                    // SAFETY: this parent drains every submitted child before returning its live lease.
                    let submitted = unsafe {
                        executor.submit_with_priority(&mut request, self.priority, true, true)
                    };
                    note_dispatch(&pending.calibration.roles[role as usize], submitted.is_ok());
                    match submitted {
                        Ok(ticket) => {
                            pending.tickets.push(Some(ticket));
                            ticket_indices.push(index);
                        }
                        Err(_) => {
                            let Some(Job::VariantPart(request)) = request else {
                                unreachable!()
                            };
                            slots[index] = Some(request.part);
                            local_indices.push(index);
                        }
                    }
                }
                for index in local_indices {
                    slots[index].as_mut().unwrap().capture(memory, base);
                }
                run();
                let waited = collector_primitives::clock::qpc();
                for ticket in pending.tickets.as_slice().iter().flatten() {
                    executor.run_unclaimed_child(*ticket);
                }
                let mut ok = true;
                for i in 0..pending.tickets.len() {
                    let mut completed = None;
                    executor.finish_worker_into(pending.tickets.take(i).unwrap(), &mut completed);
                    let Some(completed) = completed else {
                        ok = false;
                        continue;
                    };
                    account_completion(pending.calibration, &completed);
                    match (completed.report, completed.request) {
                        (Ok(Report::VariantPart), Job::VariantPart(request)) => {
                            slots[ticket_indices[i]] = Some(request.part);
                        }
                        _ => ok = false,
                    }
                }
                collector_workers::hour_stages::record_part(
                    wait,
                    waited,
                    collector_primitives::clock::qpc(),
                );
                if !ok {
                    return None;
                }
                for slot in slots {
                    parts.push(slot?);
                }
                return Some(parts);
            }
        }
        for part in &mut parts {
            part.capture(memory, base);
        }
        run();
        Some(parts)
    }
    pub fn lanes(&self) -> usize {
        self.workers.max(1)
    }
    #[cfg(test)]
    pub fn priority(&self) -> u8 {
        self.priority
    }
    pub(super) fn acquire(
        &self,
        parts: Vec<production::VariantPart>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
    ) -> Result<Vec<production::VariantPart>, &'static str> {
        let parts = engine_allocation::collect_vec(parts.into_iter().map(Work::Variant))
            .map_err(|_| "variant worker request allocation failed")?;
        let parts = self.acquire_work(parts, memory, base)?;
        let mut output = engine_allocation::vec(parts.len())
            .map_err(|_| "variant worker result allocation failed")?;
        for part in parts {
            let Work::Variant(part) = part else {
                return Err("variant worker returned another family");
            };
            output.push(part);
        }
        Ok(output)
    }
    pub(super) fn context(
        &self,
        parts: Vec<production::DesignContextPart>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
    ) -> Result<Vec<production::DesignContextPart>, &'static str> {
        let parts = engine_allocation::collect_vec(parts.into_iter().map(Work::Context))
            .map_err(|_| "design context worker request allocation failed")?;
        let parts = self.acquire_work(parts, memory, base)?;
        let mut output = engine_allocation::vec(parts.len())
            .map_err(|_| "design context worker result allocation failed")?;
        for part in parts {
            let Work::Context(part) = part else {
                return Err("design context worker returned another family");
            };
            output.push(part);
        }
        Ok(output)
    }
    pub(super) fn technologies(
        &self,
        parts: Vec<governance::TechnologyPart>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
    ) -> Result<Vec<governance::TechnologyPart>, &'static str> {
        let parts = engine_allocation::collect_vec(parts.into_iter().map(Work::Technology))
            .map_err(|_| "technology worker allocation failed")?;
        let parts = self.acquire_work(parts, memory, base)?;
        engine_allocation::collect_vec(parts.into_iter().map(|part| {
            let Work::Technology(part) = part else {
                unreachable!()
            };
            part
        }))
        .map_err(|_| "technology worker result allocation failed")
    }
    pub(super) fn focuses(
        &self,
        parts: Vec<governance::FocusPart>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
    ) -> Result<Vec<governance::FocusPart>, &'static str> {
        let parts = engine_allocation::collect_vec(parts.into_iter().map(Work::Focus))
            .map_err(|_| "focus worker allocation failed")?;
        let parts = self.acquire_work(parts, memory, base)?;
        engine_allocation::collect_vec(parts.into_iter().map(|part| {
            let Work::Focus(part) = part else {
                unreachable!()
            };
            part
        }))
        .map_err(|_| "focus worker result allocation failed")
    }
    pub(super) fn delayed_census(
        &self,
        mut parts: Vec<governance::DelayedCensusPart>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
    ) -> Result<Vec<governance::DelayedCensusPart>, &'static str> {
        let prepared = engine_allocation::advisory(|| {
            let work = engine_allocation::vec(parts.len())?;
            let out = engine_allocation::vec(parts.len())?;
            Ok::<_, std::io::Error>((work, out))
        });
        let Ok((mut work, mut out)) = prepared else {
            for part in &mut parts {
                part.capture(memory);
            }
            return Ok(parts);
        };
        for part in parts {
            work.push(Work::DelayedCensus(part));
        }
        let completed = self.acquire_work(work, memory, base)?;
        for part in completed {
            let Work::DelayedCensus(part) = part else {
                unreachable!()
            };
            out.push(part);
        }
        Ok(out)
    }
    pub(super) fn research(
        &self,
        parts: Vec<governance::ResearchChunk>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
        countries: &engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    ) -> Result<Vec<governance::ResearchChunk>, &'static str> {
        let parts = engine_allocation::collect_vec(parts.into_iter().map(|part| Work::Research {
            part,
            countries: engine_allocation::SharedBox::clone(countries),
        }))
        .map_err(|_| "research worker allocation failed")?;
        let parts = self.acquire_work(parts, memory, base)?;
        engine_allocation::collect_vec(parts.into_iter().map(|part| {
            let Work::Research { part, .. } = part else {
                unreachable!()
            };
            part
        }))
        .map_err(|_| "research worker result allocation failed")
    }
    pub(super) fn production_rest(
        &self,
        parts: Vec<production::ProductionRestChunk>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
    ) -> Result<Vec<production::ProductionRestChunk>, &'static str> {
        let parts =
            engine_allocation::collect_vec(parts.into_iter().map(Work::ProductionRestChunk))
                .map_err(|_| "production rest worker allocation failed")?;
        let parts = self.acquire_work(parts, memory, base)?;
        engine_allocation::collect_vec(parts.into_iter().map(|part| {
            let Work::ProductionRestChunk(part) = part else {
                unreachable!()
            };
            part
        }))
        .map_err(|_| "production rest worker result allocation failed")
    }
    pub(super) fn construction_rest(
        &self,
        parts: Vec<construction::ConstructionRestPart>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
        countries: &engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    ) -> Result<Vec<construction::ConstructionRestPart>, &'static str> {
        let parts = engine_allocation::collect_vec(parts.into_iter().map(|part| {
            Work::ConstructionRestPart {
                part,
                countries: engine_allocation::SharedBox::clone(countries),
            }
        }))
        .map_err(|_| "construction rest worker allocation failed")?;
        let parts = self.acquire_work(parts, memory, base)?;
        engine_allocation::collect_vec(parts.into_iter().map(|part| {
            let Work::ConstructionRestPart { part, .. } = part else {
                unreachable!()
            };
            part
        }))
        .map_err(|_| "construction rest worker result allocation failed")
    }
    pub(super) fn projects(
        &self,
        parts: Vec<projects::ProjectPart>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
        game_state: usize,
        countries: Option<engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>>,
    ) -> Result<Vec<projects::ProjectPart>, &'static str> {
        let parts = engine_allocation::collect_vec(parts.into_iter().map(|part| Work::Projects {
            part,
            game_state,
            countries: countries.clone(),
        }))
        .map_err(|_| "project worker allocation failed")?;
        let parts = self.acquire_work(parts, memory, base)?;
        engine_allocation::collect_vec(parts.into_iter().map(|part| {
            let Work::Projects { part, .. } = part else {
                unreachable!()
            };
            part
        }))
        .map_err(|_| "project worker result allocation failed")
    }
    pub(super) fn stability(
        &self,
        parts: Vec<collector_stability::country_stability::StabilityPart>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
        game_state: usize,
        countries: &engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    ) -> Result<Vec<collector_stability::country_stability::StabilityPart>, &'static str> {
        let parts = engine_allocation::collect_vec(parts.into_iter().map(|part| Work::Stability {
            part,
            game_state,
            countries: engine_allocation::SharedBox::clone(countries),
        }))
        .map_err(|_| "stability worker allocation failed")?;
        let parts = self.acquire_work(parts, memory, base)?;
        engine_allocation::collect_vec(parts.into_iter().map(|part| {
            let Work::Stability { part, .. } = part else {
                unreachable!()
            };
            part
        }))
        .map_err(|_| "stability worker result allocation failed")
    }
    pub(super) fn fuel_demand(
        &self,
        mut parts: Vec<collector_economy::fuel_demand::FuelWork>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
        game_state: usize,
        countries: &engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    ) -> Result<Vec<collector_economy::fuel_demand::FuelWork>, &'static str> {
        let prepared = engine_allocation::advisory(|| {
            let work = engine_allocation::vec(parts.len())?;
            let out = engine_allocation::vec(parts.len())?;
            Ok::<_, std::io::Error>((work, out))
        });
        let Ok((mut work, mut out)) = prepared else {
            let cached = countries.roster_view(memory);
            for part in &mut parts {
                part.capture(&cached, base, game_state);
            }
            return Ok(parts);
        };
        for part in parts {
            work.push(Work::FuelDemand {
                part,
                game_state,
                countries: engine_allocation::SharedBox::clone(countries),
            });
        }
        let completed = self.acquire_work(work, memory, base)?;
        for part in completed {
            let Work::FuelDemand { part, .. } = part else {
                unreachable!()
            };
            out.push(part);
        }
        Ok(out)
    }
    pub(super) fn variables(
        &self,
        mut parts: Vec<intel::VariableShard>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
    ) -> Option<Vec<intel::VariableShard>> {
        let mut work = engine_allocation::advisory(|| engine_allocation::vec(parts.len())).ok()?;
        work.extend(parts.drain(..).map(Work::Variables));
        let completed = self.acquire_work(work, memory, base).ok()?;
        for work in completed {
            let Work::Variables(part) = work else { unreachable!() };
            parts.push(part);
        }
        Some(parts)
    }
    pub(crate) fn template_walk(
        &self,
        parts: Vec<collector_division_templates::extended::division_templates::WalkPart>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
    ) -> Result<
        Vec<collector_division_templates::extended::division_templates::WalkPart>,
        &'static str,
    > {
        let parts = engine_allocation::collect_vec(parts.into_iter().map(Work::TemplateWalk))
            .map_err(|_| "template walk worker allocation failed")?;
        let parts = self.acquire_work(parts, memory, base)?;
        engine_allocation::collect_vec(parts.into_iter().map(|part| {
            let Work::TemplateWalk(part) = part else {
                unreachable!()
            };
            part
        }))
        .map_err(|_| "template walk worker result allocation failed")
    }
    pub(super) fn snapshots(
        &self,
        parts: Vec<production::SnapshotPart>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
    ) -> Result<Vec<production::SnapshotPart>, &'static str> {
        if self.workers < 2 || self.executor.upgrade().is_none() {
            return Err("variant snapshot lanes unavailable");
        }
        let parts = engine_allocation::collect_vec(parts.into_iter().map(Work::Snapshots))
            .map_err(|_| "variant snapshot worker allocation failed")?;
        let parts = self.acquire_work(parts, memory, base)?;
        engine_allocation::collect_vec(parts.into_iter().map(|part| {
            let Work::Snapshots(part) = part else {
                unreachable!()
            };
            part
        }))
        .map_err(|_| "variant snapshot worker result allocation failed")
    }
    pub(super) fn industrial_organisations(
        &self,
        parts: Vec<collector_production_daily::industrial_organisations::MioPart>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
        countries: &engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>,
    ) -> Result<Vec<collector_production_daily::industrial_organisations::MioPart>, &'static str> {
        let parts = engine_allocation::collect_vec(parts.into_iter().map(|part| {
            Work::IndustrialOrganisations {
                part,
                countries: engine_allocation::SharedBox::clone(countries),
            }
        }))
        .map_err(|_| "industrial organisations worker allocation failed")?;
        let parts = self.acquire_work(parts, memory, base)?;
        engine_allocation::collect_vec(parts.into_iter().map(|part| {
            let Work::IndustrialOrganisations { part, .. } = part else {
                unreachable!()
            };
            part
        }))
        .map_err(|_| "industrial organisations worker result allocation failed")
    }
    pub(super) fn setup(
        &self,
        parts: Vec<production::ColdSetupPart>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
    ) -> Result<Vec<production::ColdSetupPart>, &'static str> {
        let parts = engine_allocation::collect_vec(parts.into_iter().map(Work::Setup))
            .map_err(|_| "cold setup worker allocation failed")?;
        let parts = self.acquire_work(parts, memory, base)?;
        engine_allocation::collect_vec(parts.into_iter().map(|part| {
            let Work::Setup(part) = part else {
                unreachable!()
            };
            part
        }))
        .map_err(|_| "cold setup worker result allocation failed")
    }
    fn acquire_work(
        &self,
        parts: Vec<Work>,
        memory: &impl engine_native_memory::Memory,
        base: usize,
    ) -> Result<Vec<Work>, &'static str> {
        let lanes = self.lanes();
        let Some(executor) = self.executor.upgrade().filter(|_| lanes > 1) else {
            let mut parts = parts;
            for part in &mut parts {
                part.capture(memory, base);
            }
            return Ok(parts);
        };
        let calibration = self.calibration.as_deref().unwrap();
        let Some(_fanout) = Fanout::enter(&calibration.cold_parents, lanes) else {
            let mut parts = parts;
            for part in &mut parts {
                part.capture(memory, base);
            }
            return Ok(parts);
        };
        let count = parts.len();
        let mut parts = parts;
        if count <= INLINE_CHILDREN {
            let mut pending = Children {
                executor: &executor,
                calibration,
                tickets: TicketList::inline(),
            };
            let mut slots = [const { None::<Work> }; INLINE_CHILDREN];
            let mut ticket_indices = [0_usize; INLINE_CHILDREN];
            let mut iter = parts.drain(..).enumerate();
            let local = iter.next();
            let mut failure = None;
            for (index, part) in iter {
                let role = part.role();
                let mut request = Some(Job::VariantPart(Request { base, part }));
                // SAFETY: the worker parent drains every child before returning its live lease.
                let submitted =
                    unsafe { executor.submit_with_priority(&mut request, self.priority, true, true) };
                note_dispatch(&pending.calibration.roles[role as usize], submitted.is_ok());
                match submitted {
                    Ok(ticket) => {
                        let ti = pending.tickets.len();
                        pending.tickets.push(Some(ticket));
                        ticket_indices[ti] = index;
                    }
                    Err(SubmitError::Full) => {
                        let Some(Job::VariantPart(mut request)) = request else {
                            unreachable!()
                        };
                        request.part.capture(memory, base);
                        slots[index] = Some(request.part);
                    }
                    Err(_) => failure = Some("variant partition admission stopped before reading"),
                }
            }
            if failure.is_none()
                && let Some((index, mut local)) = local
            {
                local.capture(memory, base);
                slots[index] = Some(local);
            }
            for ticket in pending.tickets.as_slice().iter().flatten() {
                executor.run_unclaimed_child(*ticket);
            }
            for index in 0..pending.tickets.len() {
                let ticket = pending.tickets.take(index).unwrap();
                let mut completed = None;
                executor.finish_worker_into(ticket, &mut completed);
                let Some(completed) = completed else {
                    failure = Some("variant partition completion missing");
                    continue;
                };
                account_completion(pending.calibration, &completed);
                match completed.report {
                    Ok(Report::VariantPart) => {
                        let Job::VariantPart(request) = completed.request else {
                            unreachable!()
                        };
                        slots[ticket_indices[index]] = Some(request.part);
                    }
                    Err(Failure::Panicked) => failure = Some("variant partition acquisition panicked"),
                    _ => failure = Some("variant partition acquisition stopped before reading"),
                }
            }
            if let Some(reason) = failure {
                return Err(reason);
            }
            for slot in &mut slots[..count] {
                let Some(part) = slot.take() else {
                    return Err("variant partition completion missing");
                };
                parts.push(part);
            }
            return Ok(parts);
        }
        let prepared = engine_allocation::advisory(|| {
            let tickets = engine_allocation::vec(count)?;
            let ticket_indices = engine_allocation::vec(count)?;
            let mut slots: Vec<Option<Work>> = engine_allocation::vec(count)?;
            for _ in 0..count {
                slots.push(None);
            }
            Ok::<_, std::io::Error>((tickets, ticket_indices, slots))
        });
        let Ok((tickets, mut ticket_indices, mut slots)) = prepared else {
            for part in &mut parts {
                part.capture(memory, base);
            }
            return Ok(parts);
        };
        let mut pending = Children {
            executor: &executor,
            calibration,
            tickets: TicketList::heap(tickets),
        };
        let mut iter = parts.drain(..).enumerate();
        let local = iter.next();
        let mut failure = None;
        for (index, part) in iter {
            let role = part.role();
            let mut request = Some(Job::VariantPart(Request { base, part }));
            // SAFETY: the worker parent drains every child before returning its live lease.
            let submitted =
                unsafe { executor.submit_with_priority(&mut request, self.priority, true, true) };
            note_dispatch(&pending.calibration.roles[role as usize], submitted.is_ok());
            match submitted {
                Ok(ticket) => {
                    pending.tickets.push(Some(ticket));
                    ticket_indices.push(index);
                }
                Err(SubmitError::Full) => {
                    let Some(Job::VariantPart(mut request)) = request else {
                        unreachable!()
                    };
                    request.part.capture(memory, base);
                    slots[index] = Some(request.part);
                }
                Err(_) => failure = Some("variant partition admission stopped before reading"),
            }
        }
        if failure.is_none()
            && let Some((index, mut local)) = local
        {
            local.capture(memory, base);
            slots[index] = Some(local);
        }
        for ticket in pending.tickets.as_slice().iter().flatten() {
            executor.run_unclaimed_child(*ticket);
        }
        for index in 0..pending.tickets.len() {
            let ticket = pending.tickets.take(index).unwrap();
            let mut completed = None;
            executor.finish_worker_into(ticket, &mut completed);
            let Some(completed) = completed else {
                failure = Some("variant partition completion missing");
                continue;
            };
            account_completion(pending.calibration, &completed);
            match completed.report {
                Ok(Report::VariantPart) => {
                    let Job::VariantPart(request) = completed.request else {
                        unreachable!()
                    };
                    slots[ticket_indices[index]] = Some(request.part);
                }
                Err(Failure::Panicked) => failure = Some("variant partition acquisition panicked"),
                _ => failure = Some("variant partition acquisition stopped before reading"),
            }
        }
        if let Some(reason) = failure {
            return Err(reason);
        }
        for slot in slots {
            let Some(part) = slot else {
                return Err("variant partition completion missing");
            };
            parts.push(part);
        }
        Ok(parts)
    }
}
struct Fanout<'a>(&'a std::sync::atomic::AtomicUsize);
impl<'a> Fanout<'a> {
    fn enter(active: &'a std::sync::atomic::AtomicUsize, workers: usize) -> Option<Self> {
        active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < workers.saturating_sub(1)).then_some(count + 1)
            })
            .ok()
            .map(|_| Self(active))
    }
}
impl Drop for Fanout<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}
const INLINE_CHILDREN: usize = 8;

struct TicketList {
    inline: [Option<Ticket>; INLINE_CHILDREN],
    len: usize,
    heap: Vec<Option<Ticket>>,
    use_heap: bool,
}

impl TicketList {
    fn inline() -> Self {
        Self {
            inline: [None; INLINE_CHILDREN],
            len: 0,
            heap: Vec::new(),
            use_heap: false,
        }
    }

    fn heap(heap: Vec<Option<Ticket>>) -> Self {
        Self {
            inline: [None; INLINE_CHILDREN],
            len: 0,
            heap,
            use_heap: true,
        }
    }

    fn len(&self) -> usize {
        if self.use_heap {
            self.heap.len()
        } else {
            self.len
        }
    }

    fn push(&mut self, ticket: Option<Ticket>) {
        if self.use_heap {
            self.heap.push(ticket);
        } else {
            self.inline[self.len] = ticket;
            self.len += 1;
        }
    }

    fn as_slice(&self) -> &[Option<Ticket>] {
        if self.use_heap {
            self.heap.as_slice()
        } else {
            &self.inline[..self.len]
        }
    }

    fn as_mut_slice(&mut self) -> &mut [Option<Ticket>] {
        if self.use_heap {
            self.heap.as_mut_slice()
        } else {
            &mut self.inline[..self.len]
        }
    }

    fn take(&mut self, index: usize) -> Option<Ticket> {
        self.as_mut_slice()[index].take()
    }
}

struct Children<'a> {
    executor: &'a collector_workers::acquisition::Pool<Job, Report>,
    calibration: &'a SharedCalibration,
    tickets: TicketList,
}
impl Drop for Children<'_> {
    fn drop(&mut self) {
        for ticket in self.tickets.as_mut_slice().iter_mut().filter_map(Option::take) {
            contain(|| {
                let mut completed = None;
                self.executor.finish_worker_into(ticket, &mut completed);
                if let Some(completed) = completed {
                    account_completion(self.calibration, &completed);
                }
            });
        }
    }
}

#[cfg(test)]
mod fanout_tests {
    use super::*;
    #[test]
    fn nonblocking_parent_admission_always_leaves_a_worker_for_children_and_releases_on_unwind() {
        for workers in [1, 2, 3, 4, collector_workers::acquisition::MAX_WORKERS] {
            let active = std::sync::atomic::AtomicUsize::new(0);
            let mut parents: Vec<_> = (0..workers.saturating_sub(1))
                .map(|_| Fanout::enter(&active, workers).unwrap())
                .collect();
            assert!(Fanout::enter(&active, workers).is_none());
            assert_eq!(active.load(Ordering::Acquire), workers - 1);
            if !parents.is_empty() {
                drop(parents.pop());
                let unwind = std::panic::catch_unwind(|| {
                    let _parent = Fanout::enter(&active, workers).unwrap();
                    assert!(Fanout::enter(&active, workers).is_none());
                    panic!("synthetic cold parent unwind");
                });
                assert!(unwind.is_err());
                assert!(Fanout::enter(&active, workers).is_some());
            }
            drop(parents);
            assert_eq!(active.load(Ordering::Acquire), 0);
        }
    }
}

#[cfg(test)]
mod overlap_tests {
    use super::*;
    use std::sync::{atomic::AtomicUsize, mpsc};
    use engine_native_memory::test_memory::TestMemory;
    struct NoReads;
    impl engine_native_memory::Memory for NoReads {
        fn copy(&self, _: usize, _: &mut [u8]) -> bool {
            panic!("owned setup read native memory")
        }
    }
    #[test]
    fn cold_setup_overlaps_the_parent_and_drains_before_normal_or_unwound_return() {
        for unwind in [false, true] {
            let (started, start) = mpsc::channel();
            let (released, release) = mpsc::channel();
            let release = std::sync::Mutex::new(release);
            let pool = Pool::with_test_runner(3, move |job| {
                let Job::VariantPart(Request {
                    part: Work::Probe(calls),
                    ..
                }) = job
                else {
                    unreachable!()
                };
                started.send(()).unwrap();
                release
                    .lock()
                    .unwrap()
                    .recv_timeout(collector_test_support::TEST_HANG_GUARD)
                    .unwrap();
                calls.fetch_add(1, Ordering::Release);
                Report::VariantPart
            });
            let mut dispatch = Dispatch::default();
            dispatch.arm(&pool);
            let calls = Arc::new(AtomicUsize::new(0));
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                dispatch.during(Work::Probe(Arc::clone(&calls)), &TestMemory::new(&NoReads), 0, &mut || {
                    start
                        .recv_timeout(collector_test_support::TEST_HANG_GUARD)
                        .unwrap();
                    assert_eq!(calls.load(Ordering::Acquire), 0);
                    released.send(()).unwrap();
                    assert!(!unwind, "synthetic context unwind");
                });
            }));
            assert_eq!(result.is_err(), unwind);
            assert_eq!(calls.load(Ordering::Acquire), 1);
            assert_eq!(pool.calibration().executor.uncollected, 0);
            assert_eq!(pool.calibration.cold_parents.load(Ordering::Acquire), 0);
        }
    }
    #[test]
    fn work_beside_the_parent_runs_on_a_worker_meanwhile_and_comes_back() {
        let (started, start) = mpsc::channel();
        let (released, release) = mpsc::channel();
        let release = std::sync::Mutex::new(release);
        let pool = Pool::with_test_runner(3, move |job| {
            let Job::VariantPart(Request {
                part: Work::Probe(calls),
                ..
            }) = job
            else {
                unreachable!()
            };
            started.send(()).unwrap();
            release
                .lock()
                .unwrap()
                .recv_timeout(collector_test_support::TEST_HANG_GUARD)
                .unwrap();
            calls.fetch_add(1, Ordering::Release);
            Report::VariantPart
        });
        let mut dispatch = Dispatch::default();
        dispatch.arm(&pool);
        let calls = Arc::new(AtomicUsize::new(0));
        let mut parent = 0;
        let returned = dispatch.beside(
            Work::Probe(Arc::clone(&calls)),
            &TestMemory::new(&NoReads),
            0,
            collector_workers::hour_stages::Part::ProjectsRestWait,
            &mut || {
                start
                    .recv_timeout(collector_test_support::TEST_HANG_GUARD)
                    .unwrap();
                assert_eq!(calls.load(Ordering::Acquire), 0);
                parent += 1;
                released.send(()).unwrap();
            },
        );
        assert!(matches!(returned, Some(Work::Probe(_))));
        assert_eq!((parent, calls.load(Ordering::Acquire)), (1, 1));
        assert_eq!(pool.calibration().executor.uncollected, 0);
        assert_eq!(pool.calibration.cold_parents.load(Ordering::Acquire), 0);
        let single = Pool::with_test_runner(1, |_| unreachable!());
        let mut alone = Dispatch::default();
        alone.arm(&single);
        let calls = Arc::new(AtomicUsize::new(0));
        let returned = alone.beside(
            Work::Probe(Arc::clone(&calls)),
            &TestMemory::new(&NoReads),
            0,
            collector_workers::hour_stages::Part::ProjectsRestWait,
            &mut || assert_eq!(calls.load(Ordering::Acquire), 1),
        );
        assert!(matches!(returned, Some(Work::Probe(_))));
    }

    #[test]
    fn optional_setup_ticket_denial_keeps_local_setup_and_parent_work_nonterminal() {
        let pool = Pool::with_test_runner(3, |_| unreachable!());
        let mut dispatch = Dispatch::default();
        dispatch.arm(&pool);
        let calls = Arc::new(AtomicUsize::new(0));
        collector_test_support::with_allocations_denied(|| {
            dispatch.during(Work::Probe(Arc::clone(&calls)), &TestMemory::new(&NoReads), 0, &mut || {
                assert_eq!(calls.load(Ordering::Acquire), 1);
            });
        });
        assert_eq!(pool.calibration().executor.uncollected, 0);
        assert_eq!(pool.calibration.cold_parents.load(Ordering::Acquire), 0);
        assert_eq!(
            super::jobs_per_hour(Role::Variants),
            2 * collector_workers::acquisition::MAX_WORKERS
        );
    }
}
