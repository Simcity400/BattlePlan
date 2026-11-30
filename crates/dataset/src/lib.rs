pub mod catalogue;
mod descriptor;
mod identity;
pub mod rows;
mod state;
mod store;

pub use descriptor::{ART, Cadence, CellKind, ColumnSpec, Descriptor, Instance, NAME, PAINT, ParamError, ParamSpec, Params, Shape};
pub use identity::{Identities, Identity};
pub use linkme;
pub use state::{State, StateCodec, StateDelta};
pub use store::{CHUNK_HOURS, Manifest, Recording, cache_key, chunk_of, chunks, committed_identity, hours, manifest_path, read_manifests, recording_identity, recording_identity_with, write_manifest};

#[linkme::distributed_slice]
pub static DATASETS: [&'static Descriptor];

#[macro_export]
macro_rules! register {
    ($descriptor:path) => {
        const _: () = {
            #[$crate::linkme::distributed_slice($crate::DATASETS)]
            #[linkme(crate = $crate::linkme)]
            static REGISTERED: &'static $crate::Descriptor = &$descriptor;
        };
    };
}

pub fn all() -> impl Iterator<Item = &'static Descriptor> {
    let mut all: Vec<&'static Descriptor> = DATASETS.iter().copied().collect();
    all.sort_by_key(|d| d.name);
    all.into_iter()
}

pub fn find(name: &str) -> Option<&'static Descriptor> {
    DATASETS.iter().copied().find(|d| d.name == name)
}

#[cfg(test)]
mod tests;
