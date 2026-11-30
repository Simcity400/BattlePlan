use dataset::{Cadence, Descriptor, Shape};

pub static SUBJECTS: Descriptor = Descriptor {
    name: "diplomacy.subjects",
    version: 1,
    title: "Subject relations",
    shape: Shape::History,
    key: "The overlord's and the subject's own country ids, as Subjects holds them; a run lasts while the recording holds the pair",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the recording does not cover, or covers with Subjects not complete, ends every run unseen and is a gap in the history; a run already held when the recording first sees it is marked held before",
};
