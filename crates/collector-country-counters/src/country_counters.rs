use super::{country_naval_movement_inputs as naval, reserved_visibility};
use crate::{
    clock::qpc,
    table_capture::{Arena, CaptureRows},
    table_conversion::{table, table_iter, unavailable},
};
use engine_native_memory::{Memory, walk::Outcome};
use engine_native::{
    ccountry,
    cname_group_member,
    crelation::status as crelation_status,
    cship,
};
use collector_projection::projection::{Projection, project_table, scalar_table};
use engine_native_parts::creference_registry;
use replay_data::rows::{
    CountryAttackModifiers, CountryCivilWarRow, CountryCounterInputRow, CountryMovementModifiers,
    ManpowerReferences, Recorded, Retired, RowCodec, TableId, Witnessed, tables,
};
use replay_frame::frame::{TableInput, TableView};

mod carry;
pub use carry::CounterStore;

pub const N: usize = 2;
pub const TABLES: [TableId; N] = [TableId::CountryCounterInputs, TableId::CountryCivilWars];

fn elapsed(begin: i64) -> u64 {
    qpc().saturating_sub(begin).max(0) as u64
}

pub struct Navies {
    holder: naval::Captured,
    ticks: Option<u64>,
}

impl Navies {
    pub fn vacant() -> Self {
        Self {
            holder: naval::Captured::new(Default::default()),
            ticks: None,
        }
    }

    pub fn allocated_bytes(&self) -> usize {
        self.holder.allocated_bytes()
    }

