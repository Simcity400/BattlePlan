use super::*;

struct Deferred {
    intel_residual: acquisition::IntelResidualRequest,
    research: Option<acquisition::ResearchRequest>,
}

fn part_slots(starts: &[u32], split: usize, part: usize, first: u32) -> (u32, u32) {
    (
        if part == 0 { first } else { starts[part - 1] },
        starts
            .get(part)
            .filter(|_| part < split)
            .copied()
            .unwrap_or(u32::MAX),
    )
}

fn first_production_split(count: usize, starts: &mut [u32; PRODUCTION_PARTS]) -> usize {
    if count < 12 {
        return 0;
    }
    let last = count.saturating_sub(1) as u32;
    let target = (count / 6).clamp(1, PRODUCTION_PARTS + 1);
    let front = (target / 2).min(6);
    let mut next = 1u32;
    for start in &mut starts[..front] {
        next = (next + 2).min(last);
        *start = next;
    }
    let rest = target.saturating_sub(front + 1);
    let begin = next as usize;
    let span = count.saturating_sub(begin);
    for part in 1..=rest {
        let even = (begin + (span * part) / (rest + 1)) as u32;
        next = even.max(next + 1).min(last);
        starts[front + part - 1] = next;
    }
    target.saturating_sub(1)
}

impl<M: Memory> Hour<'_, M> {
    pub(super) fn queue_jobs(&mut self) -> Arc<acquisition::PresentationInputs> {
        self.batch.hold();
        let (presentation_inputs, deferred) = self.queue_long_jobs();
        self.batch.release();
        self.batch.hold();
        self.queue_projects();
        self.queue_raid_state();
        self.queue_templates();
        self.queue_stability();
        self.queue_intel_residual(deferred.intel_residual);
        self.batch.release();
        self.batch.hold();
        self.queue_countries();
        self.jobs.research = deferred
            .research
            .map(|request| queue!(self, acquisition::Job::Research(request)));
        self.queue_ordinary_parts();
        self.queue_slow();
        self.batch.release();
        self.batch.hold();
        self.queue_war_overview();
        let (relations_context, relations_selection) = {
            let (base, state, hour, force_full) = self.at();
            self.frame.extended.relations_pilot().begin_relations(
                base,
                state,
                hour,
                force_full,
                self.schedule.relations,
            )
        };
        self.schedule.relation_tables = relations_context.active;
        self.batch.release();
        self.batch.hold();
        self.queue_factions();
        self.queue_players();
        self.queue_air_stats();
        self.queue_sunk();
        self.queue_radar();
        self.queue_projects_copy();
        self.queue_session();
        self.queue_raids();
        self.queue_air_relations();
        self.queue_supply_trains();
        self.queue_combats();
        self.queue_scores_rails();
        self.queue_air_supply();
        self.queue_capitulation();
        self.queue_relations(relations_context, relations_selection);
        self.queue_weather();
        self.queue_wars();
        self.batch.release();
        presentation_inputs
    }

    fn queue_long_jobs(&mut self) -> (Arc<acquisition::PresentationInputs>, Deferred) {
        let (base, state, hour, force_full) = self.at();
        self.jobs.variants = Some(queue!(
            self,
            acquisition::Job::Variants(
                self.frame
                    .extended
                    .take_variants_request(base, state, hour, force_full)
            )
        ));
        self.set_raw_modes();
        let context = self.intel_context();
        let (intel_residual, script_variables) = self.frame.extended.take_intel_residual_request(
            &self.countries,
            context,
            unsafe { self.shared.script_flag_store.lend() },
            unsafe { self.shared.script_variable_store.lend() },
        );
        self.jobs.script_variables = Some(queue!(
            self,
            acquisition::Job::ScriptVariables(script_variables)
        ));
        let presentation_inputs = self.queue_division_inputs();
        self.queue_order_roots();
        self.queue_ship_models();
        self.queue_air_bases();
        let research = self
            .records_any(
                &collector_governance::governance::RESEARCH
                    .map(|index| collector_governance::governance::TABLES[index]),
            )
            .then(|| {
                self.frame.extended.take_research_request(
                    &self.countries,
                    base,
                    state,
                    hour,
                    force_full,
                    unsafe { take_slice_store(self.shared, slicing::RESEARCH) },
                )
            });
        self.queue_governance();
        self.queue_states();
        self.queue_provinces();
        if self.schedule.production_daily {
            self.queue_production_daily();
        }
        self.queue_lexical();
        self.queue_fuel_demand();
        self.queue_world();
        self.queue_supremacy();
        self.queue_air_wings();
        self.queue_character_roster();
        (
            presentation_inputs,
            Deferred {
                intel_residual,
                research,
            },
        )
    }

    fn set_raw_modes(&mut self) {
        let extended = &mut self.frame.extended;
        extended.radar_pilot().radar_raw_mode = self.schedule.radar;
        extended.radar_pilot().registrations_raw_mode = true;
        extended.intel_pilot().intel_raw_mode = true;
        extended.projects_pilot().raw_mode = self.schedule.projects;
        extended.production_rest_pilot().rest_raw_mode = self.schedule.world.0;
        extended.construction_rest_pilot().rest_raw_mode = self.schedule.world.1;
        extended.economy_rest_pilot().rest_raw_mode = true;
    }

    #[inline(never)]
    fn queue_division_inputs(&mut self) -> Arc<acquisition::PresentationInputs> {
        let (base, state, hour, _) = self.at();
        let (source_capacity, detail_capacities) =
            self.frame.extended.division_capture_capacities();
        let context = DivisionsCopyContext {
            base,
            game_state: state,
            source_capacity,
            detail_capacities,
            details_active: self.schedule.division_details,
        };
        let (starts, split) = unsafe { *self.shared.division_part_starts.get() };
        self.division_split = split;
        let mut request = self.frame.extended.take_presentation_request(
            &self.countries,
            base,
            state,
            hour,
            None,
        );
        request.inputs = None;
        request.captured.status_workers = self.pool.active_workers();
        let presentation_inputs = if self.schedule.status {
            self.batch.arm_presentation(&mut request);
            self.batch.arm_presentation_inputs(
                request,
                split,
                self.shared.army_stat_store.clone(),
                false,
            )
        } else {
            self.batch
                .arm_presentation_inputs(request, split, None, true)
        };
        let mut payload = decode::acquire_divisions_job();
        payload.slots = (split != 0).then(|| part_slots(&starts, split, 0, 1));
        payload.join_capacity = unsafe { *self.shared.division_join_capacity.get() };
        payload.presentation = Some(Arc::clone(&presentation_inputs));
        self.jobs.division_inputs = Some(queue!(
            self,
            acquisition::Job::DivisionInputs(raw_request(&self.countries, context, payload))
        ));
        for part in 0..split {
            let held = unsafe { &mut (&mut *self.shared.division_parts.get())[part] };
            let Some(census) = held.take() else {
                continue;
            };
            self.jobs.division_input_parts[part] = Some(queue!(
                self,
                acquisition::Job::DivisionInputParts(acquisition::DivisionPartRequest {
                    countries: engine_allocation::SharedBox::clone(&self.countries),
                    base,
                    game_state: state,
                    slots: part_slots(&starts, split, part + 1, 1),
                    census,
                    presentation: Some((Arc::clone(&presentation_inputs), part)),
                })
            ));
        }
        presentation_inputs
    }

    fn queue_order_roots(&mut self) {
        let naval = decode::acquire_naval_job();
        unsafe { begin_order_parts(self.shared, &mut self.frame.map.orders) };
        self.jobs.order_roots = Some(queue!(
            self,
            acquisition::Job::OrderRoots(acquisition::OrderRootsRequest {
                base: self.shared.base,
                orders: std::mem::replace(
                    &mut self.frame.map.orders,
                    collector_divisions::orders::Orders::vacant(),
                ),
                naval,
            })
        ));
    }

    #[inline(never)]
    fn queue_ship_models(&mut self) {
        let census = std::mem::replace(&mut self.frame.map.naval, ShipCensus::vacant());
        let mut request = self.frame.extended.take_ship_models_request(
            &self.countries,
            self.shared.base,
            self.state,
            census,
        );
        self.batch.arm_ship_details(&mut request);
        self.jobs.ship_models = Some(queue!(self, acquisition::Job::ShipModels(request)));
    }

    #[inline(never)]
    fn queue_air_bases(&mut self) {
        let (base, state, hour, force_full) = self.at();
        let mut payload = decode::acquire_air_bases_job();
        payload.registration_store = unsafe { self.shared.air_base_store.lend() };
        self.jobs.air_bases = Some(queue!(
            self,
            acquisition::Job::AirBases(acquisition::AirBasesRequest {
                workers: Default::default(),
                countries: engine_allocation::SharedBox::clone(&self.countries),
                context: collector_air::extended::air::AirBasesCopyContext {
                    base,
                    game_state: state,
                    hour,
                    force_full,
                },
                payload,
            })
        ));
    }

    #[inline(never)]
    fn queue_governance(&mut self) {
        let (base, state, hour, force_full) = self.at();
        let shared = self.shared;
        let mut request = self.frame.extended.take_governance_request(
            &self.countries,
            base,
            state,
            hour,
            force_full,
            unsafe { take_slice_store(shared, slicing::TECHNOLOGIES) },
            unsafe { take_slice_store(shared, slicing::FOCUS) },
            unsafe { shared.building_store.lend() },
            unsafe { shared.leader_store.lend() },
            unsafe { shared.party_store.lend() },
        );
        let buildings = request.take_buildings();
        self.jobs.governance = Some(queue!(self, acquisition::Job::Governance(request)));
        self.jobs.buildings = Some(queue!(self, acquisition::Job::Buildings(buildings)));
    }

    fn queue_states(&mut self) {
        let shared = self.shared;
        self.jobs.states = Some(queue!(
            self,
            acquisition::Job::States(acquisition::StatesRequest {
                workers: Default::default(),
                request: {
                    let mut request = self.frame.take_states_request(shared.base, self.state);
                    request.countries =
                        Some(engine_allocation::SharedBox::clone(&self.countries));
                    request.store = unsafe { shared.state_store.lend() };
                    if self
                        .frame
                        .extended
                        .records_any(&[TableId::StateResistance])
                    {
                        request.occupation_store = unsafe { shared.occupation_store.lend() };
                    }
                    request
                },
            })
        ));
    }

    fn queue_provinces(&mut self) {
        let shared = self.shared;
        self.jobs.provinces = Some(queue!(
            self,
            acquisition::Job::Provinces({
                let mut request = acquisition::ProvincesRequest::take(
                    shared.base,
                    self.state,
                    &mut self.frame.provinces,
                );
                let payload = &mut request.payload;
                if let Some(store) = unsafe { shared.area_store.lend() } {
                    payload.area_store = Some(store);
                } else if let Some(store) = payload.area_store.as_mut() {
                    store.forget();
                }
                if let Some(store) = payload.area_store.as_mut() {
                    store.force_full = self.force_full;
                }
                if let Some(store) = unsafe { shared.province_store.lend() } {
                    payload.province_store = Some(store);
                } else if let Some(store) = payload.province_store.as_mut() {
                    store.forget();
                }
                if let Some(store) = payload.province_store.as_mut() {
                    store.force_full = self.force_full;
                }
                request
            })
        ));
    }

    fn queue_production_daily(&mut self) {
        let (base, state, hour, force_full) = self.at();
        self.jobs.industrial_organisations = Some(queue!(
            self,
            acquisition::Job::IndustrialOrganisations(
                self.frame.extended.take_industrial_organisations_request(
                    &self.countries,
                    base,
                    state,
                    hour,
                    force_full,
                )
            )
        ));
        let (mut starts, mut split) = unsafe { *self.shared.production_part_starts.get() };
        if split == 0 {
            split =
                first_production_split(self.countries.view(self.memory).cached_entries(), &mut starts);
        }
        let parts = self.frame.extended.prepare_production_modifier_parts(
            self.memory,
            base,
            &starts[..split],
        );
        for part in 1..parts {
            self.jobs.production_parts[part - 1] = Some(queue!(
                self,
                acquisition::Job::ProductionModifierPart(
                    self.frame.extended.take_production_modifier_part(
                        part,
                        &self.countries,
                        base,
                        state,
                        hour,
                        force_full,
                    )
                )
            ));
        }
        self.jobs.production_daily = Some(queue!(
            self,
            acquisition::Job::ProductionDaily(self.frame.extended.take_production_daily_request(
                &self.countries,
                base,
                state,
                hour,
                force_full,
            ))
        ));
    }

    fn queue_lexical(&mut self) {
        if self.schedule.lexical {
            let context = collector_lexical::lexical::LexicalCopyContext {
                base: self.shared.base,
            };
            self.jobs.lexical = Some(queue!(
                self,
                acquisition::Job::Lexical(raw_request(
                    &self.countries,
                    context,
                    decode::acquire_lexical_job(),
                ))
            ));
        }
    }

    fn queue_fuel_demand(&mut self) {
        if self.walks(TableId::CountryFuel) {
            let (base, state, hour, _) = self.at();
            self.jobs.fuel_demand = Some(queue!(
                self,
                acquisition::Job::FuelDemand(self.frame.extended.take_fuel_demand_request(
                    &self.countries,
                    base,
                    state,
                    hour,
                ))
            ));
        }
    }

    fn queue_world(&mut self) {
        let (base, state, hour, force_full) = self.at();
        let (production, construction) = self.schedule.world;
        if (production || construction)
            && (self.records_any(&decode::PRODUCTION_REST)
                || self.records_any(&decode::CONSTRUCTION_REST))
        {
            self.jobs.world = Some(queue!(
                self,
                acquisition::Job::World(acquire_world_request(
                    &self.countries,
                    base,
                    state,
                    hour,
                    force_full,
                ))
            ));
        }
        self.jobs.economy = Some(queue!(
            self,
            acquisition::Job::Economy(acquire_economy_request(
                &self.countries,
                base,
                state,
                self.frame.extended.economy_rest_pilot(),
                hour,
                force_full,
            ))
        ));
    }

    fn queue_supremacy(&mut self) {
        let (base, state, hour, force_full) = self.at();
        let due = self.walks(TableId::NavalSupremacy);
        self.frame.extended.supremacy_pilot().supremacy_raw_mode = due;
        if due {
            let context = collector_naval_history::extended::naval_history::SupremacyCopyContext {
                base,
                game_state: state,
                hour,
                force_full,
            };
            self.jobs.supremacy = Some(queue!(
                self,
                acquisition::Job::Supremacy(raw_request(
                    &self.countries,
                    context,
                    decode::acquire_supremacy_job(),
                ))
            ));
        }
    }

    #[inline(never)]
    fn queue_air_wings(&mut self) {
        let (base, state, hour, force_full) = self.at();
        let shared = self.shared;
        let wing_limits = self.frame.extended.air_wing_pilot().wing_limits();
        let context = collector_air::extended::air::AirWingCopyContext {
            base,
            game_state: state,
            hour,
            force_full,
            limits: [
                self.frame.map.air_wings.rows.len(),
                wing_limits[0],
                wing_limits[1],
            ],
            game_score: shared.game_score_enabled,
        };
        let (starts, split) = unsafe { *shared.air_wing_part_starts.get() };
        let slots = |part| {
            let (first, end) = part_slots(&starts, split, part, 0);
            first..end
        };
        let mut payload = decode::acquire_air_wing_job();
        payload.wing_store = unsafe { shared.wing_store.lend() };
        payload.map_flags = std::mem::take(unsafe { &mut *shared.wing_map_flags.get() });
        payload.slots = slots(0);
        payload.split = split != 0;
        self.jobs.air_wings = Some(queue!(
            self,
            acquisition::Job::AirWing(raw_request(&self.countries, context, payload))
        ));
        let part_context = collector_air::extended::air::AirWingCopyContext {
            limits: context.limits.map(|n| n.div_ceil(split + 1)),
            ..context
        };
        for part in 0..split {
            let mut payload =
                std::mem::take(unsafe { &mut (&mut *shared.air_wing_parts.get())[part] });
            payload.slots = slots(part + 1);
            payload.split = true;
            self.jobs.air_wing_parts[part] = Some(queue!(
                self,
                acquisition::Job::AirWing(raw_request(&self.countries, part_context, payload))
            ));
        }
    }

    fn queue_character_roster(&mut self) {
        use collector_characters::extended::{character_inputs, characters};
        let tables = self.schedule.character_tables;
        let characters = self.frame.extended.characters_pilot();
        characters.set_character_activity(tables);
        characters.raw_active = [false; characters::N];
        let active = self.character_part(0);
        if !self.schedule.characters || !active.contains(&true) {
            return;
        }
        let gather = (1..CHARACTER_PARTS).any(|part| self.character_part(part).contains(&true))
            || character_inputs::TABLES
                .iter()
                .any(|&table| self.walks(table));
        self.queue_characters(
            0,
            active,
            None,
            if gather {
                characters::Roles::Gather
            } else {
                characters::Roles::Independent
            },
        );
    }

    pub(super) fn queue_characters(
        &mut self,
        part: usize,
        active: [bool; collector_characters::extended::characters::N],
        final_inputs: Option<Arc<acquisition::FinalInputsDispatch>>,
        roles: collector_characters::extended::characters::Roles<
            engine_allocation::SharedBox<
                collector_characters::extended::characters::census::RoleCensus,
            >,
        >,
    ) {
        let (base, state, _, force_full) = self.at();
        self.jobs.characters[part] = Some(queue!(
            self,
            acquisition::Job::Characters(acquisition::CharactersRequest {
                workers: Default::default(),
                final_inputs,
                context: collector_characters::extended::characters::CharactersCopyContext {
                    base,
                    game_state: state,
                    force_full,
                    active,
                },
                payload: decode::acquire_characters_job(part),
                roles,
            })
        ));
    }

    #[inline(never)]
    fn queue_projects(&mut self) {
        let (base, state, hour, force_full) = self.at();
        let mut request = self.frame.extended.take_gated_request(
            base,
            state,
            hour,
            force_full,
            unsafe { take_slice_store(self.shared, slicing::PROJECTS) },
            Some(engine_allocation::SharedBox::clone(&self.countries)),
        );
        let mut projects = request.take_projects();
        // SAFETY: one capture at a time; returned below after GatedProjects completes.
        projects.project_runtime = unsafe { (*self.shared.project_runtime_store.get()).take() };
        self.jobs.projects_rest = projects.take_rest().map(|(primary, aux, paths)| {
            [
                queue!(self, acquisition::Job::ProjectsRestPrimary(primary)),
                queue!(self, acquisition::Job::ProjectsRestAux(aux)),
                queue!(self, acquisition::Job::ProjectsRestPaths(paths)),
            ]
        });
        self.jobs.gated_projects =
            Some(queue!(self, acquisition::Job::GatedProjects(projects)));
        self.jobs.gated = Some(queue!(self, acquisition::Job::Gated(request)));
    }

    #[inline(never)]
    fn queue_raid_state(&mut self) {
        let (base, state, hour, force_full) = self.at();
        let shared = self.shared;
        let stores = unsafe {
            crate::extended::RaidStateStores {
                states: take_slice_store(shared, slicing::RAID_STATE),
                buildings: take_slice_store(shared, slicing::RAID_BUILDINGS),
                routes: take_slice_store(shared, slicing::TRADE_ROUTES),
            }
        };
        let mut request = self.frame.extended.take_raid_state_request(
            &self.countries,
            base,
            state,
            hour,
            force_full,
            stores,
        );
        let inputs = request.take_inputs();
        self.jobs.raid_state = Some(queue!(self, acquisition::Job::RaidState(request)));
        self.jobs.raid_state_inputs =
            Some(queue!(self, acquisition::Job::RaidStateInputs(inputs)));
    }

    fn queue_templates(&mut self) {
        let (base, state, hour, force_full) = self.at();
        self.jobs.templates = Some(queue!(
            self,
            acquisition::Job::Templates(self.frame.extended.take_templates_request(
                &self.countries,
                base,
                state,
                (hour, force_full),
            ))
        ));
    }

    fn queue_stability(&mut self) {
        if self.records_any(&collector_stability::country_stability::TABLES) {
            let (base, state, hour, force_full) = self.at();
            let store = unsafe { lend_slice(self.shared, slicing::STABILITY) };
            self.jobs.stability = Some(queue!(
                self,
                acquisition::Job::Stability(self.frame.extended.take_stability_request(
                    &self.countries,
                    base,
                    state,
                    hour,
                    force_full,
                    store,
                ))
            ));
        }
    }

    #[inline(never)]
    fn queue_intel_residual(&mut self, mut request: acquisition::IntelResidualRequest) {
        self.jobs.intel_residual_aux = Some(queue!(
            self,
            acquisition::Job::IntelResidualAux(request.take_aux())
        ));
        self.jobs.intel_residual =
            Some(queue!(self, acquisition::Job::IntelResidual(request)));
    }

    fn queue_countries(&mut self) {
        let (base, state, hour, force_full) = self.at();
        self.jobs.countries = Some(queue!(
            self,
            acquisition::Job::Countries(self.frame.extended.take_countries_request(
                &self.countries,
                base,
                state,
                &mut self.frame.countries,
                &mut self.frame.links,
                (hour, force_full),
                unsafe { self.shared.appearance_store.lend() },
            ))
        ));
    }

    #[inline(never)]
    fn queue_ordinary_parts(&mut self) {
        let (base, state, hour, force_full) = self.at();
        let parts = self.frame.extended.take_ordinary_parts(
            &self.countries,
            base,
            state,
            hour,
            collector_metadata::fixed_layout::task_force_eta_guard(
                self.frame.fixed_layout.as_ref(),
            ),
            crate::extended::NavalMissionLoan {
                force_full,
                fingerprints: unsafe { lend_slice(self.shared, slicing::NAVAL_MISSIONS) },
            },
        );
        self.jobs.ordinary_parts =
            parts.map(|part| Some(queue!(self, acquisition::Job::OrdinaryPart(part))));
    }

    fn queue_slow(&mut self) {
        let (base, state, hour, force_full) = self.at();
        let stores = unsafe { lend_slow_stores(self.shared) };
        self.jobs.slow = Some(queue!(
            self,
            acquisition::Job::Slow(self.frame.extended.take_slow_request(
                &self.countries,
                base,
                state,
                hour,
                force_full,
                stores,
            ))
        ));
    }

    fn queue_war_overview(&mut self) {
        if self.records_any(&collector_war_overview::war_overview::TABLES) {
            let (base, state, hour, force_full) = self.at();
            self.jobs.war_overview = Some(queue!(
                self,
                acquisition::Job::WarOverview(self.frame.extended.take_war_overview_request(
                    &self.countries,
                    base,
                    state,
                    hour,
                    force_full,
                ))
            ));
        }
    }

    fn queue_factions(&mut self) {
        let (base, state, _, force_full) = self.at();
        let shared = self.shared;
        let goals = self.records_any(&collector_factions::faction_goals::TABLES);
        let companions = self.records_any(&collector_factions::faction_companions::TABLES);
        if !goals {
            self.frame.faction_goals.failure = Some(NOT_RECORDED);
        }
        if !companions {
            self.frame.faction_companions.refuse(NOT_RECORDED);
        }
        self.jobs.factions = Some(queue!(
            self,
            acquisition::Job::Factions(acquisition_factions::Request {
                countries: engine_allocation::SharedBox::clone(&self.countries),
                factions: collector_states::acquisition_gather::Request {
                    base,
                    game_state: state,
                    payload: acquisition_factions::Names::take(
                        &mut self.frame.factions,
                        &mut self.frame.faction_names,
                    ),
                },
                members: collector_states::acquisition_gather::Request::take(
                    base,
                    state,
                    &mut self.frame.faction_members,
                ),
                goal_store: goals
                    .then(|| unsafe { shared.faction_goal_store.lend() })
                    .flatten(),
                goals: std::mem::take(&mut self.frame.faction_goals),
                companion_store: companions
                    .then(|| unsafe { shared.faction_companion_store.lend() })
                    .flatten(),
                companions: std::mem::take(&mut self.frame.faction_companions),
                force_full,
            })
        ));
    }

    fn queue_players(&mut self) {
        let context = collector_map_capture::map_capture::PlayersCopyContext {
            base: self.shared.base,
            game_state: self.state,
        };
        self.jobs.players = Some(queue!(
            self,
            acquisition::Job::Players(raw_request(
                &self.countries,
                context,
                decode::acquire_players_job(),
            ))
        ));
    }

    fn queue_air_stats(&mut self) {
        let (base, state, hour, force_full) = self.at();
        let due = self.walks(TableId::AirStatistics);
        let omitted = due && !self.records_any(&decode::AIR_STATS);
        if omitted {
            self.failures.air_stats = Some(NOT_RECORDED);
        }
        if !due || omitted {
            self.frame.extended.air_stats_pilot().stats_raw_mode = omitted;
            return;
        }
        let context = collector_air::extended::air::AirStatsCopyContext {
            base,
            game_state: state,
            hour,
            force_full,
        };
        self.jobs.air_stats = Some(queue!(
            self,
            acquisition::Job::AirStats(raw_request(
                &self.countries,
                context,
                decode::acquire_air_stats_job(),
            ))
        ));
    }

    fn queue_sunk(&mut self) {
        let (base, state, hour, force_full) = self.at();
        let due = self.walks(TableId::SunkShips);
        let omitted = due && !self.records_any(&decode::SUNK);
        self.frame.extended.sunk_pilot().sunk_raw_mode = due;
        if omitted {
            self.failures.sunk = Some(NOT_RECORDED);
        }
        if !due || omitted {
            return;
        }
        let context = collector_naval_history::extended::naval_history::SunkCopyContext {
            base,
            game_state: state,
            hour,
            force_full,
        };
        self.jobs.sunk = Some(queue!(
            self,
            acquisition::Job::Sunk(raw_request(
                &self.countries,
                context,
                decode::acquire_sunk_job(),
            ))
        ));
    }

    fn queue_radar(&mut self) {
        if self.schedule.radar {
            self.jobs.radar = Some(queue!(
                self,
                acquisition::Job::Radar(raw_request(
                    &self.countries,
                    self.radar_context,
                    decode::acquire_radar_job(),
                ))
            ));
        }
    }

    fn queue_projects_copy(&mut self) {
        if !self.schedule.projects {
            return;
        }
        if !self.records_any(&decode::PROJECTS) {
            self.failures.projects = Some(NOT_RECORDED);
            return;
        }
        let context = collector_projects::projects::ProjectsCopyContext {
            base: self.shared.base,
            game_state: self.state,
            active: true,
        };
        self.jobs.projects = Some(queue!(
            self,
            acquisition::Job::Projects(raw_request(
                &self.countries,
                context,
                decode::acquire_projects_job(),
            ))
        ));
    }

    fn queue_session(&mut self) {
        let (base, state, hour, force_full) = self.at();
        let due = self.walks(TableId::WorldTension);
        let omitted = due && !self.records_any(&decode::SESSION);
        if omitted {
            self.failures.session = Some(NOT_RECORDED);
        }
        if !due || omitted {
            self.frame.extended.session_pilot().raw_mode = omitted;
            return;
        }
        let context = collector_session::session::SessionCopyContext {
            base,
            game_state: state,
            hour,
            force_full,
        };
        self.jobs.session = Some(queue!(
            self,
            acquisition::Job::Session(raw_request(
                &self.countries,
                context,
                decode::acquire_session_job(),
            ))
        ));
    }

    fn queue_raids(&mut self) {
        let (base, state, hour, force_full) = self.at();
        if self.records_any(&collector_projects::raid_target_statuses::TABLES) {
            self.jobs.raid_targets = Some(queue!(
                self,
                acquisition::Job::RaidTargets(self.frame.extended.take_raid_targets_request(
                    &self.countries,
                    base,
                    state,
                    hour,
                    force_full,
                ))
            ));
        }
        let store = unsafe { take_slice_store(self.shared, slicing::RAID_LAUNCH) };
        self.jobs.raid_launch = Some(queue!(
            self,
            acquisition::Job::RaidLaunch(self.frame.extended.take_raid_launch_request(
                &self.countries,
                base,
                state,
                hour,
                force_full,
                store,
            ))
        ));
    }

    fn queue_air_relations(&mut self) {
        for part in 0..AIR_RELATION_PARTS {
            self.jobs.air_relations[part] = Some(queue!(
                self,
                acquisition::Job::AirRelations(self.frame.extended.take_air_relations_request(
                    &self.countries,
                    self.shared.base,
                    self.state,
                    part,
                ))
            ));
        }
    }

    fn queue_supply_trains(&mut self) {
        if !self.records_any(&collector_supply_trains::supply_trains::TABLES) {
            return;
        }
        let (base, state, hour, force_full) = self.at();
        for part in 0..SUPPLY_PARTS {
            let fingerprints = (part == 0)
                .then(|| unsafe { take_slice_store(self.shared, slicing::SUPPLY_TRAINS) });
            self.jobs.supply_trains[part] = Some(queue!(
                self,
                acquisition::Job::SupplyTrains(self.frame.extended.take_supply_trains_request(
                    &self.countries,
                    base,
                    state,
                    hour,
                    force_full,
                    part,
                    fingerprints,
                ))
            ));
        }
    }

    #[inline(never)]
    fn queue_combats(&mut self) {
        let progress = self.frame.extended.take_combat_progress();
        let recorded =
            self.records_any(&collector_land_events::extended::combat_progress::TABLES);
        let request =
            // SAFETY: The admitted hour owns this frame and takes its combat job once.
            unsafe {
                self.frame.map.take_combat_request(
                    self.shared.base,
                    self.state,
                    progress,
                    recorded,
                )
            };
        self.jobs.combats = Some(queue!(self, acquisition::Job::MapCombats(request)));
    }

    #[inline(never)]
    fn queue_scores_rails(&mut self) {
        let (base, state, hour, force_full) = self.at();
        let air_scores =
            unsafe { self.shared.raid_air_scores.lend() }.expect("raid air score loan");
        let mut request = self.frame.extended.take_scores_rails_request(
            &self.countries,
            base,
            state,
            hour,
            force_full,
            air_scores,
            unsafe { self.shared.rail_store.lend() },
        );
        let rails = request.take_rails();
        self.jobs.scores_rails = Some(queue!(self, acquisition::Job::ScoresRails(request)));
        self.jobs.rails = Some(queue!(self, acquisition::Job::Rails(rails)));
    }

    fn queue_air_supply(&mut self) {
        if self.walks(TableId::AirGroundCrews) && self.records_any(&[TableId::AirGroundCrews]) {
            self.jobs.air_supply = Some(queue!(
                self,
                acquisition::Job::AirSupply(self.frame.extended.take_air_supply_request(
                    &self.countries,
                    self.shared.base,
                    self.state,
                ))
            ));
        }
    }

    fn queue_capitulation(&mut self) {
        let context = collector_intel::intel::CapitulationCopyContext {
            base: self.shared.base,
            game_state: self.state,
        };
        self.jobs.capitulation = Some(queue!(
            self,
            acquisition::Job::Capitulation(raw_request(
                &self.countries,
                context,
                decode::acquire_capitulation_job(),
            ))
        ));
    }

    fn queue_relations(
        &mut self,
        context: collector_intel::intel::RelationsCopyContext,
        selection: Option<collector_certificates::slicing::SliceSelection>,
    ) {
        if self.schedule.relations {
            let fingerprints = unsafe { take_slice_store(self.shared, slicing::RELATIONS) };
            self.jobs.relations = Some(queue!(
                self,
                acquisition::Job::Relations(acquisition::RelationsRequest {
                    workers: Default::default(),
                    countries: engine_allocation::SharedBox::clone(&self.countries),
                    context,
                    payload: {
                        let mut payload = decode::acquire_relations_job();
                        payload.selection = selection;
                        payload.fingerprints = Some(fingerprints);
                        payload
                    },
                })
            ));
        }
    }

    #[inline(never)]
    fn queue_weather(&mut self) {
        let mut payload = decode::acquire_weather_job();
        // SAFETY: the capture; the previous capture returned it.
        payload.carry = unsafe { &mut *self.shared.weather_carry.get() }.take();
        if let Some(carry) = payload.carry.as_mut() {
            carry.begin(
                self.clock.hour,
                self.force_full,
                collector_observers::country_input_changes::weather_writes(),
            );
        }
        let context = collector_weather::weather::WeatherCopyContext {
            game_state: self.state,
            base: self.shared.base,
        };
        self.jobs.weather = Some(queue!(
            self,
            acquisition::Job::Weather(raw_request(&self.countries, context, payload))
        ));
    }

    fn queue_wars(&mut self) {
        self.jobs.wars = Some(queue!(
            self,
            acquisition::Job::Wars({
                let mut request =
                    self.frame
                        .take_wars_request(&self.countries, self.shared.base, self.state);
                request.store = unsafe { self.shared.war_store.lend() };
                request
            })
        ));
    }
}
