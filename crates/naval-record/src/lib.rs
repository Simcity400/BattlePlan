mod battles;
mod commander;
mod conditions;
mod country;
mod fleets;
mod hour;
mod interceptions;
mod ships;
mod sources;
mod wings;

pub use battles::{BattleChoice, Fought, battle, battles};
pub use fleets::{FleetChoice, fleets, side};
pub use game_model::battle_link::NavalBattleKey;
pub use sources::Bonuses;

use dataset::Facts;
use recording::{Line, Reader};

#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub reader: &'a Reader,
    pub line: &'a Line,
    pub facts: &'a Facts,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Read<T> {
    pub value: T,
    pub notes: Vec<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Notes(Vec<String>);

impl Notes {
    pub fn add(&mut self, note: impl Into<String>) {
        let note = note.into();
        if !self.0.contains(&note) {
            self.0.push(note);
        }
    }

    pub fn with<T>(self, value: T) -> Read<T> {
        Read { value, notes: self.0 }
    }
}

impl From<Notes> for Vec<String> {
    fn from(notes: Notes) -> Self {
        notes.0
    }
}
