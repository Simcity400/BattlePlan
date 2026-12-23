use super::*;

#[derive(Default)]
pub(in crate::sampling) struct Reports {
    pub(super) air_bases: collector_air::extended::air::AirBasesCopyReport,
    pub(super) air_stats: collector_air::extended::air::AirStatsCopyReport,
    pub(super) air_wing: collector_air::extended::air::AirWingCopyReport,
    pub(super) capitulation: collector_intel::intel::CapitulationCopyReport,
    pub(super) characters:
        [collector_characters::extended::characters::CharactersCopyReport; CHARACTER_PARTS],
    pub(super) divisions: DivisionsCopyReport,
    pub(super) economy: collector_economy::economy::EconomyRestCopyReport,
    pub(super) intel: collector_air::extended::fog::IntelCopyReport,
    pub(super) lexical: collector_lexical::lexical::LexicalCopyReport,
    pub(super) naval: collector_naval_history::extended::naval_history::NavalCopyReport,
    pub(super) players: collector_map_capture::map_capture::PlayersCopyReport,
    pub(super) projects: collector_projects::projects::ProjectsCopyReport,
    pub(super) radar: collector_air::extended::fog::RadarCopyReport,
    pub(super) relations: collector_intel::intel::RelationsCopyReport,
    pub(super) session: collector_session::session::SessionCopyReport,
    pub(super) sunk: collector_naval_history::extended::naval_history::SunkCopyReport,
    pub(super) supremacy: collector_naval_history::extended::naval_history::SupremacyCopyReport,
    pub(super) weather: collector_weather::weather::WeatherCopyReport,
    pub(super) world: acquisition::WorldReport,
}

impl Reports {
    pub(in crate::sampling) fn admit(&self, job: &mut decode::DecodeJob) {
        job.air_bases_refresh = self.air_bases.raw_ok;
        job.air_stats_refresh = self.air_stats.raw_ok;
        job.air_wing_refresh = self.air_wing.raw_ok;
        job.capitulation_refresh = self.capitulation.raw_ok;
        job.characters_refresh = self.characters.map(|report| report.raw_ok);
        job.construction_rest_refresh = self.world.construction.raw_ok;
        job.divisions_refresh = self.divisions.raw_ok;
        job.economy_rest_refresh = self.economy.raw_ok;
        job.intel_refresh = self.intel.raw_ok;
        job.lexical_refresh = self.lexical.raw_ok;
        job.naval_refresh = self.naval.raw_ok;
        job.players_refresh = self.players.raw_ok;
        job.production_rest_refresh = self.world.production.raw_ok;
        job.projects_refresh = self.projects.raw_ok;
        job.radar_refresh = self.radar.raw_ok;
        job.relations_refresh = self.relations.raw_ok;
        job.session_refresh = self.session.raw_ok;
        job.sunk_refresh = self.sunk.raw_ok;
        job.supremacy_refresh = self.supremacy.raw_ok;
        job.weather_refresh = self.weather.raw_ok;
    }

