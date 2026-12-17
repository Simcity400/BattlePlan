use super::*;
use collector_observers::country_input_changes::{Changes, Table};
use engine_native_memory::{Memory, walk::Outcome};
use engine_native_memory::test_memory::TestMemory;
use std::sync::{atomic::AtomicUsize};

struct Unreadable;
impl Memory for Unreadable {
    fn copy(&self, _: usize, _: &mut [u8]) -> bool {
        false
    }
}
#[derive(Default)]
struct Marks(AtomicUsize);
impl Changes for Marks {
    fn take(&self, table: Table, visit: &mut dyn FnMut(usize)) -> Option<u64> {
        assert_eq!(table, Table::Projects);
        self.0.fetch_add(1, Ordering::Relaxed);
        visit(1);
        Some(0)
    }
}
#[test]
fn either_split_gated_failure_keeps_the_combined_failure() {
    for (rest_ok, projects_ok) in [(true, false), (false, true), (false, false)] {
        let mut frame = crate::extended::Captured::with_capacities(&Default::default());
        let mut request = frame.take_gated_request(
            11,
            0x1000,
            24,
            false,
            Box::new(collector_certificates::slicing::SliceFingerprints::new()),
            None,
        );
        let mut projects = request.take_projects();
        projects.capture(&TestMemory::new(&Unreadable), &TestMemory::new(&Unreadable), &Marks::default());
        request.packs.capture(&TestMemory::new(&Unreadable), 11, 0x1000, 24, false);
        request.restore_projects(projects);
        frame.restore_gated_request(request, rest_ok && projects_ok);
        let actual = frame.outcomes();
        let mut reference = crate::extended::Captured::with_capacities(&Default::default());
        let request = reference.take_gated_request(
            11,
            0x1000,
            24,
            false,
            Box::new(collector_certificates::slicing::SliceFingerprints::new()),
            None,
        );
        reference.restore_gated_request(request, false);
        assert_eq!(actual, reference.outcomes());
        assert_eq!(
            actual[replay_data::rows::TableId::Projects.index()],
            Outcome::Unavailable {
                reason: "gated acquisition failed"
            }
        );
    }
}