    pub fn begin<'a, M: Memory>(
        &mut self,
        memory: &'a M,
        base: usize,
        state: usize,
        hour: i32,
        launch: &mut naval::Launch,
    ) -> engine_naval_history::country_naval_movement_inputs::Reader<'a, M> {
        let _reads = crate::read_accounting::table(TABLES[0]);
        let begin = qpc();
        let reader = self.holder.begin(memory, base, state, Some(hour), launch);
        self.ticks = Some(elapsed(begin));
        reader
    }

    pub fn ticks(&self) -> u64 {
        self.ticks.unwrap_or(0)
    }

    pub fn holder(&mut self) -> &mut naval::Captured {
        &mut self.holder
    }

    pub fn finish(&mut self) {
        self.holder.finish();
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct Capacities {
    rows: usize,
    civil_wars: usize,
    states: usize,
    leaders: usize,
    neighbors: usize,
    policies: usize,
    co_belligerents: usize,
    pride_names: usize,
    naval: naval::Capacities,
}

collector_primitives::capacity_max!(Capacities {
    rows,
    civil_wars,
    states,
    leaders,
    neighbors,
    policies,
    co_belligerents,
    pride_names,
    naval,
});

impl Capacities {
    pub fn raise_for_pride_names(&mut self, bytes: usize) {
        crate::country_scale::raise(&mut self.pride_names, crate::country_scale::rows(bytes, 1));
    }

    pub fn raise_for_physical_navies(&mut self, demand: naval::Capacities) {
        self.naval.raise(demand);
    }
    pub fn raise_for_co_belligerents(&mut self, targets: usize) {
        crate::country_scale::raise(
            &mut self.co_belligerents,
            crate::country_scale::rows(targets, 1),
        );
    }

    pub fn raise_for_effect_rosters(&mut self, demand: ccountry::EffectRosterDemand) {
        crate::country_scale::raise(
            &mut self.neighbors,
            crate::country_scale::rows(demand.neighbors, 1),
        );
        crate::country_scale::raise(
            &mut self.policies,
            crate::country_scale::rows(demand.policies, 1),
        );
    }

    pub fn raise_for_countries(&mut self, slots: usize) {
        crate::country_scale::raise(&mut self.rows, crate::country_scale::rows(slots, 1));
    }

    pub fn raise_for_civil_wars(&mut self, entries: usize) {
        crate::country_scale::raise(&mut self.civil_wars, crate::country_scale::rows(entries, 1));
    }

    pub fn raise_for_rosters(&mut self, rosters: ccountry::RosterDemand) {
        let raise = crate::country_scale::raise;
        let rows = crate::country_scale::rows;
        raise(&mut self.states, rows(rosters.states, 1));
        raise(&mut self.leaders, rows(rosters.leaders, 1));
    }
}

pub struct Captured {
    rows: CaptureRows<ccountry::CounterInputsRow>,
    civil_wars: CaptureRows<ccountry::CivilWarRow>,
    states: Arena<u32>,
    leaders: Arena<u64>,
    neighbors: Arena<u32>,
    policies: Arena<u32>,
    relations: Arena<RelationRow>,
    co_belligerents: Arena<u32>,
    pride_names: Arena<u8>,
    naval: naval::Captured,
    manpower_references: std::sync::Mutex<Vec<(u32, ManpowerReferences)>>,
}

#[derive(Default, Clone, Copy)]
struct RelationRow {
    pride_name: Option<cname_group_member::Span>,
    pride_name_reason: Option<&'static str>,
    co_belligerents: Option<ccountry::RosterSpan>,
    zero_war: Option<[u8; 2]>,
    co_reason: Option<&'static str>,
    zero_reason: Option<&'static str>,
    zero_subject: Option<replay_data::rows::ZeroSubjectInputs>,
    zero_subject_reason: Option<&'static str>,
    forward_visibility: Option<replay_data::rows::ReverseZeroVisibilityInputs>,
    forward_visibility_reason: Option<&'static str>,
    forward_visibility_failures: [Option<&'static str>; 4],
}

impl Captured {
    pub fn vacant() -> Self {
        Self::with_capacities(&Capacities {
            rows: 0,
            civil_wars: 0,
            ..Default::default()
        })
    }

    pub fn with_capacities(capacity: &Capacities) -> Self {
        Self {
            rows: CaptureRows::new(capacity.rows),
            civil_wars: CaptureRows::new(capacity.civil_wars),
            states: Arena::new(capacity.states),
            leaders: Arena::new(capacity.leaders),
            neighbors: Arena::new(capacity.neighbors),
            policies: Arena::new(capacity.policies),
            relations: Arena::new(capacity.rows),
            co_belligerents: Arena::new(capacity.co_belligerents),
            pride_names: Arena::new(capacity.pride_names),
            naval: naval::Captured::new(capacity.naval),
            manpower_references: std::sync::Mutex::new(Vec::new()),
        }
    }
    pub fn reset(&mut self) {
        self.rows.reset();
        self.civil_wars.reset();
        self.states.reset();
        self.leaders.reset();
        self.neighbors.reset();
        self.policies.reset();
        self.relations.reset();
        self.co_belligerents.reset();
        self.pride_names.reset();
        self.naval.reset();
    }
    pub fn fail(&mut self) {
        let demand = self.naval.required();
        self.reset();
        self.naval.retain_required(demand);
    }

    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes()
            + self.civil_wars.allocated_bytes()
            + self.states.allocated_bytes()
            + self.leaders.allocated_bytes()
            + self.neighbors.allocated_bytes()
            + self.policies.allocated_bytes()
            + self.relations.allocated_bytes()
            + self.co_belligerents.allocated_bytes()
            + self.pride_names.allocated_bytes()
            + self.naval.allocated_bytes()
            + {
                let cache = self.manpower_references.lock().unwrap();
                cache.capacity() * size_of::<(u32, ManpowerReferences)>()
                    + cache
                        .iter()
                        .map(|(_, values)| values.allocated_bytes())
                        .sum::<usize>()
            }
    }
    pub fn grow(&mut self, capacity: &mut Capacities) {
        self.rows.grow(&mut capacity.rows);
        self.civil_wars.grow(&mut capacity.civil_wars);
        self.states.grow(&mut capacity.states);
        self.leaders.grow(&mut capacity.leaders);
        self.neighbors.grow(&mut capacity.neighbors);
        self.policies.grow(&mut capacity.policies);
        self.relations.grow(&mut capacity.rows);
        self.co_belligerents.grow(&mut capacity.co_belligerents);
        self.pride_names.grow(&mut capacity.pride_names);
        self.naval.grow(&mut capacity.naval);
    }
    pub fn take_navies(&mut self) -> Navies {
        Navies {
            holder: std::mem::replace(&mut self.naval, naval::Captured::new(Default::default())),
            ticks: None,
        }
    }

    pub fn restore_navies(&mut self, navies: Navies) {
        self.naval = navies.holder;
    }



    pub fn capture_carried(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        reverse: Option<reserved_visibility::Request<'_>>,
        mut store: Option<&mut CounterStore>,
    ) -> [u64; N] {
        let mut ticks = [0; N];
        {
            let _reads = crate::read_accounting::table(TABLES[0]);
            let begin = qpc();
            if let Some(store) = store.as_deref_mut() {
                store.begin(memory, base, state);
            }
            let mut rosters = ccountry::CounterRosters {
                capture_sent_expeditionaries: store.as_deref().map_or(
                    false,
                    CounterStore::has_certificate,
                ),
                states: engine_native_memory::walk::Buffer::Growing(&mut self.states.first),
                leaders: engine_native_memory::walk::Buffer::Growing(&mut self.leaders.first),
                state_len: 0,
                leader_len: 0,
                required: Default::default(),
            };
            let mut effects = ccountry::EffectRosters {
                neighbors: engine_native_memory::walk::Buffer::Growing(&mut self.neighbors.first),
                policies: engine_native_memory::walk::Buffer::Growing(&mut self.policies.first),
                neighbor_len: 0,
                policy_len: 0,
                required: Default::default(),
            };
            let mut prefix_reader = None;
            self.rows.outcome = match store.as_deref_mut() {
                Some(store) => ccountry::walk_counter_inputs_carried(
                    memory,
                    base,
                    state,
                    &mut self.rows.rows,
                    &mut rosters,
                    &mut effects,
                    &mut prefix_reader,
                    &mut |country: engine_native_memory::country_identity::Country,
                          rosters: &mut ccountry::CounterRosters<'_>,
                          effects: &mut ccountry::EffectRosters<'_>| {
                        store.offer(memory, country, rosters, effects)
                    },
                ),
                None => ccountry::walk_counter_inputs_with_effect_rosters_observed(
                    memory,
                    base,
                    state,
                    &mut self.rows.rows,
                    &mut rosters,
                    &mut effects,
                    &mut prefix_reader,
                ),
            };
            self.states.len = rosters.state_len;
            self.states.required = rosters.required.states;
            self.leaders.len = rosters.leader_len;
            self.leaders.required = rosters.required.leaders;
            self.neighbors.len = effects.neighbor_len;
            self.neighbors.required = effects.required.neighbors;
            self.policies.len = effects.policy_len;
            self.policies.required = effects.required.policies;
            let reverse_ticks = self.capture_relations_with_reverse(
                memory,
                base,
                state,
                reverse,
                prefix_reader.as_ref(),
                store.as_deref(),
            );
            if let Some(store) = store {
                store.finish(self);
            }
            ticks[0] = elapsed(begin).saturating_sub(reverse_ticks);
        }
        {
            let _reads = crate::read_accounting::table(TABLES[1]);
            let begin = qpc();
            self.civil_wars.outcome =
                ccountry::walk_civil_wars(memory, base, state, &mut self.civil_wars.rows);
            ticks[1] = qpc().saturating_sub(begin).max(0) as u64;
        }
        ticks
    }

    fn capture_relations_with_reverse<M: Memory>(
        &mut self,
        memory: &M,
        base: usize,
        state: usize,
        mut reverse: Option<reserved_visibility::Request<'_>>,
        prefix_reader: Option<&Result<ccountry::Reader<'_, M>, &'static str>>,
        store: Option<&CounterStore>,
    ) -> u64 {
        self.relations.reset();
        self.co_belligerents.reset();
        self.pride_names.reset();
        let len = self.rows.outcome.len();
        self.relations.required = len;
        if let Err(reason) =
            engine_native_memory::walk::Buffer::Growing(&mut self.relations.first).ensure(len)
        {
            self.rows.outcome = Outcome::Unavailable { reason };
            return 0;
        }
        let source = reverse.as_mut().and_then(|request| {
            request.capture.prepare(
                memory,
                request.hour,
                request.observation.take(),
                request.prefix_ready,
            )
        });
        let positive_reader = (len != 0).then(|| ccountry::Reader::new(memory, base, state));
        let countries = positive_reader.as_ref().or(prefix_reader);
        if let (Some(request), Some(source)) = (reverse.as_mut(), source.as_ref()) {
            request.capture.capture_cell(
                source,
                memory,
                base,
                countries.and_then(|countries| countries.as_ref().ok()),
                0,
                None,
            );
        }
        if len == 0 {
            return reverse
                .as_ref()
                .map_or(0, |request| request.capture.ticks());
        }
        let countries = countries.expect("nonempty positive prefix above");
        let mut references = creference_registry::ScopedResolver::new(base);
        for (index, prefix) in self.rows.rows.iter().take(len).enumerate() {
            let Some(row) = self.relations.first.get_mut(index) else {
                break;
            };
            *row = RelationRow::default();
            match capture_pride_name(
                memory,
                base,
                prefix.pride_of_the_fleet,
                &mut references,
                &mut self.pride_names,
            ) {
                Ok(span) => row.pride_name = span,
                Err(reason) => row.pride_name_reason = Some(reason),
            }
            let country = countries
                .as_ref()
                .map_err(|&reason| reason)
                .and_then(|countries| countries.resolve(prefix.country));
            let country = match country {
                Ok(country) => country,
                Err(reason) => {
                    row.co_reason = Some(reason);
                    row.zero_reason = Some(reason);
                    row.zero_subject_reason = Some(reason);
                    row.forward_visibility_reason = Some(reason);
                    self.relations.len = index + 1;
                    continue;
                }
            };
            if let Some((held, targets)) =
                store.and_then(|store| store.carried_relation(index, len, prefix.country))
            {
                let start = self.co_belligerents.len;
                let mut output = engine_native_memory::walk::Buffer::GrowingFrom(&mut self.co_belligerents.first, start);
                if output.ensure(targets.len()) == Ok(true) && targets.len() <= output.len() {
                    output[..targets.len()].copy_from_slice(targets);
                    *row = RelationRow {
                        pride_name: row.pride_name,
                        pride_name_reason: row.pride_name_reason,
                        co_belligerents: Some(ccountry::RosterSpan {
                            start,
                            count: targets.len(),
                        }),
                        ..held
                    };
                    self.co_belligerents.len += targets.len();
                    self.co_belligerents.required =
                        self.co_belligerents.required.saturating_add(targets.len());
                    if let (Some(request), Some(source)) = (reverse.as_mut(), source.as_ref()) {
                        request.capture.capture_cell(
                            source,
                            memory,
                            base,
                            countries.as_ref().ok(),
                            country.canonical_slot,
                            None,
                        );
                    }
                    self.relations.len = index + 1;
                    continue;
                }
            }
            let mut forward = crelation_status::ForwardZeroObservation::default();
            let targets = {
                engine_native_memory::walk::Buffer::GrowingFrom(
                    &mut self.co_belligerents.first,
                    self.co_belligerents.len,
                )
            };
            let inputs = crelation_status::co_belligerent_inputs_observed_buffer(
                memory,
                base,
                countries.as_ref().expect("authenticated above"),
                country,
                targets,
                &mut forward,
            );
            let visibility = crelation_status::forward_zero_visibility_inputs(
                memory,
                base,
                countries.as_ref().expect("authenticated above"),
                &mut forward,
            );
            row.forward_visibility_reason = visibility.value.err();
            row.forward_visibility_failures = visibility.failures;
            row.forward_visibility =
                visibility
                    .value
                    .ok()
                    .map(|value| replay_data::rows::ReverseZeroVisibilityInputs {
                        target: value.target,
                        war: value.war,
                        subject: value.subject.map(|subject| {
                            replay_data::rows::ZeroSubjectInputs {
                                relation_type: subject.relation_type,
                                parties: subject.parties,
                            }
                        }),
                        military_access: value.military_access,
                    });
            if let (Some(request), Some(source)) = (reverse.as_mut(), source.as_ref()) {
                request.capture.capture_cell(
                    source,
                    memory,
                    base,
                    countries.as_ref().ok(),
                    country.canonical_slot,
                    Some(&forward),
                );
            }
            self.co_belligerents.required = self
                .co_belligerents
                .required
                .saturating_add(inputs.required_targets);
            match inputs.targets {
                Ok(count) => {
                    row.co_belligerents = Some(ccountry::RosterSpan {
                        start: self.co_belligerents.len,
                        count,
                    });
                    self.co_belligerents.len += count;
                }
                Err(reason) => row.co_reason = Some(reason),
            }
            match inputs.zero_war {
                Ok(value) => row.zero_war = Some(value),
                Err(reason) => row.zero_reason = Some(reason),
            }
            match inputs.zero_subject {
                Ok(value) => {
                    row.zero_subject_reason = value.read_refusal();
                    row.zero_subject = Some(replay_data::rows::ZeroSubjectInputs {
                        relation_type: value.relation_type,
                        parties: value.parties,
                    });
                }
                Err(reason) => row.zero_subject_reason = Some(reason),
            }
            self.relations.len = index + 1;
        }
        reverse
            .as_ref()
            .map_or(0, |request| request.capture.ticks())
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [self.rows.outcome, self.civil_wars.outcome]
    }

    pub fn table_inputs(
        &self,
        mut projection: Option<&mut Projection<'_>>,
    ) -> [TableInput; N] {
        [
            self.counter_input(projection.as_deref_mut()),
            scalar_table::<tables::CountryCivilWars, _>(
                projection,
                self.civil_wars.outcome,
                &self.civil_wars.rows,
                |r| {
                    RowCodec::key(&CountryCivilWarRow {
                        country: r.country,
                        ordinal: r.ordinal,
                        target: r.target,
                    })
                },
                |r| CountryCivilWarRow {
                    country: r.country,
                    ordinal: r.ordinal,
                    target: r.target,
                },
            ),
        ]
    }

    pub fn tables(&self) -> [TableView; N] {
        [
            self.counter_table(),
            table::<tables::CountryCivilWars, _>(
                self.civil_wars.outcome,
                &self.civil_wars.rows,
                |r| CountryCivilWarRow {
                    country: r.country,
                    ordinal: r.ordinal,
                    target: r.target,
                },
            ),
        ]
    }

    fn counter_row(&self, index: usize, r: &ccountry::CounterInputsRow) -> CountryCounterInputRow {
        let relation = self
            .relations
            .first
            .get(index)
            .filter(|_| index < self.relations.len);
        CountryCounterInputRow {
            directed_wars: Recorded::Value(None),
            country: r.country,
            recruitment_modifiers: Recorded::Value(r.recruitment_modifiers),
            air_modifiers: Recorded::Value(r.air_modifiers),
            air_combat_modifiers_known: (r.air_combat_modifiers.is_some()).into(),
            air_superiority_efficiency: (r
                .air_combat_modifiers
                .and_then(|values| values[0]))
            .into(),
            air_intercept_efficiency: (r.air_combat_modifiers.and_then(|values| values[1])).into(),
            air_cas_efficiency: (r.air_combat_modifiers.and_then(|values| values[2])).into(),
            air_nav_efficiency: (r.air_combat_modifiers.and_then(|values| values[3])).into(),
            air_attack_factor: (r.air_combat_modifiers.and_then(|values| values[4])).into(),
            air_defence_factor: (r.air_combat_modifiers.and_then(|values| values[5])).into(),
            air_strategic_bomber_defence_factor: (r
                .air_combat_modifiers
                .and_then(|values| values[6]))
            .into(),
            mines_effect_reduction: Recorded::Value(r.mines_effect_reduction),
            naval_detection: Recorded::Value(r.naval_detection),
            attack: Recorded::Value(Witnessed(None)),
            attack_modifiers: Recorded::Value(r.attack_modifiers.map(|[night, bunker]| {
                CountryAttackModifiers {
                    land_night_attack: night,
                    land_bunker_effectiveness_factor: bunker,
                }
            })),
            combat_width_factor: Recorded::Value(
                r.movement_modifiers.and_then(|entries| entries[6]),
            ),
            movement_modifiers: Recorded::Value(r.movement_modifiers.map(
                |[
                    army_speed_factor,
                    army_armor_speed_factor,
                    attrition,
                    winter_attrition_factor,
                    heat_attrition_factor,
                    out_of_supply_factor,
                    _combat_width_factor,
                    special_forces_out_of_supply_factor,
                    army_attack_speed_factor,
                    army_retreat_speed_factor,
                ]| CountryMovementModifiers {
                    army_speed_factor,
                    army_armor_speed_factor,
                    attrition,
                    winter_attrition_factor,
                    heat_attrition_factor,
                    out_of_supply_factor,
                    special_forces_out_of_supply_factor,
                    army_attack_speed_factor,
                    army_retreat_speed_factor,
                },
            )),
            pride_of_the_fleet: r.pride_of_the_fleet,
            owned_state_count: r.owned_state_count,
            controlled_state_count: r.controlled_state_count,
            first_division: r.first_division,
            owned_states: Recorded::Value(r.state_rosters.map(|spans| self.state_list(spans[0]))),
            controlled_states: Recorded::Value(
                r.state_rosters.map(|spans| self.state_list(spans[1])),
            ),
            core_states: Recorded::Value(r.state_rosters.map(|spans| self.state_list(spans[2]))),
            army_leaders: Recorded::Value(r.leader_rosters.map(|spans| self.leader_list(spans[0]))),
            sent_expeditionaries: Recorded::Value(
                r.sent_expeditionaries
                    .and_then(|span| self.manpower_reference_list(r.country, span)),
            ),
            navy_leaders: Recorded::Value(r.leader_rosters.map(|spans| self.leader_list(spans[1]))),
            mio_policies: Recorded::Value(
                r.mio_policies
                    .and_then(|span| self.effect_list(&self.policies, span)),
            ),
            neighbors: Recorded::Value(
                r.neighbors
                    .and_then(|span| self.effect_list(&self.neighbors, span)),
            ),
            co_belligerents: Recorded::Value(
                relation
                    .and_then(|row| row.co_belligerents)
                    .and_then(|span| self.effect_list(&self.co_belligerents, span)),
            ),
            zero_war: Recorded::Value(relation.and_then(|row| row.zero_war)),
            movement: Recorded::Value(Retired),
            zero_subject: Recorded::Value(relation.and_then(|row| row.zero_subject)),
            forward_visibility: Recorded::Value(relation.and_then(|row| row.forward_visibility)),
            pride_name: Recorded::Value(relation.and_then(|row| row.pride_name).and_then(
                |(start, count)| {
                    valid_span(&self.pride_names, start, count).then(|| {
                        engine_allocation::owned_vec(engine_allocation::copy_vec(
                            &self.pride_names.first[start..start + count],
                        ))
                    })
                },
            )),
        }
    }

    fn counter_row_matches(
        &self,
        index: usize,
        r: &ccountry::CounterInputsRow,
        previous: &CountryCounterInputRow,
    ) -> bool {
        let relation = self
            .relations
            .first
            .get(index)
            .filter(|_| index < self.relations.len);
        fn opt_slice(arena: &Arena<u32>, span: Option<ccountry::RosterSpan>) -> Option<&[u32]> {
            let span = span?;
            valid_span(arena, span.start, span.count)
                .then(|| &arena.first[span.start..span.start + span.count])
        }
        let eq_opt_vec = |expected: Option<&[u32]>, actual: &Recorded<Option<Vec<u32>>>| match actual
        {
            Recorded::Value(actual) => actual.as_deref() == expected,
            Recorded::NotRecorded => false,
        };
        let eq_opt_u64 = |expected: Option<&[u64]>, actual: &Recorded<Option<Vec<u64>>>| match actual
        {
            Recorded::Value(actual) => actual.as_deref() == expected,
            Recorded::NotRecorded => false,
        };
        let eq_opt_refs =
            |expected: Option<&[u64]>, actual: &Recorded<Option<ManpowerReferences>>| match actual {
                Recorded::Value(actual) => actual.as_deref() == expected,
                Recorded::NotRecorded => false,
            };
        let eq_opt_bytes =
            |expected: Option<&[u8]>, actual: &Recorded<Option<Vec<u8>>>| match actual {
                Recorded::Value(actual) => actual.as_deref() == expected,
                Recorded::NotRecorded => false,
            };
        previous.country == r.country
            && previous.pride_of_the_fleet == r.pride_of_the_fleet
            && previous.owned_state_count == r.owned_state_count
            && previous.controlled_state_count == r.controlled_state_count
            && previous.first_division == r.first_division
            && previous.directed_wars == Recorded::Value(None)
            && previous.attack == Recorded::Value(Witnessed(None))
            && previous.movement == Recorded::Value(Retired)
            && previous.recruitment_modifiers == Recorded::Value(r.recruitment_modifiers)
            && previous.air_modifiers == Recorded::Value(r.air_modifiers)
            && previous.air_combat_modifiers_known == Recorded::Value(r.air_combat_modifiers.is_some())
            && previous.air_superiority_efficiency
                == Recorded::Value(r.air_combat_modifiers.and_then(|v| v[0]))
            && previous.air_intercept_efficiency
                == Recorded::Value(r.air_combat_modifiers.and_then(|v| v[1]))
            && previous.air_cas_efficiency
                == Recorded::Value(r.air_combat_modifiers.and_then(|v| v[2]))
            && previous.air_nav_efficiency
                == Recorded::Value(r.air_combat_modifiers.and_then(|v| v[3]))
            && previous.air_attack_factor
                == Recorded::Value(r.air_combat_modifiers.and_then(|v| v[4]))
            && previous.air_defence_factor
                == Recorded::Value(r.air_combat_modifiers.and_then(|v| v[5]))
            && previous.air_strategic_bomber_defence_factor
                == Recorded::Value(r.air_combat_modifiers.and_then(|v| v[6]))
            && previous.mines_effect_reduction == Recorded::Value(r.mines_effect_reduction)
            && previous.naval_detection == Recorded::Value(r.naval_detection)
            && previous.attack_modifiers
                == Recorded::Value(r.attack_modifiers.map(|[night, bunker]| {
                    CountryAttackModifiers {
                        land_night_attack: night,
                        land_bunker_effectiveness_factor: bunker,
                    }
                }))
            && previous.combat_width_factor
                == Recorded::Value(r.movement_modifiers.and_then(|entries| entries[6]))
            && previous.movement_modifiers
                == Recorded::Value(r.movement_modifiers.map(
                    |[
                        army_speed_factor,
                        army_armor_speed_factor,
                        attrition,
                        winter_attrition_factor,
                        heat_attrition_factor,
                        out_of_supply_factor,
                        _combat_width_factor,
                        special_forces_out_of_supply_factor,
                        army_attack_speed_factor,
                        army_retreat_speed_factor,
                    ]| CountryMovementModifiers {
                        army_speed_factor,
                        army_armor_speed_factor,
                        attrition,
                        winter_attrition_factor,
                        heat_attrition_factor,
                        out_of_supply_factor,
                        special_forces_out_of_supply_factor,
                        army_attack_speed_factor,
                        army_retreat_speed_factor,
                    },
                ))
            && previous.zero_war == Recorded::Value(relation.and_then(|row| row.zero_war))
            && previous.zero_subject == Recorded::Value(relation.and_then(|row| row.zero_subject))
            && previous.forward_visibility
                == Recorded::Value(relation.and_then(|row| row.forward_visibility))
            && eq_opt_vec(
                r.state_rosters
                    .map(|spans| &self.states.first[spans[0].start..spans[0].start + spans[0].count]),
                &previous.owned_states,
            )
            && eq_opt_vec(
                r.state_rosters
                    .map(|spans| &self.states.first[spans[1].start..spans[1].start + spans[1].count]),
                &previous.controlled_states,
            )
            && eq_opt_vec(
                r.state_rosters
                    .map(|spans| &self.states.first[spans[2].start..spans[2].start + spans[2].count]),
                &previous.core_states,
            )
            && eq_opt_u64(
                r.leader_rosters
                    .map(|spans| &self.leaders.first[spans[0].start..spans[0].start + spans[0].count]),
                &previous.army_leaders,
            )
            && eq_opt_refs(
                r.sent_expeditionaries.and_then(|span| {
                    valid_span(&self.leaders, span.start, span.count)
                        .then(|| &self.leaders.first[span.start..span.start + span.count])
                }),
                &previous.sent_expeditionaries,
            )
            && eq_opt_u64(
                r.leader_rosters
                    .map(|spans| &self.leaders.first[spans[1].start..spans[1].start + spans[1].count]),
                &previous.navy_leaders,
            )
            && eq_opt_vec(opt_slice(&self.policies, r.mio_policies), &previous.mio_policies)
            && eq_opt_vec(opt_slice(&self.neighbors, r.neighbors), &previous.neighbors)
            && eq_opt_vec(
                opt_slice(
                    &self.co_belligerents,
                    relation.and_then(|row| row.co_belligerents),
                ),
                &previous.co_belligerents,
            )
            && eq_opt_bytes(
                relation
                    .and_then(|row| row.pride_name)
                    .and_then(|(start, count)| {
                        valid_span(&self.pride_names, start, count)
                            .then(|| &self.pride_names.first[start..start + count])
                    }),
                &previous.pride_name,
            )
    }

    fn counter_input(
        &self,
        projection: Option<&mut Projection<'_>>,
    ) -> TableInput {
        let Some(rows) = self.rows.rows.get(..self.rows.outcome.len()) else {
            return unavailable("country counter row count exceeds allocated buffer").into();
        };
        for row in rows {
            if row.state_rosters.is_some_and(|spans| {
                spans
                    .iter()
                    .any(|span| !valid_span(&self.states, span.start, span.count))
            }) {
                return unavailable("country state roster span outside acquired arena").into();
            }
            if row.leader_rosters.is_some_and(|spans| {
                spans
                    .iter()
                    .any(|span| !valid_span(&self.leaders, span.start, span.count))
            }) {
                return unavailable("country leader roster span outside acquired arena").into();
            }
        }
        let base = rows.as_ptr() as usize;
        let stride = size_of::<ccountry::CounterInputsRow>();
        let index_of =
            |r: &ccountry::CounterInputsRow| (std::ptr::from_ref(r) as usize - base) / stride;
        project_table::<tables::CountryCounterInputs, _>(
            projection,
            self.rows.outcome,
            rows,
            |r| u128::from(r.country),
            |r, previous| self.counter_row_matches(index_of(r), r, previous),
            |r| self.counter_row(index_of(r), r),
        )
    }

    fn counter_table(&self) -> TableView {
        let Some(rows) = self.rows.rows.get(..self.rows.outcome.len()) else {
            return unavailable("country counter row count exceeds allocated buffer");
        };
        for row in rows {
            if row.state_rosters.is_some_and(|spans| {
                spans
                    .iter()
                    .any(|span| !valid_span(&self.states, span.start, span.count))
            }) {
                return unavailable("country state roster span outside acquired arena");
            }
            if row.leader_rosters.is_some_and(|spans| {
                spans
                    .iter()
                    .any(|span| !valid_span(&self.leaders, span.start, span.count))
            }) {
                return unavailable("country leader roster span outside acquired arena");
            }
        }
        table_iter::<tables::CountryCounterInputs, _>(
            self.rows.outcome,
            rows.iter().enumerate(),
            |(index, r)| self.counter_row(index, r),
        )
    }

    fn manpower_reference_list(
        &self,
        country: u32,
        span: ccountry::RosterSpan,
    ) -> Option<ManpowerReferences> {
        if !valid_span(&self.leaders, span.start, span.count) {
            return None;
        }
        let values = &self.leaders.first[span.start..span.start + span.count];
        let mut cache = self.manpower_references.lock().unwrap();
        let index = match cache.binary_search_by_key(&country, |(country, _)| *country) {
            Ok(index) => index,
            Err(index) => {
                if let Err(error) = engine_allocation::reserve(&mut cache, 1) {
                    engine_allocation::owned_vec::<()>(Err(error));
                    return None;
                }
                cache.insert(index, (country, ManpowerReferences::default()));
                index
            }
        };
        if &*cache[index].1 != values {
            cache[index].1 =
                engine_allocation::owned_vec(engine_allocation::copy_vec(values)).into();
        }
        Some(cache[index].1.clone())
    }

    fn state_list(&self, span: ccountry::RosterSpan) -> Vec<u32> {
        engine_allocation::owned_vec(engine_allocation::copy_vec(
            &self.states.first[span.start..span.start + span.count],
        ))
    }

    fn leader_list(&self, span: ccountry::RosterSpan) -> Vec<u64> {
        engine_allocation::owned_vec(engine_allocation::copy_vec(
            &self.leaders.first[span.start..span.start + span.count],
        ))
    }

    fn effect_list(&self, arena: &Arena<u32>, span: ccountry::RosterSpan) -> Option<Vec<u32>> {
        valid_span(arena, span.start, span.count).then(|| {
            engine_allocation::owned_vec(engine_allocation::copy_vec(
                &arena.first[span.start..span.start + span.count],
            ))
        })
    }
}

