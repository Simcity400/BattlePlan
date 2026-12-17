use collector_primitives::{
    clock::qpc,
    table_capture::{Arena, CaptureRows, grow_capacity, grow_vec},
};
use collector_projection::projection::{Projection, project_table, scalar_table};
use engine_allocation::{copy_vec, owned_vec};
use engine_land_inputs::{cfront, cfront_section};
use engine_native_memory::{Memory, walk::Outcome};
use engine_native::{ccountry, corder_instance, corders_group};
use engine_native_parts::modifier_definition::DefinitionMemo;
use engine_native_land::{invasion_preparations, order_execution};
use replay_data::{
    rows::ArmyOrderPlanRow, rows::FrontRow, rows::InvasionPreparationRow, rows::OrderChildFront,
    rows::OrderChildFrontInputs, rows::OrdersGroupPlanRow, rows::Recorded, rows::RowCodec,
    rows::TableId, rows::tables,
};
use replay_frame::frame::TableInput;
use std::mem::size_of;

pub const N: usize = 4;
pub const TABLES: [TableId; N] = [
    TableId::ArmyOrderPlans,
    TableId::OrdersGroupPlans,
    TableId::Fronts,
    TableId::InvasionPreparations,
];

fn project_execution(
    inputs: engine_native::corder_instance::OrderExecutionInputs,
) -> replay_data::rows::OrderExecutionInputs {
    replay_data::rows::OrderExecutionInputs {
        route_is_ok: inputs.route_is_ok,
        paradrop: inputs
            .paradrop
            .map(|prep| replay_data::rows::ParadropPreparationInputs {
                progress: prep.progress,
                terms: prep
                    .terms
                    .map(|terms| replay_data::rows::ParadropPreparationTerms {
                        target: terms.target,
                        country_term: terms.country_term,
                        relation_term: terms.relation_term,
                        leader_term: terms.leader_term,
                        days_term: terms.days_term,
                    }),
            }),
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct Capacities {
    plans: usize,
    groups: usize,
    fronts: usize,
    assigned: usize,
    child_sections: usize,
    links: usize,
    names: usize,
    root_orders: usize,
    sections: usize,
    pairs: usize,
    handles: usize,
    invasions: usize,
    execution: order_execution::Capacity,
    country_references: usize,
    country_links: usize,
}

collector_primitives::capacity_max!(Capacities {
    plans,
    groups,
    fronts,
    assigned,
    child_sections,
    links,
    names,
    root_orders,
    sections,
    pairs,
    handles,
    invasions,
    execution { units, groups, orders, memberships, scalar_observations, modifiers { nodes, entries } },
    country_references,
    country_links,
});
impl Capacities {
    pub fn presize_execution(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
    ) -> Result<(), &'static str> {
        let observed = order_execution::demand(memory, base, state);
        let demand = observed.capacity;
        grow_capacity(&mut self.execution.units, demand.units);
        grow_capacity(&mut self.execution.groups, demand.groups);
        grow_capacity(&mut self.execution.orders, demand.orders);
        grow_capacity(&mut self.execution.memberships, demand.memberships);
        grow_capacity(
            &mut self.execution.scalar_observations,
            demand.scalar_observations,
        );
        grow_capacity(&mut self.execution.modifiers.nodes, demand.modifiers.nodes);
        grow_capacity(
            &mut self.execution.modifiers.entries,
            demand.modifiers.entries,
        );
        grow_capacity(&mut self.groups, demand.groups);
        grow_capacity(&mut self.plans, demand.orders);
        grow_capacity(&mut self.fronts, demand.orders);
        grow_capacity(&mut self.handles, demand.orders);
        grow_capacity(&mut self.invasions, demand.orders);
        observed.failure.map_or(Ok(()), Err)
    }
    pub fn raise_for_countries(&mut self, slots: usize) {
        self.country_references = self.country_references.max(slots);
        self.country_links = self.country_links.max(slots);
    }
}
pub struct Fronts {
    rows: CaptureRows<cfront::Row>,
    sections: Arena<cfront_section::Row>,
    pairs: Arena<u32>,
    handles: Vec<u64>,
    required_handles: usize,
    bound: Option<cfront::Bound>,
    failed: bool,
    ticks: u64,
}

impl Fronts {
    fn new(c: &Capacities) -> Self {
        Self {
            rows: CaptureRows::new(c.fronts),
            sections: Arena::new(c.sections),
            pairs: Arena::new(c.pairs),
            handles: owned_vec(engine_allocation::filled(c.handles, 0)),
            required_handles: 0,
            bound: None,
            failed: false,
            ticks: 0,
        }
    }
    fn vacant() -> Self {
        Self::new(&Capacities::default())
    }
    fn reset(&mut self) {
        self.rows.reset();
        self.sections.reset();
        self.pairs.reset();
        self.required_handles = 0;
        self.bound = None;
        self.failed = false;
        self.ticks = 0;
    }
    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes()
            + self.sections.allocated_bytes()
            + self.pairs.allocated_bytes()
            + self.handles.capacity() * size_of::<u64>()
    }
    fn grow(&mut self, c: &mut Capacities) {
        self.rows.grow(&mut c.fronts);
        self.sections.grow(&mut c.sections);
        self.pairs.grow(&mut c.pairs);
        grow_capacity(&mut c.handles, self.required_handles);
        grow_vec(&mut self.handles, c.handles);
    }
    fn bind(&mut self, plans: &[corder_instance::PlanRow], source: Outcome) {
        self.bound = Some(cfront::bound(plans, source, &mut self.handles));
        self.failed = false;
    }
    fn fail(&mut self, outcome: Outcome) {
        self.rows.outcome = outcome;
        self.sections.len = 0;
        self.pairs.len = 0;
        self.bound = None;
        self.failed = true;
    }
    pub fn capture(&mut self, memory: &impl Memory, base: usize) -> u64 {
        let Some(bound) = self.bound.take() else {
            return 0;
        };
        let _reads = collector_memory::read_accounting::table(TableId::Fronts);
        let begin = qpc();
        let front = cfront::walk_bound(
            memory,
            base,
            bound,
            &self.handles,
            &mut self.rows.rows,
            &mut self.sections.first,
            &mut self.pairs.first,
        );
        self.required_handles = self.required_handles.max(front.required_handles);
        self.rows.outcome = front.outcome;
        self.sections.len = front.sections;
        self.sections.required = front.required_sections;
        self.pairs.len = front.pairs;
        self.pairs.required = front.required_pairs;
        let ticks = qpc().saturating_sub(begin).max(0) as u64;
        self.ticks += ticks;
        ticks
    }
}

