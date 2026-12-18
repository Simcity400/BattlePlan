use engine_native::{cland_combat, cship};
use engine_native_memory::{Memory, walk::Outcome};

pub trait ShipSources {
    fn begin_sources(&mut self);
    fn visit_task(&mut self, fields: cship::TaskForceFields);
    fn visit_source(&mut self, pointer: usize, source: &cship::Row);
    fn finish_sources(&mut self, parent: Outcome);
}

pub trait CombatProgress {
    /// # Safety
    /// Only the admitted hour's sole combat capture (or an isolated fixture holding
    /// `test_globals()`) may take the process-wide daily observer baseline loan; pair with
    /// [`Self::finish`] to return it.
    unsafe fn begin(&mut self);
    fn visit(&mut self, memory: &impl Memory, base: usize, source: cland_combat::Source);
    /// # Safety
    /// Only the admitted hour's sole combat capture (or an isolated fixture holding
    /// `test_globals()`) may publish the updated daily observer baseline and report observer sizing
    /// demand while observer storage remains live.
    unsafe fn finish(&mut self, parent: Outcome);
}
