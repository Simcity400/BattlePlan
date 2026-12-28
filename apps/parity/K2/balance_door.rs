
pub mod parity {
    use super::*;
    pub struct Book(Storage);
    pub struct Begun<'a>([Option<Binding<'a>>; 2], Option<usize>);
    pub struct Moving<'a>(Option<StampWrite<'a>>);
    pub fn refusals() -> String { REASONS.iter().zip(&REFUSALS).map(|(reason, count)| (reason, count.load(Ordering::Relaxed))).filter(|(_, count)| *count != 0).map(|(reason, count)| format!("{count} {reason}")).collect::<Vec<_>>().join("; ") }
    impl Book {
        pub fn new(owners: &[native::BalanceOwner], signal: i64) -> Self { Self(Storage::new(owners, signal).unwrap()) }
        pub fn begin(&self, memory: &impl Memory, record: usize, archetype: u32) -> Begun<'_> {
            let identity = native::balance_identity(memory, record, archetype);
            Begun(bind([Some(&self.0), None], identity, archetype, || native::balance_write_stores(memory, record, archetype).unwrap_or(true)), identity.ok().map(|(_, values)| values))
        }
        pub fn end(&self, mut begun: Begun<'_>, memory: &impl Memory, base: usize, record: usize, balance: i64, archetype: u32, stack: (usize, usize)) {
            for binding in begun.0.iter_mut().flatten() {
                match binding {
                    Binding::Cell(cell) => {
                        let (signal, result) = native::balance_write_with_signal(memory, base, record, balance, archetype, stack, begun.1);
                        cell.finish(signal, &mut || result);
                    }
                    Binding::Unidentified(write) => write.complete = true,
                }
            }
        }
        pub fn moving(&self, history: usize) -> Moving<'_> { Moving(self.0.owner(history).map(|owner| owner.generation.enter())) }
        pub fn fill(&self, rows: &mut [native::Row]) { self.0.fill(rows) }
    }
}
