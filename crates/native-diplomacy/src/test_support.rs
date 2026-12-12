use dataset::testing::Campaign;
use dataset::{Dataset, Instance, Registration, State, StreamDataset};

pub fn capture_states(campaign: &Campaign, dataset: &'static Dataset, instance: &Instance) -> Vec<State> {
    dataset_fixtures::states(campaign, Registration::Chain(dataset), instance).into_values().collect()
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

pub fn capture_stream(campaign: &Campaign, dataset: &'static StreamDataset, instance: &Instance) -> Vec<(i32, Vec<u8>)> {
    dataset_fixtures::stream_hours(campaign, Registration::Stream(dataset), instance)
}
