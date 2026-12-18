use crate::extended::PhysicalNavyCapacities;
use engine_native_memory::Memory;
use engine_native::{ccountry, cfleet};
use engine_naval_history::country_naval_movement_inputs as native;

#[derive(Clone, Copy, Default)]
pub struct Demand {
    pub capacities: PhysicalNavyCapacities,
    pub name_rows: usize,
    pub name_bytes: usize,
    pub supply_origins: usize,
    pub port: engine_native::ctask_force::port_mission::Demand,
    first_reason: Option<&'static str>,
}

impl Demand {
    pub fn refusal(&self) -> Option<&'static str> {
        self.first_reason
    }

    fn refuse(&mut self, reason: &'static str) {
        self.first_reason.get_or_insert(reason);
    }

    fn bounds(&mut self, bounds: native::Bounds) {
        match bounds.navy_slots {
            Ok(count) => self.capacities.navies = self.capacities.navies.max(count),
            Err(reason) => self.refuse(reason),
        }
    }

    fn names(&mut self, observed: &TaskForces) {
        self.name_rows = self.name_rows.max(observed.name_rows);
        self.name_bytes = self.name_bytes.max(observed.name_bytes);
        if let Some(reason) = observed.name_failure {
            self.refuse(reason);
        }
    }

    fn supply(&mut self, observed: &TaskForces) {
        self.supply_origins = self.supply_origins.max(observed.supply_origins);
        if let Some(reason) = observed.supply_failure {
            self.refuse(reason);
        }
    }

    fn port(&mut self, observed: &TaskForces) {
        self.port.searchers = self.port.searchers.max(observed.port.searchers);
        self.port.avoided = self.port.avoided.max(observed.port.avoided);
        self.port.bytes = self.port.bytes.max(observed.port.bytes);
        self.port.references = self.port.references.max(observed.port.references);
        if engine_native::ctask_force::port_mission::reference_slots(self.port.references).is_none()
        {
            self.port
                .refusal
                .get_or_insert("port reference sizing overflow");
            self.refuse("port reference sizing overflow");
        }
        if let Some(reason) = observed.port.refusal {
            self.port.refusal.get_or_insert(reason);
            self.refuse(reason);
        }
    }
}

struct TaskForces {
    failure: Option<&'static str>,
    name_rows: usize,
    name_bytes: usize,
    name_failure: Option<&'static str>,
    supply_origins: usize,
    supply_failure: Option<&'static str>,
    port: engine_native::ctask_force::port_mission::Demand,
}

fn task_forces<M: Memory>(
    memory: &M,
    base: usize,
    countries: &ccountry::Reader<'_, M>,
) -> TaskForces {
    let mut observed = TaskForces {
        failure: None,
        name_rows: 0,
        name_bytes: 0,
        name_failure: None,
        supply_origins: 0,
        supply_failure: None,
        port: engine_native::ctask_force::port_mission::Demand::default(),
    };
    let walk = cfleet::visit_task_forces(memory, base, countries, |event| {
        let cfleet::Visit::TaskForce(visit, _) = event else {
            return Ok(());
        };
        match observed.name_rows.checked_add(1) {
            Some(count) => observed.name_rows = count,
            None => {
                observed
                    .name_failure
                    .get_or_insert("task-force name sizing row overflow");
            }
        }
        match engine_native::ctask_force::cached_name_demand(memory, base, visit.task, visit.id) {
            Ok(bytes) => match observed.name_bytes.checked_add(bytes) {
                Some(count) => observed.name_bytes = count,
                None => {
                    observed
                        .name_failure
                        .get_or_insert("task-force name sizing byte overflow");
                }
            },
            Err(reason) => {
                observed.name_failure.get_or_insert(reason);
            }
        }
        match engine_native_parts::cunit_supply_inputs::origin_demand(memory, visit.task) {
            Ok(count) => match observed.supply_origins.checked_add(count) {
                Some(count) => observed.supply_origins = count,
                None => {
                    observed
                        .supply_failure
                        .get_or_insert("task-force supply sizing origin overflow");
                }
            },
            Err(failure) => {
                observed.supply_failure.get_or_insert(failure.reason());
            }
        }
        let port =
            engine_native::ctask_force::port_mission::demand(memory, base, visit.task, visit.kind);
        for (total, count) in [
            (&mut observed.port.searchers, port.searchers),
            (&mut observed.port.avoided, port.avoided),
            (&mut observed.port.bytes, port.bytes),
            (&mut observed.port.references, port.references),
        ] {
            if let Some(sum) = total.checked_add(count) {
                *total = sum;
            } else {
                *total = usize::MAX;
                observed
                    .port
                    .refusal
                    .get_or_insert("port sizing occurrence sum overflow");
            }
        }
        if let Some(reason) = port.refusal {
            observed.port.refusal.get_or_insert(reason);
        }
        Ok(())
    });
    if let Err(reason) = walk {
        observed.failure.get_or_insert(reason);
    }
    observed
}

pub fn observe(memory: &impl Memory, base: usize, state: usize) -> Demand {
    let mut demand = Demand::default();
    let reader = native::Reader::new(memory, base, state);
    let bounds = reader.bounds();
    demand.bounds(bounds);
    match ccountry::Reader::new(memory, base, state) {
        Ok(countries) => {
            let observed = task_forces(memory, base, &countries);
            demand.names(&observed);
            demand.supply(&observed);
            if let Some(reason) = observed.failure {
                demand.refuse(reason);
            }
            demand.port(&observed);
        }
        Err(reason) => demand.refuse(reason),
    }
    demand
}