fn capture_pride_name(
    memory: &impl Memory,
    base: usize,
    handle: u64,
    references: &mut creference_registry::ScopedResolver,
    names: &mut Arena<u8>,
) -> Result<Option<cname_group_member::Span>, &'static str> {
    if handle == 0 {
        return Ok(None);
    }
    let Some(pointer) = references.resolve(memory, handle)? else {
        return Ok(None);
    };
    let span = cship::cached_name_growing(
        memory,
        base,
        pointer,
        handle,
        &mut names.first,
        &mut names.len,
        &mut names.required,
    )?
    .ok_or("pride ship name arena capacity exceeded")?;
    names.len += span.1;
    Ok(Some(span))
}

fn valid_span<T>(arena: &Arena<T>, start: usize, count: usize) -> bool {
    start
        .checked_add(count)
        .is_some_and(|end| end <= arena.len && end <= arena.first.len())
}

pub fn co_belligerent_demand(
    memory: &impl Memory,
    base: usize,
    state: usize,
) -> (usize, Option<&'static str>) {
    let countries = match ccountry::Reader::new(memory, base, state) {
        Ok(countries) => countries,
        Err(reason) => return (0, Some(reason)),
    };
    let mut required = 0_usize;
    let mut refusal = None;
    for slot in 1..countries.count() {
        let observed = countries
            .at(slot)
            .and_then(|country| {
                country
                    .map(|country| crelation_status::co_belligerent_demand(memory, base, country))
                    .transpose()
            })
            .and_then(|count| {
                count
                    .map(|count| {
                        required
                            .checked_add(count)
                            .ok_or("co-belligerent sizing demand overflow")
                    })
                    .transpose()
            });
        match observed {
            Ok(Some(total)) => required = total,
            Ok(None) => {}
            Err(reason) => {
                refusal.get_or_insert(reason);
            }
        }
    }
    (required, refusal)
}
