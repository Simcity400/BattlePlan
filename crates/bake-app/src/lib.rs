pub mod cli;
pub mod data;
mod open;
pub mod oracles;
mod pictures;

pub use open::{Content, Inputs, Sourced, cli_inputs, commands, open, open_with, sourced, sourced_with};
pub use pictures::{Pictures, verify_pictures};

pub fn registered() -> Vec<dataset::Registration> {
    catalogue::datasets().collect()
}

#[cfg(test)]
mod facts_tests;

#[cfg(test)]
mod identity_tests;

#[cfg(test)]
mod present_tests;

#[cfg(test)]
mod recorder_facts_tests;

#[cfg(test)]
mod review_tests;

#[cfg(test)]
mod seed_tests;