pub struct Captured {
    plans: CaptureRows<corder_instance::PlanRow>,
    colors: CaptureRows<corders_group::PlanRow>,
    fronts: Fronts,
    invasions: CaptureRows<invasion_preparations::Row>,
    memo: DefinitionMemo,
    assigned: Arena<u64>,
    child_sections: Arena<corder_instance::child_fronts::Section>,
    child_scratch: corder_instance::child_fronts::Scratch,
    pub child_front_failures: [usize; 3],
    child_walk: Option<corder_instance::child_fronts::Walk>,
    links: Arena<u32>,
    names: Arena<u8>,
    group_names: Arena<u8>,
    root_orders: Arena<u32>,
    order: corder_instance::PlanOrder,
    ticks: [u64; N],
    supplied: bool,
    assigned_hosts: corder_instance::AssignedSources,
    execution: order_execution::Prepared,
    execution_countries: ccountry::NativeReferenceMemo,
}

impl Captured {
    pub fn vacant() -> Self {
        Self::new(
            &Capacities {
                plans: 0,
                groups: 0,
                fronts: 0,
                assigned: 0,
                child_sections: 0,
                links: 0,
                names: 0,
                root_orders: 0,
                sections: 0,
                pairs: 0,
                handles: 0,
                invasions: 0,
                execution: order_execution::Capacity::default(),
                country_references: 0,
                country_links: 0,
            },
            true,
        )
    }
    pub fn with_capacities(c: &Capacities) -> Self {
        Self::new(c, false)
    }
    fn new(c: &Capacities, placeholder: bool) -> Self {
        Self {
            plans: CaptureRows::new(c.plans),
            colors: CaptureRows::new(c.groups),
            fronts: Fronts::new(c),
            invasions: CaptureRows::new(c.invasions),
            memo: DefinitionMemo::try_with_capacity(if placeholder { 0 } else { 3 })
                .unwrap_or_default(),
            assigned: Arena::new(c.assigned),
            child_sections: Arena::new(c.child_sections),
            child_scratch: Default::default(),
            child_front_failures: [0; 3],
            child_walk: None,
            links: Arena::new(c.links),
            names: Arena::new(c.names),
            group_names: Arena::new(c.names),
            root_orders: Arena::new(c.root_orders),
            order: corder_instance::PlanOrder::default(),
            ticks: [0; N],
            supplied: false,
            assigned_hosts: if placeholder {
                corder_instance::AssignedSources::default()
            } else {
                corder_instance::AssignedSources::try_with_capacity(c.assigned).unwrap_or_default()
            },
            execution: if placeholder {
                order_execution::Prepared::vacant()
            } else {
                order_execution::Prepared::try_new(order_execution::Capacity {
                    groups: c.execution.groups.max(c.groups),
                    orders: c.execution.orders.max(c.plans),
                    memberships: c.execution.memberships.max(c.assigned),
                    ..c.execution
                })
                .unwrap_or_else(|_| order_execution::Prepared::vacant())
            },
            execution_countries: if placeholder {
                ccountry::NativeReferenceMemo::vacant()
            } else {
                ccountry::NativeReferenceMemo::try_with_capacity(
                    c.country_references,
                    c.country_links,
                )
                .unwrap_or_default()
            },
        }
    }
    pub fn reset(&mut self) {
        self.plans.reset();
        self.colors.reset();
        self.fronts.reset();
        self.invasions.reset();
        self.memo.clear();
        self.assigned.reset();
        self.child_sections.reset();
        self.child_front_failures = [0; 3];
        self.child_walk = None;
        self.links.reset();
        self.names.reset();
        self.group_names.reset();
        self.root_orders.reset();
        self.ticks = [0; N];
        self.supplied = false;
        self.assigned_hosts.reset();
        self.execution.reset();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.plans.allocated_bytes()
            + self.colors.allocated_bytes()
            + self.fronts.allocated_bytes()
            + self.invasions.allocated_bytes()
            + self.memo.allocated_bytes()
            + self.assigned.allocated_bytes()
            + self.child_sections.allocated_bytes()
            + self.child_scratch.allocated_bytes()
            + self.links.allocated_bytes()
            + self.names.allocated_bytes()
            + self.group_names.allocated_bytes()
            + self.root_orders.allocated_bytes()
            + self.order.allocated_bytes()
            + self.assigned_hosts.allocated_bytes()
            + self.execution.allocated_bytes()
            + self.execution_countries.allocated_bytes()
    }
    pub fn grow(&mut self, c: &mut Capacities) {
        self.plans.grow(&mut c.plans);
        self.colors.grow(&mut c.groups);
        self.fronts.grow(c);
        self.invasions.grow(&mut c.invasions);
        self.assigned.grow(&mut c.assigned);
        self.child_sections.grow(&mut c.child_sections);
        self.links.grow(&mut c.links);
        let mut group_names = c.names;
        self.names.grow(&mut c.names);
        self.group_names.grow(&mut group_names);
        c.names = c.names.max(group_names);
        self.root_orders.grow(&mut c.root_orders);
        grow_capacity(&mut c.assigned, self.assigned_hosts.required());
        let _ = self.assigned_hosts.try_grow(c.assigned);
        let required = self.execution.required_capacity();
        let admitted = self.execution.capacity();
        c.execution.units = c.execution.units.max(admitted.units);
        c.execution.groups = c.execution.groups.max(admitted.groups);
        c.execution.orders = c.execution.orders.max(admitted.orders);
        c.execution.memberships = c.execution.memberships.max(admitted.memberships);
        c.execution.scalar_observations = c
            .execution
            .scalar_observations
            .max(admitted.scalar_observations);
        c.execution.modifiers.nodes = c.execution.modifiers.nodes.max(admitted.modifiers.nodes);
        c.execution.modifiers.entries = c
            .execution
            .modifiers
            .entries
            .max(admitted.modifiers.entries);
        grow_capacity(&mut c.execution.units, required.units);
        grow_capacity(&mut c.execution.groups, required.groups);
        grow_capacity(&mut c.execution.orders, required.orders);
        grow_capacity(&mut c.execution.memberships, required.memberships);
        grow_capacity(
            &mut c.execution.scalar_observations,
            required.scalar_observations,
        );
        grow_capacity(&mut c.execution.modifiers.nodes, required.modifiers.nodes);
        grow_capacity(
            &mut c.execution.modifiers.entries,
            required.modifiers.entries,
        );
        let _ = self.execution.try_grow(c.execution);
        grow_capacity(
            &mut c.country_references,
            self.execution_countries.raw_required(),
        );
        grow_capacity(
            &mut c.country_links,
            self.execution_countries.link_required(),
        );
        let _ = self
            .execution_countries
            .reserve(c.country_references, c.country_links);
    }

