use super::*;

type Ticks = [u64; TABLE_COUNT];

impl<M: Memory> Hour<'_, M> {
    pub(super) fn settle(&mut self) {
        let (base, state, hour, force_full) = self.at();
        self.join_weather();
        self.join_lexical();
        self.join_provinces();
        self.join_states();
        self.join_wars();
        self.join_factions();
        self.record_step_costs();
        if let Some(reason) = self.failures.players {
            self.frame.map.fail_players_capture(reason);
        }
        self.segment(8);

        self.join_supply_trains();
        self.join_character_portraits();
        self.join_unit_order();
        self.join_templates();
        self.join_slow();
        self.join_war_overview();
        self.join_stability();
        self.join_air_relations();
        self.join_raids();
        self.join_projects();
        self.join_character_inputs();
        self.join_governance();
        self.queue_event_feed_seal();
        self.join_research();
        self.join_ship_details();
        self.join_ordinary();
        self.join_event_feed_seal();
        self.join_production_daily();
        self.join_variants();
        self.segment(9);

        let mut ticks = self.frame.extended.capture_tables(
            &self.countries.view(self.memory),
            base,
            state,
            hour,
            force_full,
        );
        self.segment(10);

        self.join_late();
        self.join_fronts();
        self.join_presentation();
        self.frame.extended.install_order_transport();
        self.capture_borders(&mut ticks);
        self.segment(11);

        self.join_air_histories();
        self.join_final_inputs();
        self.join_fuel_demand();
        self.join_script_variables();
        self.frame.extended.capture_tables_late(
            &self.countries.view(self.memory),
            base,
            state,
            hour,
            force_full,
            &mut self.frame.map.orders,
            &mut ticks,
        );
        self.segment(12);

        self.join_intel();
        self.join_projects_copy();
        self.join_air_bases();
        self.join_world(&mut ticks);
        self.refuse_failed_early();
        self.join_supremacy();
        self.join_sunk();
        self.refuse_failed();
        self.join_division_details();
        self.segment(13);

        ticks[TableId::ShipModels.index()] = self
            .frame
            .extended
            .capture_ship_models(&self.countries.view(self.memory), base);
        self.segment(14);
        self.ticks = ticks;
    }

    pub(super) fn finish(mut self, setup_ended: i64) -> Settled {
        let settled = Settled {
            hour: self.clock.hour,
            force_full: self.force_full,
            setup_ended,
            jobs_ended: self.segment_began,
        };
        let refused = self.failures.divisions.is_some();
        if refused {
            self.reports.divisions.raw_ok = false;
        }
        self.time_tables();
        drop(self.batch);
        drop(self.unit_inputs);
        self.frame.extended.release_unit_inputs();
        if refused && let Some(job) = self.payloads.divisions_payload.take() {
            decode::recycle_divisions_job(job);
        }
        settled
    }

    #[inline(never)]
    fn join_weather(&mut self) {
        let (mut request, report, failure) =
            completed!(self, queued(&mut self.jobs.weather), Weather);
        if let Some(mut carry) = request.payload.carry.take() {
            if failure.is_some() || !report.raw_ok || request.payload.staging_failed() {
                carry.forget();
            }
            // SAFETY: the capture; the Weather job has joined.
            unsafe { *self.shared.weather_carry.get() = Some(carry) };
        }
        self.reports.weather = report;
        self.frame.extended.weather_pilot().raw_mode = true;
        self.failures.weather = keep_copy(
            request.payload,
            report.raw_ok,
            failure,
            "Weather owned acquisition could not complete",
            &mut self.payloads.weather_payload,
            decode::recycle_weather_job,
        );
    }

    #[inline(never)]
    fn join_lexical(&mut self) {
        let Some(pending) = self.jobs.lexical.take() else {
            return;
        };
        let (request, report, failure) = completed!(self, pending, Lexical);
        self.reports.lexical = report;
        self.frame.extended.lexical_pilot().raw_mode = true;
        self.failures.lexical = keep_copy(
            request.payload,
            report.raw_ok,
            failure,
            "Lexical owned acquisition could not complete",
            &mut self.payloads.lexical_payload,
            decode::recycle_lexical_job,
        );
    }

    #[inline(never)]
    fn join_provinces(&mut self) {
        let shared = self.shared;
        let pool = &*shared.pool_bytes;
        let began = qpc();
        let (mut request, report, failure) =
            completed!(self, queued(&mut self.jobs.provinces), Provinces);
        if let Some(mut store) = request.payload.area_store.take() {
            if failure.is_some() {
                store.forget();
            }
            // SAFETY: the Provinces job has joined; no worker retains this store.
            unsafe {
                shared
                    .area_store
                    .give_back(pool, store.allocated_bytes(), store)
            };
        }
        if let Some(mut store) = request.payload.province_store.take() {
            if failure.is_some() {
                store.forget();
            }
            // SAFETY: as above.
            unsafe {
                shared
                    .province_store
                    .give_back(pool, store.allocated_bytes(), store)
            };
        }
        request.restore(&mut self.frame.provinces);
        self.frame.provinces_result = report.result;
        self.frame.table_ns[4] = shared.ns(qpc() - began);
    }

    #[inline(never)]
    fn join_states(&mut self) {
        let shared = self.shared;
        let pool = &*shared.pool_bytes;
        let (job, report, failure) = completed!(self, queued(&mut self.jobs.states), States);
        let mut request = job.request;
        if let Some(mut store) = request.store.take() {
            if failure.is_some() {
                store.forget();
            }
            // SAFETY: the States job has joined; no worker retains this store.
            unsafe {
                shared
                    .state_store
                    .give_back(pool, store.allocated_bytes(), store)
            };
        }
        if let Some(mut store) = request.occupation_store.take() {
            if failure.is_some() {
                store.forget();
            }
            // SAFETY: the States worker has joined; frame snapshots contain no store borrow.
            unsafe { shared.occupation_store.give_back(pool, store.bytes(), store) };
        }
        let report = self.frame.restore_states_request(request, report, failure);
        self.frame.table_ns[5] = shared.ns(report.ticks);
        self.frame.table_ns[TableId::StateResistance.index()] = shared
            .ns(report.occupation_ticks)
            .max(u64::from(failure.is_none()));
    }

    #[inline(never)]
    fn join_wars(&mut self) {
        let shared = self.shared;
        let (mut request, report, failure) =
            completed!(self, queued(&mut self.jobs.wars), Wars);
        if let Some(mut store) = request.store.take() {
            if failure.is_some() {
                store.forget();
            }
            // SAFETY: the Wars job has joined; no worker retains this store.
            unsafe {
                shared
                    .war_store
                    .give_back(&shared.pool_bytes, store.allocated_bytes(), store)
            };
        }
        let report = self.frame.restore_wars_request(request, report, failure);
        self.frame.table_ns[7] = shared.ns(report.table_ticks);
    }

    #[inline(never)]
    fn join_factions(&mut self) {
        let shared = self.shared;
        let pool = &*shared.pool_bytes;
        let (mut request, mut report, failure) =
            completed!(self, queued(&mut self.jobs.factions), Factions);
        if let Some(reason) = failure {
            report = acquisition_factions::Report::failed(reason);
        }
        if let Some(mut store) = request.goal_store.take() {
            if let Some(reason) = failure {
                store.invalidate();
                request.goals.failure = Some(reason);
            }
            // SAFETY: the Factions job has joined and returned exclusive ownership.
            unsafe {
                shared
                    .faction_goal_store
                    .give_back(pool, store.allocated_bytes(), store)
            };
        }
        if let Some(mut store) = request.companion_store.take() {
            if let Some(reason) = failure {
                store.invalidate();
                request.companions.refuse(reason);
            }
            // SAFETY: as above.
            unsafe {
                shared
                    .faction_companion_store
                    .give_back(pool, store.allocated_bytes(), store)
            };
        }
        let frame = &mut *self.frame;
        frame.faction_companions = std::mem::take(&mut request.companions);
        frame.faction_goals = std::mem::take(&mut request.goals);
        (frame.faction_names_len, frame.faction_names_required) = request.restore(
            &mut frame.factions,
            &mut frame.faction_names,
            &mut frame.faction_members,
        );
        frame.factions_result = report.factions.result;
        frame.faction_members_result = report.members.result;
        frame.table_ns[TableId::FactionRules.index()] = shared.ns(report.companion_ticks as i64);
        frame.table_ns[TableId::FactionGoalStatus.index()] = 0;
        frame.table_ns[TableId::FactionGoalEntries.index()] = shared.ns(report.goal_ticks as i64);
        frame.table_ns[8] = shared.ns(report.ticks[0] as i64);
        frame.table_ns[9] = shared.ns(report.ticks[1] as i64);
    }

    fn record_step_costs(&mut self) {
        let table_ns = &mut self.frame.table_ns;
        for (total, ticks) in table_ns[10..].iter_mut().zip(self.costs.map_ticks) {
            *total = self.shared.ns(ticks as i64);
        }
        for (table, ns) in [TableId::Fleets, TableId::TaskForces, TableId::Ships]
            .into_iter()
            .zip(self.costs.naval_ns)
        {
            table_ns[table.index()] = ns;
        }
        table_ns[TableId::ArmyOrders.index()] = self.costs.orders_ns;
    }

    #[inline(never)]
    fn join_supply_trains(&mut self) {
        for part in 0..SUPPLY_PARTS {
            let Some(pending) = self.jobs.supply_trains[part].take() else {
                continue;
            };
            let (request, report) = collected!(self, pending, SupplyTrains);
            if let Some(store) = self
                .frame
                .extended
                .restore_supply_trains_request(request, report)
            {
                unsafe { return_slice_store(self.shared, slicing::SUPPLY_TRAINS, store) };
            }
        }
    }

    #[inline(never)]
    fn join_character_portraits(&mut self) {
        for part in 0..PORTRAIT_PARTS {
            if let Some(pending) = self.jobs.character_portraits[part].take() {
                let (request, report) = collected!(self, pending, CharacterPortraits);
                self.frame
                    .extended
                    .restore_character_portraits_request(request, report);
            }
        }
    }

    #[inline(never)]
    fn join_unit_order(&mut self) {
        let shared = self.shared;
        let (request, report) = collected!(
            self,
            queued(&mut self.jobs.province_unit_order),
            ProvinceUnitOrder
        );
        if let Some(pending) = self.jobs.model_inputs.take() {
            let (request, _, failure) = completed!(self, pending, DivisionModelInputs);
            self.frame
                .extended
                .restore_division_model_inputs_request(request, failure.is_none());
        }
        if let Some(store) = self
            .frame
            .extended
            .restore_province_unit_order_request(request, report)
        {
            // SAFETY: the ProvinceUnitOrder job has joined; no worker
            // retains this store, and only this callback returns it.
            unsafe {
                shared.province_unit_store.give_back(
                    &shared.pool_bytes,
                    store.allocated_bytes(),
                    store,
                )
            };
        }
    }

    #[inline(never)]
    fn join_templates(&mut self) {
        let (base, state, hour, force_full) = self.at();
        let (request, _, failure) =
            completed!(self, queued(&mut self.jobs.templates), Templates);
        self.frame
            .extended
            .restore_templates_request(request, failure);
        self.frame
            .extended
            .take_preacquired_templates(base, state, hour, force_full);
    }

    #[inline(never)]
    fn join_slow(&mut self) {
        let shared = self.shared;
        let pool = &*shared.pool_bytes;
        let (request, _, failure) = completed!(self, queued(&mut self.jobs.slow), Slow);
        let stores = self
            .frame
            .extended
            .restore_slow_request(request, failure.is_none());
        // SAFETY: the Slow job has joined; no worker retains these stores.
        unsafe {
            if let Some(store) = stores.available {
                return_slice_store(shared, slicing::AVAILABLE_ADVISORS, store);
            }
            if let Some(store) = stores.advisors {
                shared
                    .advisor_store
                    .give_back(pool, store.allocated_bytes(), store);
            }
            if let Some(store) = stores.local_subunits {
                shared
                    .local_subunit_store
                    .give_back(pool, store.allocated_bytes(), store);
            }
        }
        if let Some(bytes) = stores.doctrine_bytes {
            charge(pool, &shared.doctrine_store_bytes, bytes);
        }
    }

    #[inline(never)]
    fn join_war_overview(&mut self) {
        if let Some(pending) = self.jobs.war_overview.take() {
            let (request, _, failure) = completed!(self, pending, WarOverview);
            self.frame
                .extended
                .restore_war_overview_request(request, failure.is_none());
        }
    }

    #[inline(never)]
    fn join_stability(&mut self) {
        if let Some(pending) = self.jobs.stability.take() {
            let (request, _, failure) = completed!(self, pending, Stability);
            if let Some(store) = self
                .frame
                .extended
                .restore_stability_request(request, failure.is_none())
            {
                unsafe { return_slice_store(self.shared, slicing::STABILITY, store) };
            }
        }
    }

    #[inline(never)]
    fn join_air_relations(&mut self) {
        for part in 0..AIR_RELATION_PARTS {
            if let Some(pending) = self.jobs.air_relations[part].take() {
                let (request, _, failure) = completed!(self, pending, AirRelations);
                self.frame
                    .extended
                    .restore_air_relations_request(request, failure.is_none());
            }
        }
    }

    #[inline(never)]
    fn join_raids(&mut self) {
        let shared = self.shared;
        let (mut request, _, failure) =
            completed!(self, queued(&mut self.jobs.raid_state), RaidState);
        let (inputs, _, inputs_failure) = completed!(
            self,
            queued(&mut self.jobs.raid_state_inputs),
            RaidStateInputs
        );
        request.restore_inputs(inputs, inputs_failure.is_none());
        let stores = self
            .frame
            .extended
            .restore_raid_state_request(request, failure.is_none());
        if let Some(pending) = self.jobs.raid_targets.take() {
            let (request, _, failure) = completed!(self, pending, RaidTargets);
            self.frame
                .extended
                .restore_raid_targets_request(request, failure.is_none());
        }
        let (request, _, failure) =
            completed!(self, queued(&mut self.jobs.raid_launch), RaidLaunch);
        let launch = self
            .frame
            .extended
            .restore_raid_launch_request(request, failure.is_none());
        unsafe {
            return_slice_store(shared, slicing::RAID_LAUNCH, launch);
            return_slice_store(shared, slicing::RAID_STATE, stores.states);
            return_slice_store(shared, slicing::RAID_BUILDINGS, stores.buildings);
            return_slice_store(shared, slicing::TRADE_ROUTES, stores.routes);
        }
    }

    #[inline(never)]
    fn join_projects(&mut self) {
        let (mut request, _, failure) = completed!(self, queued(&mut self.jobs.gated), Gated);
        let (mut projects, _, projects_failure) = completed!(
            self,
            queued(&mut self.jobs.gated_projects),
            GatedProjects
        );
        if let Some([primary, aux, paths]) = self.jobs.projects_rest.take() {
            let (primary, _, primary_failure) = completed!(self, primary, ProjectsRestPrimary);
            let (aux, _, aux_failure) = completed!(self, aux, ProjectsRestAux);
            let (paths, _, paths_failure) = completed!(self, paths, ProjectsRestPaths);
            projects.restore_rest(
                primary_failure.is_none().then_some(primary.rest),
                aux_failure.is_none().then_some(aux.rest),
                paths_failure.is_none().then_some(paths.rest),
            );
        }
        if let Some(mut runtime) = projects.project_runtime.take() {
            if projects_failure.is_some() {
                runtime.clear();
            }
            // SAFETY: returned exclusively after GatedProjects completed.
            unsafe { *self.shared.project_runtime_store.get() = Some(runtime) };
        }
        request.restore_projects(projects);
        let store = self.frame.extended.restore_gated_request(
            request,
            failure.is_none() && projects_failure.is_none(),
        );
        // SAFETY: the GatedProjects job owned the store; it has been collected and its request
        // handed the store back through `restore_projects`, so no worker retains it.
        unsafe { return_slice_store(self.shared, slicing::PROJECTS, store) };
    }

    #[inline(never)]
    fn join_character_inputs(&mut self) {
        let shared = self.shared;
        let (request, report) = collected!(
            self,
            queued(&mut self.jobs.character_inputs),
            CharacterInputs
        );
        if let Some(store) = self
            .frame
            .extended
            .restore_character_inputs_request(request, report.ok())
        {
            // SAFETY: the CharacterInputs job has joined; no worker retains this store.
            unsafe {
                shared.character_role_store.give_back(
                    &shared.pool_bytes,
                    store.allocated_bytes(),
                    store,
                )
            };
        }
    }

    #[inline(never)]
    fn join_governance(&mut self) {
        let shared = self.shared;
        let pool = &*shared.pool_bytes;
        let (mut request, mut report) =
            collected!(self, queued(&mut self.jobs.governance), Governance);
        let (buildings, _, buildings_failure) =
            completed!(self, queued(&mut self.jobs.buildings), Buildings);
        let buildings_ticks =
            request.restore_buildings(*buildings, buildings_failure.is_none());
        if let Ok(report) = report.as_mut() {
            report.buildings = buildings_ticks;
        }
        let (technologies, focus, buildings, leaders, parties) = self
            .frame
            .extended
            .restore_governance_request(request, report);
        // SAFETY: the Governance job has joined; no worker retains these stores.
        unsafe {
            return_slice_store(shared, slicing::TECHNOLOGIES, technologies);
            return_slice_store(shared, slicing::FOCUS, focus);
            if let Some(store) = buildings {
                shared
                    .building_store
                    .give_back(pool, store.allocated_bytes(), store);
            }
            if let Some(store) = leaders {
                shared
                    .leader_store
                    .give_back(pool, store.allocated_bytes(), store);
            }
            if let Some(store) = parties {
                shared
                    .party_store
                    .give_back(pool, store.allocated_bytes(), store);
            }
        }
    }

    fn queue_event_feed_seal(&mut self) {
        self.jobs.event_feed_seal = Some(queue!(
            self,
            acquisition::Job::EventFeedSeal(self.frame.extended.take_event_feed_seal())
        ));
    }

    #[inline(never)]
    fn join_event_feed_seal(&mut self) {
        // SAFETY: this thread still owns the live acquisition boundary.
        let (feed, report) = unsafe {
            join_job!(
                self.shared, &mut self.batch, queued(&mut self.jobs.event_feed_seal), EventFeedSeal,
                acquisition::Report::EventFeedSeal => ()
            )
        };
        self.frame
            .extended
            .restore_event_feed_seal(feed, report.err().map(acquisition_failure_reason));
    }

    #[inline(never)]
    fn join_research(&mut self) {
        let (base, state, hour, force_full) = self.at();
        if let Some(pending) = self.jobs.research.take() {
            let (request, report) = collected!(self, pending, Research);
            let store = self
                .frame
                .extended
                .restore_research_request(request, report);
            unsafe { return_slice_store(self.shared, slicing::RESEARCH, store) };
        } else {
            self.frame
                .extended
                .omit_research(base, state, hour, force_full);
        }
    }

    #[inline(never)]
    fn join_ship_details(&mut self) {
        let mut parts = [const { None }; SHIP_PARTS];
        for (part, joined) in parts.iter_mut().enumerate().rev() {
            if let Some(pending) = self.jobs.ship_details[part].take() {
                *joined = Some(collected!(self, pending, ShipModelDetails));
            }
        }
        for joined in &mut parts {
            if let Some((request, report)) = joined.take() {
                self.frame
                    .extended
                    .restore_ship_model_part(request, report);
            }
        }
        self.frame.extended.finish_ship_model_parts();
    }

    #[inline(never)]
    fn join_ordinary(&mut self) {
        let shared = self.shared;
        let parts = std::mem::take(&mut self.jobs.ordinary_parts).map(|pending| {
            let pending = pending.expect("every Ordinary part is queued");
            let (request, _, failure) = completed!(self, pending, OrdinaryPart);
            (request, failure)
        });
        let (mut request, _, failure) =
            completed!(self, queued(&mut self.jobs.ordinary), Ordinary);
        if let Some(mut store) = request.counters.take() {
            if failure.is_some() {
                store.forget();
            }
            // SAFETY: the Ordinary job has joined; no worker retains this store.
            unsafe {
                shared.counter_store.give_back(
                    &shared.pool_bytes,
                    store.allocated_bytes(),
                    store,
                )
            };
        }
        let missions = self
            .frame
            .extended
            .restore_ordinary_request(request, failure, parts);
        // SAFETY: every terminal Ordinary outcome returns its original
        // store after invalidating unpublished/failed sliced observations.
        if let Some(store) = missions.fingerprints {
            unsafe { return_slice_store(shared, slicing::NAVAL_MISSIONS, store) };
        }
    }

    #[inline(never)]
    fn join_production_daily(&mut self) {
        if let Some(pending) = self.jobs.production_daily.take() {
            let (mut request, _, failure) = completed!(self, pending, ProductionDaily);
            if let Some(pending) = self.jobs.industrial_organisations.take() {
                let (organisations, report, failure) =
                    completed!(self, pending, IndustrialOrganisations);
                self.frame.extended.restore_industrial_organisations_request(
                    organisations,
                    failure.is_none(),
                    report.ticks,
                    &mut request.packs,
                );
            }
            self.frame
                .extended
                .restore_production_daily_request(request, failure.is_none());
        }
        for part in 0..PRODUCTION_PARTS {
            if let Some(pending) = self.jobs.production_parts[part].take() {
                let (request, report, failure) =
                    completed!(self, pending, ProductionModifierPart);
                self.frame.extended.restore_production_modifier_part(
                    request,
                    failure.is_none(),
                    report.ticks,
                );
            }
        }
        if self.schedule.production_daily {
            let starts = unsafe { &mut *self.shared.production_part_starts.get() };
            *starts = self.frame.extended.production_modifier_starts(*starts);
        }
    }

    #[inline(never)]
    fn join_variants(&mut self) {
        let (request, report) = collected!(self, queued(&mut self.jobs.variants), Variants);
        self.frame
            .extended
            .restore_variants_request(request, report);
    }

    #[inline(never)]
    fn join_late(&mut self) {
        let (request, _, failure) = completed!(self, queued(&mut self.jobs.late), Late);
        self.frame.extended.restore_late_request(
            request,
            failure.is_none(),
            &mut self.frame.map.orders,
        );
    }

    #[inline(never)]
    fn join_fronts(&mut self) {
        if self.schedule.fronts {
            let (request, _, failure) =
                completed!(self, queued(&mut self.jobs.fronts), Fronts);
            self.frame
                .extended
                .install_fronts(request.fronts, failure.is_none());
        }
    }

    #[inline(never)]
    fn join_presentation(&mut self) {
        // SAFETY: the callback retains the live boundary through every part.
        let (mut request, report) =
            unsafe { self.presentation.finish(self.shared, &mut self.batch) };
        let (movement, movement_report) = collected!(
            self,
            queued(&mut self.jobs.movement),
            PresentationMovement
        );
        let mut report = request.restore_movement(movement, movement_report, report);
        if self.schedule.status {
            let (speed_terms, speed_terms_report) = collected!(
                self,
                queued(&mut self.jobs.speed_terms),
                PresentationSpeedTerms
            );
            report = request.restore_speed_terms(speed_terms, speed_terms_report, report);
        }
        if let Some(army_stats) = self
            .frame
            .extended
            .restore_presentation_request(request, report)
        {
            self.shared.return_army_stat_store(army_stats);
        }
    }

    fn capture_borders(&mut self, ticks: &mut Ticks) {
        let frame = &mut *self.frame;
        let border_ticks = frame.extended.capture_border_inputs(
            &self.countries.view(self.memory),
            self.shared.base,
            self.state,
            (&frame.provinces.rows, frame.provinces_result),
            (&mut frame.countries, &mut frame.countries_result),
        );
        ticks[TableId::DivisionStatus.index()] += border_ticks[0];
        frame.table_ns[TableId::Countries.index()] += self.shared.ns(border_ticks[1] as i64);
    }

    #[inline(never)]
    fn join_air_histories(&mut self) {
        for part in 0..AIR_HISTORY_PARTS {
            if let Some(pending) = self.jobs.air_histories[part].take() {
                let (request, _, failure) = completed!(self, pending, AirHistories);
                self.frame
                    .extended
                    .restore_air_histories_request(request, failure.is_none());
            }
        }
        self.frame.extended.settle_air_histories();
    }

    #[inline(never)]
    fn join_final_inputs(&mut self) {
        let (request, ticks, failure) =
            completed!(self, queued(&mut self.jobs.final_inputs), FinalInputs);
        self.frame
            .extended
            .restore_final_inputs_request(request, ticks, failure);
    }

    #[inline(never)]
    fn join_fuel_demand(&mut self) {
        if let Some(pending) = self.jobs.fuel_demand.take() {
            let (request, ticks, failure) = completed!(self, pending, FuelDemand);
            self.frame
                .extended
                .restore_fuel_demand_request(request, ticks, failure);
        }
    }

    #[inline(never)]
    fn join_script_variables(&mut self) {
        let shared = self.shared;
        let (request, report) = collected!(
            self,
            queued(&mut self.jobs.script_variables),
            ScriptVariables
        );
        if let Some(store) = self.frame.extended.restore_script_variables(request, report) {
            // SAFETY: the ScriptVariables job has joined; no worker retains this store.
            unsafe {
                shared.script_variable_store.give_back(
                    &shared.pool_bytes,
                    store.allocated_bytes(),
                    store,
                )
            };
        }
    }

    #[inline(never)]
    fn join_intel(&mut self) {
        if !self.schedule.intel {
            self.failures.intel = Some(NOT_RECORDED);
            return;
        }
        let (request, report, failure) =
            completed!(self, queued(&mut self.jobs.intel), Intel);
        self.reports.intel = report;
        self.failures.intel = keep_copy(
            request.payload,
            report.raw_ok,
            failure,
            "Intel owned acquisition could not complete",
            &mut self.payloads.intel_payload,
            decode::recycle_intel_job,
        );
    }

    #[inline(never)]
    fn join_projects_copy(&mut self) {
        let Some(pending) = self.jobs.projects.take() else {
            return;
        };
        let (request, report, failure) = completed!(self, pending, Projects);
        self.reports.projects = report;
        self.failures.projects = keep_copy(
            request.payload,
            report.raw_ok,
            failure,
            "Projects owned acquisition could not complete",
            &mut self.payloads.projects_payload,
            decode::recycle_projects_job,
        );
    }

    #[inline(never)]
    fn join_air_bases(&mut self) {
        let shared = self.shared;
        let (mut request, report, failure) =
            completed!(self, queued(&mut self.jobs.air_bases), AirBases);
        if let Some(mut store) = request.payload.registration_store.take() {
            if failure.is_some() || !report.raw_ok {
                store.forget();
            }
            // SAFETY: the AirBases job has joined; no worker retains this store.
            unsafe {
                shared.air_base_store.give_back(
                    &shared.pool_bytes,
                    store.allocated_bytes(),
                    store,
                )
            };
        }
        self.reports.air_bases = report;
        self.failures.air_bases = keep_copy(
            request.payload,
            report.raw_ok,
            failure,
            "AirBases owned acquisition could not complete",
            &mut self.payloads.air_bases_payload,
            decode::recycle_air_bases_job,
        );
    }

    #[inline(never)]
    fn join_world(&mut self, ticks: &mut Ticks) {
        let mut active = self.schedule.world;
        if let Some(pending) = self.jobs.world.take() {
            let (request, report, failure) = completed!(self, pending, World);
            self.reports.world = report;
            self.failures.world = failure;
            active = settle_world(
                &mut self.frame.extended,
                request,
                &mut self.reports.world,
                failure,
                &mut self.payloads.production_rest_payload,
                &mut self.payloads.construction_rest_payload,
            );
        } else if active.0 || active.1 {
            self.failures.world = Some(NOT_RECORDED);
        }
        refuse_world_rest(
            &mut self.frame.extended,
            active,
            &self.reports.world,
            self.failures.world,
            ticks,
        );
        refuse_economy_rest(
            self.frame.extended.economy_rest_pilot(),
            &self.reports.economy,
            self.failures.economy,
            ticks,
        );
    }

    #[inline(never)]
    fn join_supremacy(&mut self) {
        let Some(pending) = self.jobs.supremacy.take() else {
            return;
        };
        let (request, report, failure) = completed!(self, pending, Supremacy);
        self.reports.supremacy = report;
        self.frame.extended.supremacy_pilot().supremacy_raw_mode = true;
        self.failures.supremacy = keep_copy(
            request.payload,
            report.raw_ok,
            failure,
            "Supremacy owned acquisition could not complete",
            &mut self.payloads.supremacy_payload,
            decode::recycle_supremacy_job,
        );
    }

    #[inline(never)]
    fn join_sunk(&mut self) {
        let Some(pending) = self.jobs.sunk.take() else {
            return;
        };
        let (request, report, failure) = completed!(self, pending, Sunk);
        self.reports.sunk = report;
        self.frame.extended.sunk_pilot().sunk_raw_mode = true;
        self.failures.sunk = keep_copy(
            request.payload,
            report.raw_ok,
            failure,
            "Sunk owned acquisition could not complete",
            &mut self.payloads.sunk_payload,
            decode::recycle_sunk_job,
        );
    }

    #[inline(never)]
    fn join_division_details(&mut self) {
        if let Some(pending) = self.jobs.division_details.take() {
            let (request, detail_ticks, failure) = completed!(self, pending, DivisionDetails);
            self.failures.divisions = self.failures.divisions.or(failure);
            if let Some(payload) = self.payloads.divisions_payload.as_mut() {
                payload.restore_details(request.details);
            }
            for (total, extra) in self.reports.divisions.copy_ticks[1..]
                .iter_mut()
                .zip(detail_ticks)
            {
                *total += extra;
            }
        }
        if let Some(reason) = self.failures.divisions {
            fail_divisions_capture(self.frame, reason, self.schedule.division_details);
        }
    }
}