    fn time_tables(&self, shared: &Shared, table_ns: &mut [u64; TABLE_COUNT]) {
        let mut time = |copied: bool, tables: &[TableId], ticks: &[u64]| {
            if copied {
                for (table, ticks) in tables.iter().zip(ticks) {
                    table_ns[table.index()] = shared.ns(*ticks as i64);
                }
            }
        };
        time(
            self.relations.raw_ok,
            &decode::RELATIONS,
            &self.relations.copy_ticks,
        );
        for (part, report) in self.characters.iter().enumerate() {
            for (slot, table) in decode::CHARACTERS.iter().enumerate() {
                if collector_characters::extended::characters::PART_MASKS[part][slot] {
                    time(
                        report.raw_ok,
                        std::slice::from_ref(table),
                        &report.copy_ticks[slot..],
                    );
                }
            }
        }
        time(
            self.projects.raw_ok,
            &decode::PROJECTS,
            &self.projects.copy_ticks,
        );
        time(
            self.lexical.raw_ok,
            &decode::LEXICAL,
            &self.lexical.copy_ticks,
        );
        time(
            self.divisions.raw_ok,
            &decode::DIVISIONS[1..],
            &self.divisions.copy_ticks[1..],
        );
        time(
            self.air_wing.raw_ok,
            &decode::AIR_WING,
            &self.air_wing.copy_ticks,
        );
        time(
            self.air_stats.raw_ok,
            &decode::AIR_STATS,
            &self.air_stats.copy_ticks,
        );
        time(
            self.naval.raw_ok,
            &decode::NAVAL_ORDER,
            &self.naval.copy_ticks,
        );
        time(
            self.players.raw_ok,
            &decode::PLAYERS,
            &self.players.copy_ticks,
        );
        time(
            self.session.raw_ok,
            &decode::SESSION,
            &self.session.copy_ticks,
        );
        time(
            self.world.production.raw_ok,
            &decode::PRODUCTION_REST,
            &self.world.production.copy_ticks,
        );
        for (table, ticks) in decode::CONSTRUCTION_REST
            .iter()
            .zip(&self.world.construction.copy_ticks)
        {
            time(
                self.world.construction.raw_ok && *table != TableId::StateResistance,
                std::slice::from_ref(table),
                std::slice::from_ref(ticks),
            );
        }
        time(
            self.economy.raw_ok,
            &decode::ECONOMY_REST,
            &self.economy.copy_ticks,
        );
        time(
            self.air_bases.raw_ok,
            &decode::AIR_BASES,
            &self.air_bases.copy_ticks,
        );
        time(
            self.supremacy.raw_ok,
            &decode::SUPREMACY,
            &self.supremacy.copy_ticks,
        );
        time(self.sunk.raw_ok, &decode::SUNK, &self.sunk.copy_ticks);
        time(self.radar.raw_ok, &decode::RADAR, &self.radar.copy_ticks);
        time(self.intel.raw_ok, &decode::INTEL, &self.intel.copy_ticks);
        time(
            self.weather.raw_ok,
            &decode::WEATHER,
            &self.weather.copy_ticks,
        );
        time(
            self.capitulation.raw_ok,
            &decode::CAPITULATION,
            &self.capitulation.copy_ticks,
        );
        if self.air_wing.raw_ok {
            for (table, ticks) in [
                (TableId::AirWings, self.air_wing.transport_ticks),
                (
                    TableId::CountryGameScoreInputs,
                    self.air_wing.game_score_ticks[0],
                ),
                (
                    TableId::AirWingGameScoreStats,
                    self.air_wing.game_score_ticks[1],
                ),
            ] {
                let ns = &mut table_ns[table.index()];
                *ns = ns.saturating_add(shared.ns(ticks as i64));
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Failures {
    pub(super) air_bases: Refusal,
    pub(super) air_stats: Refusal,
    pub(super) air_wings: Refusal,
    pub(super) capitulation: Refusal,
    pub(super) characters: [Refusal; CHARACTER_PARTS],
    pub(super) division_inputs: Refusal,
    pub(super) divisions: Refusal,
    pub(super) economy: Refusal,
    pub(super) intel: Refusal,
    pub(super) lexical: Refusal,
    pub(super) naval: Refusal,
    pub(super) players: Refusal,
    pub(super) projects: Refusal,
    pub(super) radar: Refusal,
    pub(super) relations: Refusal,
    pub(super) session: Refusal,
    pub(super) sunk: Refusal,
    pub(super) supremacy: Refusal,
    pub(super) weather: Refusal,
    pub(super) world: Refusal,
}

pub(in crate::sampling) struct Settled {
    pub(in crate::sampling) hour: i32,
    pub(in crate::sampling) force_full: bool,
    pub(in crate::sampling) setup_ended: i64,
    pub(in crate::sampling) jobs_ended: i64,
}

impl Settled {
    pub(in crate::sampling) fn time(
        &self,
        shared: &Shared,
        phases: &mut HourPhases,
        dispatched: i64,
        game_elapsed: i64,
    ) {
        let setup = shared.ns(self.setup_ended - dispatched);
        phases.setup_ns = setup.saturating_sub(phases.frame_grow_ns);
        phases.parallel_ns = shared.ns(self.jobs_ended - self.setup_ended);
        phases.residual_ns = shared.ns(dispatched + game_elapsed - self.jobs_ended);
        phases.slowest_join = SLOWEST_JOIN.take();
        phases.variant = collector_production::production::design_changes::drain_profile();
        phases.variant_drain_ns = shared
            .ns(crate::acquisition_jobs::VARIANT_DRAIN_TICKS.swap(0, Ordering::Relaxed) as i64);
        #[cfg(feature = "callback_profile")]
        {
            let profile = &shared.profile;
            profile.setup_ns.fetch_add(setup, Ordering::Relaxed);
            profile
                .parallel_ns
                .fetch_add(phases.parallel_ns, Ordering::Relaxed);
            profile
                .residual_ns
                .fetch_add(phases.residual_ns, Ordering::Relaxed);
            profile.calls.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl<M: Memory> Hour<'_, M> {
    pub(super) fn refuse_failed_early(&mut self) {
        let extended = &mut self.frame.extended;
        for (part, failure) in self.failures.characters.into_iter().enumerate() {
            if let Some(reason) = failure {
                let active = std::array::from_fn(|index| {
                    self.schedule.character_tables[index]
                        && collector_characters::extended::characters::PART_MASKS[part][index]
                });
                extended
                    .characters_pilot()
                    .fail_character_tables(active, reason);
            }
        }
        if let Some(reason) = self.failures.relations {
            extended
                .relations_pilot()
                .fail_relations_capture(self.schedule.relation_tables, reason);
        }
        if let Some(reason) = self.failures.air_bases {
            extended.air_bases_pilot().fail_air_bases_capture(reason);
        }
    }

    pub(super) fn refuse_failed(&mut self) {
        let extended = &mut self.frame.extended;
        if let Some(reason) = self.failures.supremacy {
            extended.supremacy_pilot().fail_supremacy_capture(reason);
        }
        if let Some(reason) = self.failures.sunk {
            extended.sunk_pilot().fail_sunk_capture(reason);
        }
        if let Some(reason) = self.failures.radar {
            extended.radar_pilot().fail_radar_capture(reason);
        }
        if let Some(reason) = self.failures.intel {
            extended.intel_pilot().fail_intel_capture(reason);
        }
        if let Some(reason) = self.failures.capitulation {
            extended
                .capitulation_pilot()
                .fail_capitulation_capture(reason);
        }
        if let Some(reason) = self.failures.weather {
            extended.weather_pilot().fail_weather_capture(reason);
        }
        if let Some(reason) = self.failures.projects {
            extended
                .projects_pilot()
                .fail_projects_capture(self.schedule.projects, reason);
        }
        if let Some(reason) = self.failures.lexical {
            extended.lexical_pilot().fail_lexical_capture(reason);
        }
        if let Some(reason) = self.failures.session {
            extended.session_pilot().fail_session_capture(reason);
        }
        if let Some(reason) = self.failures.air_bases {
            extended.radar_pilot().fail_registrations_capture(reason);
        }
        if let Some(reason) = self.failures.air_wings {
            extended.game_score_pilot().fail_air(reason);
            extended.air_wing_pilot().fail_air_wing_capture(reason);
        }
        if let Some(reason) = self.failures.air_stats {
            extended.air_stats_pilot().fail_air_stats_capture(reason);
        }
        if let Some(reason) = self.failures.naval {
            extended.naval_pilot().fail_naval_capture(reason);
            extended.install_reserved_land_certificate();
        }
    }

    pub(super) fn time_tables(&mut self) {
        for table in extended::PACK_TABLES {
            if table == TableId::StateResistance {
                continue;
            }
            let index = table.index();
            self.frame.table_ns[index] =
                exported_table_ticks(table, self.walks(table), self.ticks[index])
                    .map_or(0, |ticks| self.shared.ns(ticks as i64));
        }
        self.reports
            .time_tables(self.shared, &mut self.frame.table_ns);
        self.frame.country_cache_ns = self.shared.ns(self.costs.cache_prepare_ticks);
        self.frame.table_ns[2] += self.frame.country_cache_ns;
    }
}