    pub fn reserve_units(&mut self, units: usize) {
        let mut capacity = self.execution.capacity();
        capacity.units = capacity.units.max(units);
        let _ = self.execution.try_grow(capacity);
    }
    fn assigned_outcome(&self) -> Outcome {
        match self.plans.outcome {
            Outcome::Rows { .. } => Outcome::Rows {
                len: self.assigned.len,
            },
            Outcome::Unavailable { reason } => Outcome::Unavailable { reason },
            Outcome::Truncated { .. } => Outcome::Unavailable {
                reason: "plan assigned source incomplete",
            },
        }
    }

    pub fn capture_unit_transports(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        inputs: Option<&collector_divisions::division_census::UnitInputs>,
        orders: &collector_divisions::orders::Orders,
    ) -> u64 {
        if !self.supplied {
            self.execution
                .fail_units("plan execution source not supplied");
            return 0;
        }
        let _reads = collector_memory::read_accounting::table(TableId::DivisionMovement);
        let started = qpc();
        let countries = self.execution_countries.view(memory, base, game_state);
        let sources = order_execution::SourceView {
            plans: &self.plans.rows[..self.plans.outcome.len()],
            source: self.plans.outcome,
            groups: &self.colors.rows[..self.colors.outcome.len()],
            group_source: self.colors.outcome,
            primary: &self.root_orders.first[..self.root_orders.len],
            assigned: &self.assigned.first[..self.assigned.len],
            assigned_source: self.assigned_outcome(),
            hosts: &self.assigned_hosts,
        };
        self.execution.capture_units(
            memory,
            base,
            game_state,
            inputs.map_or(&[], collector_divisions::division_census::UnitInputs::seeds),
            inputs.map_or(
                collector_extended_support::outcomes::MISSING,
                collector_divisions::division_census::UnitInputs::outcome,
            ),
            order_execution::Orders {
                roots: orders.roots(),
                root_source: orders.root_outcome,
                visits: orders.visits(),
                rows: &orders.rows.rows[..orders.rows.outcome.len()],
                source: orders.rows.outcome,
                geometry: &orders.geometry[..orders.geometry_len],
                plan_rows: self.order.rows(),
                census: orders.successor_lists().census(),
            },
            sources,
            &countries,
        );
        qpc().saturating_sub(started).max(0) as u64
    }

