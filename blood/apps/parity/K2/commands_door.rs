
pub mod parity {
    use super::*;
    pub use collector_hooks::hook::Registers;
    pub struct Observer { live: Live, drain: Drain }
    impl Observer {
        pub fn new(memory: &impl Memory, base: usize) -> io::Result<Self> {
            let mut live = Live::new(memory, base, |_, _| {})?;
            live.capture = 1;
            live.capacity_demand.store(1024, Ordering::Relaxed);
            live.name_demand.store(256, Ordering::Relaxed);
            live.grow();
            Ok(Self { live, drain: Drain::default() })
        }
        pub fn catalog(&self) -> &[Kind] { &self.live.catalog }
        pub fn observe(&self, memory: &impl Memory, registers: &Registers, site: usize, world: u64, time: u64) {
            let before = self.live.failed.load(Ordering::Acquire);
            let result = self.live.observe_at(memory, registers, site, world, time, |_| {});
            let producer = unsafe { &*self.live.producer.get() };
            if let Err(reason) = result {
                self.live.fail(reason);
                self.live.closed_qpc.store(time, Ordering::Relaxed);
                self.live.closed_order.store(producer.next_order.saturating_sub(1), Ordering::Relaxed);
                self.live.closed_world.store(if producer.active { producer.world } else { 0 }, Ordering::Relaxed);
            }
            if self.live.failed.load(Ordering::Acquire) != before { self.live.failed_qpc.store(time, Ordering::Relaxed); }
        }
        pub fn drain(&mut self) -> Vec<Drained> { let mut out = Vec::new(); self.drain.take_live_into(&self.live, true, &mut out).unwrap(); out }
        pub fn losses(&self) -> (u64, Option<&'static str>) { (self.live.failed.load(Ordering::Acquire), self.live.first_failure.get()) }
        pub fn active(&self) -> bool { unsafe { (*self.live.producer.get()).active } }
    }
}
