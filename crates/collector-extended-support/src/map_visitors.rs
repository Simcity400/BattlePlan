use engine_native::{cland_combat, cship};
use engine_native_memory::{Memory, walk::Outcome};

pub trait ShipSources {
    fn begin_sources(&mut self);
    fn visit_task(&mut self, fields: cship::TaskForceFields);
    fn visit_source(&mut self, pointer: usize, source: &cship::Row);
    fn finish_sources(&mut self, parent: Outcome);
}

pub trait CombatProgress {
    fn begin(&mut self);
    fn visit(&mut self, memory: &impl Memory, base: usize, source: cland_combat::Source);
    /// # Safety
    /// Only the admitted hour's combat capture or an isolated fixture may report sizing demand.
    /// Keep history-event storage live until the call returns.
    unsafe fn finish(&mut self, parent: Outcome);
}