    pub fn fail_unit_transports(&mut self, reason: &'static str) {
        self.execution.fail_units(reason);
    }

    pub fn install_order_transport(
        &mut self,
        presentation: &mut collector_divisions::extended::division_presentation::Captured,
    ) {
        presentation.install_order_transport(&mut self.execution);
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "the visit reads roots, visits and successors with both sources, both owned tables and the parts"
    )]
    pub fn visit_parts(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        roots: &[corders_group::Root],
        visits: &[corder_instance::Visit],
        successors: &corder_instance::SuccessorLists,
        root_source: Outcome,
        order_source: Outcome,
        owned_orders: &[corder_instance::Row],
        owned_paths: &[u32],
        parts: &[corder_instance::PlanPart<'_>],
        part_ticks: u64,
    ) -> u64 {
        self.visit_with(
            memory,
            base,
            game_state,
            roots,
            visits,
            successors,
            root_source,
            order_source,
            owned_orders,
            owned_paths,
            Some((parts, part_ticks)),
        )
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "the visit reads roots, visits and successors with both sources, both owned tables and the parts"
    )]
    fn visit_with(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        roots: &[corders_group::Root],
        visits: &[corder_instance::Visit],
        successors: &corder_instance::SuccessorLists,
        root_source: Outcome,
        order_source: Outcome,
        owned_orders: &[corder_instance::Row],
        owned_paths: &[u32],
        parts: Option<(&[corder_instance::PlanPart<'_>], u64)>,
    ) -> u64 {
        self.supplied = true;
        self.child_walk = None;
        self.execution_countries.reset(base, game_state);
        let begin_all = qpc();
        let before = self.ticks.iter().sum::<u64>();
        let mut read_phase = collector_memory::read_accounting::table(TABLES[1]);
        let begin = qpc();
        let color_capacity = if let Outcome::Rows { len } = root_source
            && len == roots.len()
            && len > self.colors.rows.len()
        {
            let additional = len - self.colors.rows.len();
            engine_allocation::reserve(&mut self.colors.rows, additional)
                .map(|()| self.colors.rows.resize(len, Default::default()))
        } else {
            Ok(())
        };
        self.colors.outcome = match color_capacity {
            Ok(()) => {
                let report = corders_group::walk_plans(
                    memory,
                    base,
                    roots,
                    root_source,
                    visits,
                    order_source,
                    &mut self.colors.rows,
                    &mut self.root_orders.first,
                    &mut self.group_names.first,
                );
                self.root_orders.len = report.orders;
                self.root_orders.required = report.orders;
                self.group_names.len = report.names;
                self.group_names.required = report.names;
                report.outcome
            }
            Err(_) => Outcome::Unavailable {
                reason: "order color allocation failed",
            },
        };
        self.ticks[1] += qpc().saturating_sub(begin).max(0) as u64;
        read_phase.select(TABLES[0]);
        let begin = qpc();
        let report = match parts {
            None => corder_instance::walk_plans_ordered_with_sources(
                memory,
                base,
                roots,
                visits,
                successors,
                order_source,
                &mut self.plans.rows,
                &mut self.assigned.first,
                &mut self.links.first,
                &mut self.names.first,
                &mut self.order,
                Some(&mut self.assigned_hosts),
            ),
            Some((parts, _)) => corder_instance::stitch_plans(
                parts,
                order_source,
                &mut self.plans.rows,
                &mut self.assigned.first,
                &mut self.links.first,
                &mut self.names.first,
                &mut self.order,
                Some(&mut self.assigned_hosts),
            ),
        };
        self.plans.outcome = report.outcome;
        self.assigned.len = report.assigned;
        self.assigned.required = report.required_assigned;
        self.links.len = report.links;
        self.links.required = report.links;
        self.names.len = report.names;
        self.names.required = report.names;
        let countries = self.execution_countries.view(memory, base, game_state);
        self.execution.capture_orders(
            memory,
            base,
            game_state,
            order_execution::Orders {
                roots,
                root_source,
                visits,
                rows: owned_orders,
                source: order_source,
                geometry: owned_paths,
                plan_rows: self.order.rows(),
                census: successors.census(),
            },
            &mut self.plans.rows[..report.outcome.len()],
            report.outcome,
            &countries,
        );
        if let Outcome::Rows { len } = report.outcome {
            let areas = corder_instance::child_fronts::walk_areas(
                memory,
                base,
                game_state,
                roots,
                visits,
                owned_orders,
                owned_paths,
                order_source,
                &mut self.plans.rows[..len],
                self.order.rows(),
                successors.census(),
                &mut self.child_scratch,
            );
            self.child_sections.len = 0;
            self.child_sections.required = 0;
            self.child_front_failures = [
                areas.area_failures,
                areas.header_failures,
                areas.section_failures,
            ];
            self.child_walk = Some(areas);
        }
        self.ticks[0] += qpc().saturating_sub(begin).max(0) as u64;
        read_phase.select(TABLES[2]);
        let begin = qpc();
        self.fronts.bind(&self.plans.rows, report.outcome);
        self.ticks[2] += qpc().saturating_sub(begin).max(0) as u64;
        read_phase.select(TABLES[3]);
        let begin = qpc();
        let invasions = invasion_preparations::walk(
            memory,
            base,
            game_state,
            visits,
            successors.census(),
            order_source,
            &self.memo,
            &countries,
            &mut self.invasions.rows,
        );
        self.invasions.outcome = invasions.outcome;
        self.ticks[3] += qpc().saturating_sub(begin).max(0) as u64;
        let total = qpc().saturating_sub(begin_all).max(0) as u64;
        self.ticks[0] += total.saturating_sub(self.ticks.iter().sum::<u64>() - before);
        let (_, census_ticks) = successors.plan_gathers();
        let census_ticks = census_ticks + parts.map_or(0, |(_, part_ticks)| part_ticks);
        self.ticks[0] += census_ticks;
        total + census_ticks
    }
    pub fn visit_child_fronts(
        &mut self,
        memory: &impl Memory,
        base: usize,
        roots: &[corders_group::Root],
        group_source: Option<&collector_naval_history::extended::naval_history::NavalJob>,
    ) -> u64 {
        let Some(areas) = self.child_walk.take() else {
            return 0;
        };
        let _reads = collector_memory::read_accounting::table(TABLES[0]);
        let begin = qpc();
        let len = self.plans.outcome.len();
        let group_source = match group_source
            .filter(|_| self.child_scratch.needs_group_source())
            .map(collector_naval_history::extended::naval_history::OrderGroupSource::new)
            .transpose()
        {
            Ok(source) => source,
            Err(_) => {
                self.fail_child_fronts();
                let ticks = qpc().saturating_sub(begin).max(0) as u64;
                self.ticks[0] += ticks;
                return ticks;
            }
        };
        let children = corder_instance::child_fronts::walk_groups(
            memory,
            base,
            roots,
            &mut self.plans.rows[..len],
            &mut self.child_sections.first,
            &mut self.child_scratch,
            group_source.as_ref(),
            areas,
        );
        drop(group_source);
        self.child_sections.len = children.sections;
        self.child_sections.required = children.required_sections;
        self.child_front_failures = [
            children.area_failures,
            children.header_failures,
            children.section_failures,
        ];
        let ticks = qpc().saturating_sub(begin).max(0) as u64;
        self.ticks[0] += ticks;
        ticks
    }

    pub fn child_fronts_allocate(&self) -> bool {
        self.child_walk.is_some() && self.child_scratch.needs_group_source()
    }

    pub fn fail_child_fronts(&mut self) {
        let len = self.plans.outcome.len();
        for plan in &mut self.plans.rows[..len] {
            plan.child_fronts = None;
        }
        self.child_walk = None;
        self.child_sections.len = 0;
        self.child_sections.required = 0;
        self.child_front_failures = [len, 0, 0];
    }

    pub fn fail(&mut self, reason: &'static str) {
        let outcome = Outcome::Unavailable { reason };
        self.plans.outcome = outcome;
        self.colors.outcome = outcome;
        self.fronts.fail(outcome);
        self.invasions.fail(outcome);
        self.assigned.len = 0;
        self.child_sections.len = 0;
        self.child_front_failures = [0; 3];
        self.child_walk = None;
        self.links.len = 0;
        self.names.len = 0;
        self.group_names.len = 0;
        self.root_orders.len = 0;
        self.ticks = [0; N];
        self.supplied = true;
        self.assigned_hosts.fail(reason);
        self.execution.fail_units(reason);
    }
    pub fn capture(&mut self) -> [u64; N] {
        if !self.supplied {
            let outcome = Outcome::Unavailable {
                reason: "plan source not supplied",
            };
            self.plans.outcome = outcome;
            self.colors.outcome = outcome;
            self.fronts.fail(outcome);
            self.invasions.outcome = outcome;
        } else if self.child_walk.is_some() {
            self.fail_child_fronts();
        }
        if self.fronts.bound.is_some() {
            self.fronts.fail(Outcome::Unavailable {
                reason: "front acquisition did not run",
            });
        }
        let mut ticks = self.ticks;
        ticks[2] += self.fronts.ticks;
        ticks
    }
    pub fn take_fronts(&mut self) -> Fronts {
        std::mem::replace(&mut self.fronts, Fronts::vacant())
    }
    pub fn install_fronts(&mut self, mut fronts: Fronts, completed: bool) {
        if !completed && !fronts.failed {
            fronts.fail(Outcome::Unavailable {
                reason: "front acquisition failed",
            });
        }
        self.fronts = fronts;
    }
    fn name(&self, (start, len): (usize, usize)) -> Vec<u8> {
        owned_vec(copy_vec(&self.names.first[start..start + len]))
    }
    fn child_fronts(
        &self,
        inputs: Option<corder_instance::child_fronts::Inputs>,
    ) -> Option<OrderChildFrontInputs> {
        inputs.map(|inputs| OrderChildFrontInputs {
            area_province_count: inputs.area_province_count,
            count: inputs.count,
            group_child_count: inputs.group_child_count,
            sections: inputs.sections.map(|(start, len)| {
                let source = &self.child_sections.first[start..start + len];
                let mut sections = owned_vec(engine_allocation::vec(source.len()));
                sections.extend(source.iter().map(|section| OrderChildFront {
                    group: section.group,
                    segment_start: section.segment_start,
                    segment_end: section.segment_end,
                }));
                sections
            }),
        })
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [
            self.plans.outcome,
            self.colors.outcome,
            self.fronts.rows.outcome,
            self.invasions.outcome,
        ]
    }
    pub fn table_inputs(
        &self,
        mut projection: Option<&mut Projection<'_>>,
    ) -> [TableInput; N] {
        let outcomes = self.outcomes();
        let name_slice = |(start, len): (usize, usize)| &self.names.first[start..start + len];
        let same_child_fronts = |inputs: Option<corder_instance::child_fronts::Inputs>,
                                 previous: &Recorded<Option<OrderChildFrontInputs>>| {
            let Recorded::Value(previous) = previous else {
                return false;
            };
            match (inputs, previous) {
                (None, None) => true,
                (Some(inputs), Some(previous)) => {
                    inputs.area_province_count == previous.area_province_count
                        && inputs.count == previous.count
                        && inputs.group_child_count == previous.group_child_count
                        && match (inputs.sections, &previous.sections) {
                            (None, None) => true,
                            (Some((start, len)), Some(prev_sections)) => {
                                let source = &self.child_sections.first[start..start + len];
                                source.len() == prev_sections.len()
                                    && source.iter().zip(prev_sections).all(|(a, b)| {
                                        a.group == b.group
                                            && a.segment_start == b.segment_start
                                            && a.segment_end == b.segment_end
                                    })
                            }
                            _ => false,
                        }
                }
                _ => false,
            }
        };
        let invasion = |r: &invasion_preparations::Row| InvasionPreparationRow {
            owner_group: r.owner_group,
            instance: r.instance,
            progress: r.progress,
            target: r.target,
            country_term: r.country_term,
            relation_term: r.relation_term,
            relation_bonus: r.relation_bonus,
            leader_term: r.leader_term,
            leader_applies: r.leader_applies,
            days_term: r.days_term,
            unit_owner: r.unit_owner,
            ..Default::default()
        };
        [
            project_table::<tables::ArmyOrderPlans, _>(
                projection.as_deref_mut(),
                outcomes[0],
                &self.plans.rows,
                |r| ((r.owner_group as u128) << 32) | u128::from(r.instance),
                |r, previous| {
                    r.front == previous.front
                        && r.front_valid == previous.front_valid
                        && r.section == previous.section
                        && r.segment_start == previous.segment_start
                        && r.segment_end == previous.segment_end
                        && r.blitz == previous.blitz
                        && r.withdraw == previous.withdraw
                        && r.fallback == previous.fallback
                        && r.virtual_order == previous.virtual_order
                        && r.has_child == previous.has_child
                        && r.owner_override == previous.owner_override
                        && previous.invasion_transports == r.invasion_transports.into()
                        && &self.links.first
                            [r.predecessors_start..r.predecessors_start + r.predecessors_len]
                            == previous.predecessors.as_slice()
                        && &self.links.first
                            [r.successors_start..r.successors_start + r.successors_len]
                            == previous.successors.as_slice()
                        && &self.assigned.first[r.assigned_start..r.assigned_start + r.assigned_len]
                            == previous.assigned_divisions.as_slice()
                        && name_slice(r.names[0]) == previous.name_prefix.as_slice()
                        && name_slice(r.names[1]) == previous.name.as_slice()
                        && name_slice(r.names[2]) == previous.name_first.as_slice()
                        && name_slice(r.names[3]) == previous.name_second.as_slice()
                        && name_slice(r.names[4]) == previous.name_unique.as_slice()
                        && name_slice(r.names[5]) == previous.name_postfix.as_slice()
                        && same_child_fronts(r.child_fronts, &previous.child_fronts)
                        && previous.execution
                            == Recorded::Value(r.execution.map(project_execution))
                },
                |r| ArmyOrderPlanRow {
                    owner_group: r.owner_group,
                    instance: r.instance,
                    front: r.front,
                    front_valid: r.front_valid,
                    section: r.section,
                    segment_start: r.segment_start,
                    segment_end: r.segment_end,
                    blitz: r.blitz,
                    withdraw: r.withdraw,
                    fallback: r.fallback,
                    virtual_order: r.virtual_order,
                    has_child: r.has_child,
                    owner_override: r.owner_override,
                    predecessors: owned_vec(copy_vec(
                        &self.links.first
                            [r.predecessors_start..r.predecessors_start + r.predecessors_len],
                    )),
                    successors: owned_vec(copy_vec(
                        &self.links.first
                            [r.successors_start..r.successors_start + r.successors_len],
                    )),
                    assigned_divisions: owned_vec(copy_vec(
                        &self.assigned.first[r.assigned_start..r.assigned_start + r.assigned_len],
                    )),
                    name_prefix: self.name(r.names[0]),
                    name: self.name(r.names[1]),
                    name_first: self.name(r.names[2]),
                    name_second: self.name(r.names[3]),
                    name_unique: self.name(r.names[4]),
                    name_postfix: self.name(r.names[5]),
                    invasion_transports: r.invasion_transports.into(),
                    child_fronts: Recorded::Value(self.child_fronts(r.child_fronts)),
                    execution: Recorded::Value(r.execution.map(project_execution)),
                },
            ),
            project_table::<tables::OrdersGroupPlans, _>(
                projection.as_deref_mut(),
                outcomes[1],
                &self.colors.rows,
                |r| u128::from(r.group),
                |r, previous| {
                    r.red == previous.red
                        && r.green == previous.green
                        && r.blue == previous.blue
                        && r.alpha == previous.alpha
                        && &self.root_orders.first[r.primary_start..r.primary_start + r.primary_len]
                            == previous.primary_orders.as_slice()
                        && &self.root_orders.first
                            [r.fallback_start..r.fallback_start + r.fallback_len]
                            == previous.fallback_orders.as_slice()
                        && &self.group_names.first[r.name_start..r.name_start + r.name_len]
                            == previous.name.as_slice()
                },
                |r| OrdersGroupPlanRow {
                    group: r.group,
                    red: r.red,
                    green: r.green,
                    blue: r.blue,
                    alpha: r.alpha,
                    primary_orders: owned_vec(copy_vec(
                        &self.root_orders.first[r.primary_start..r.primary_start + r.primary_len],
                    )),
                    fallback_orders: owned_vec(copy_vec(
                        &self.root_orders.first
                            [r.fallback_start..r.fallback_start + r.fallback_len],
                    )),
                    name: owned_vec(copy_vec(
                        &self.group_names.first[r.name_start..r.name_start + r.name_len],
                    )),
                },
            ),
            project_table::<tables::Fronts, _>(
                projection.as_deref_mut(),
                outcomes[2],
                &self.fronts.rows.rows,
                |r| u128::from(r.front),
                |r, previous| {
                    let sections = &self.fronts.sections.first
                        [r.section_start..r.section_start + r.section_len];
                    if sections.len() != previous.section_ids.len()
                        || sections.len() != previous.section_ends.len()
                    {
                        return false;
                    }
                    let mut offset = 0usize;
                    for (index, section) in sections.iter().enumerate() {
                        if section.id != previous.section_ids[index] {
                            return false;
                        }
                        let Some(end) = offset.checked_add(section.pair_len) else {
                            return false;
                        };
                        if end as u32 != previous.section_ends[index] {
                            return false;
                        }
                        let Some(prev_pairs) = previous.province_pairs.get(offset..end) else {
                            return false;
                        };
                        if &self.fronts.pairs.first
                            [section.pair_start..section.pair_start + section.pair_len]
                            != prev_pairs
                        {
                            return false;
                        }
                        offset = end;
                    }
                    offset == previous.province_pairs.len()
                },
                |r| {
                    let mut row = FrontRow {
                        front: r.front,
                        ..Default::default()
                    };
                    let sections = &self.fronts.sections.first
                        [r.section_start..r.section_start + r.section_len];
                    let pairs = sections
                        .iter()
                        .try_fold(0_usize, |count, section| {
                            count.checked_add(section.pair_len)
                        })
                        .unwrap_or(usize::MAX);
                    if engine_allocation::reserve_exact(&mut row.section_ids, sections.len())
                        .is_err()
                        || engine_allocation::reserve_exact(&mut row.section_ends, sections.len())
                            .is_err()
                        || engine_allocation::reserve_exact(&mut row.province_pairs, pairs).is_err()
                    {
                        return row;
                    }
                    for section in sections {
                        row.section_ids.push(section.id);
                        row.province_pairs.extend_from_slice(
                            &self.fronts.pairs.first
                                [section.pair_start..section.pair_start + section.pair_len],
                        );
                        row.section_ends.push(row.province_pairs.len() as u32);
                    }
                    row
                },
            ),
            scalar_table::<tables::InvasionPreparations, _>(
                projection,
                outcomes[3],
                &self.invasions.rows,
                |r| RowCodec::key(&invasion(r)),
                invasion,
            ),
        ]
    }
}

