use std::sync::{Arc, Mutex};

use dataset::testing::Campaign;
use dataset::{Dataset, Facts, Fold, Hour, Instance, Registration, State};

static CAPTURED: Mutex<Vec<State>> = Mutex::new(Vec::new());
static RUN_LOCK: Mutex<()> = Mutex::new(());
static TARGET: Mutex<Option<fn(&Instance, &Facts) -> Box<dyn Fold>>> = Mutex::new(None);

struct CaptureFold(Box<dyn Fold>);

impl Fold for CaptureFold {
    fn hour(&mut self, at: &Hour<'_>) {
        self.0.hour(at);
    }

    fn gap(&mut self, reason: &str) {
        self.0.gap(reason);
    }

    fn gap_at(&mut self, hour: i32, reason: &str) {
        self.0.gap_at(hour, reason);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let changed = self.0.take(out);
        CAPTURED.lock().unwrap().push(self.0.shown().clone());
        changed
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.0.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.0.fault()
    }

    fn shown(&self) -> &State {
        self.0.shown()
    }

    fn state(&self) -> Arc<State> {
        self.0.state()
    }
}

fn open_captured(instance: &Instance, facts: &Facts) -> Box<dyn Fold> {
    let opener = TARGET.lock().unwrap().expect("target opener");
    Box::new(CaptureFold(opener(instance, facts)))
}

pub fn capture_states(campaign: &Campaign, dataset: &'static Dataset, instance: &Instance) -> Vec<State> {
    let _guard = RUN_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    CAPTURED.lock().unwrap().clear();
    *TARGET.lock().unwrap() = Some(dataset.open);
    let leaked: &'static Dataset = Box::leak(Box::new(Dataset {
        descriptor: dataset.descriptor,
        inputs: dataset.inputs,
        stored: dataset.stored,
        seed: dataset.seed,
        series: dataset.series,
        open: open_captured,
    }));
    let _ = bake::testing::stored_digest(campaign, Registration::Chain(leaked), instance, &[]);
    let out = std::mem::take(&mut *CAPTURED.lock().unwrap());
    *TARGET.lock().unwrap() = None;
    out
}

#[macro_export]
macro_rules! make_campaign {
    ($facts:expr, $hours:expr, $stretches:expr, $write:expr) => {{
        let hours: u32 = $hours;
        dataset::testing::Campaign {
            facts: $facts,
            recording: dataset::testing::recording(hours, $write),
            stretches: $stretches,
            span: timeline::Span::new(0, hours as i32 - 1).unwrap(),
            witnessed: std::collections::BTreeMap::new(),
        }
    }};
}
