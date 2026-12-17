use collector_primitives::clock::qpc;

use crate::acquisition_gather;
use collector_observers::war_changes::{Changes, Counts};
use engine_allocation as allocation;
use engine_native_memory::{Memory, walk::Outcome};
use engine_native::{ccountry, cwar_relation};
use engine_native_intelligence::country_memory::Cache;

pub struct Request {
    pub countries: engine_allocation::SharedBox<Cache>,
    pub table: acquisition_gather::Request<Vec<cwar_relation::Row>>,
    pub snapshot: cwar_relation::OwnedSnapshotScratch,
    pub snapshot_sampled: bool,
    pub store: Option<Box<WarStore>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    token: (u64, u64),
    scope: (usize, usize),
}

#[derive(Default)]
pub struct WarStore {
    rows: Vec<cwar_relation::Row>,
    wars: Vec<usize>,
    countries: Vec<(usize, u32, u32)>,
    key: Option<Key>,
    census: Vec<(usize, u32, u32)>,
    walked: Vec<usize>,
}

impl WarStore {
    pub fn forget(&mut self) {
        self.key = None;
    }

    pub fn allocated_bytes(&self) -> usize {
        self.rows.capacity() * size_of::<cwar_relation::Row>()
            + (self.wars.capacity() + self.walked.capacity()) * size_of::<usize>()
            + (self.countries.capacity() + self.census.capacity()) * size_of::<(usize, u32, u32)>()
    }

    fn take_census(&mut self, countries: &impl Memory, base: usize, game_state: usize) -> bool {
        self.census.clear();
        let Ok(reader) = ccountry::Reader::new(countries, base, game_state) else {
            return false;
        };
        if allocation::advisory(|| allocation::reserve(&mut self.census, reader.count() as usize))
            .is_err()
        {
            return false;
        }
        for slot in 1..reader.count() {
            match reader.at(slot) {
                Ok(Some(country)) => {
                    self.census
                        .push((country.pointer, country.canonical_slot, country.id));
                }
                Ok(None) => {}
                Err(_) => return false,
            }
        }
        true
    }

    fn carry(&self, memory: &impl Memory, output: &mut Vec<cwar_relation::Row>) -> bool {
        output.clear();
        if allocation::advisory(|| allocation::reserve(output, self.rows.len())).is_err() {
            return false;
        }
        output.extend_from_slice(&self.rows);
        cwar_relation::read_casualties(memory, &self.wars, output)
    }

    fn hold(&mut self, rows: &[cwar_relation::Row], key: Key) {
        self.key = None;
        self.rows.clear();
        if allocation::advisory(|| allocation::reserve(&mut self.rows, rows.len())).is_err() {
            return;
        }
        self.rows.extend_from_slice(rows);
        std::mem::swap(&mut self.wars, &mut self.walked);
        std::mem::swap(&mut self.countries, &mut self.census);
        self.key = Some(key);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the capture fills the rows and snapshot from both memories with a change source"
    )]
    fn capture(
        &mut self,
        memory: &impl Memory,
        countries: &impl Memory,
        base: usize,
        game_state: usize,
        rows: &mut Vec<cwar_relation::Row>,
        snapshot: &mut cwar_relation::OwnedSnapshotScratch,
        changes: &dyn Changes,
    ) -> (Outcome, Counts) {
        let key = changes.quiet().map(|token| Key {
            token,
            scope: (base, game_state),
        });
        let census = self.take_census(countries, base, game_state);
        let matched = key.is_some() && self.key == key && census && self.census == self.countries;
        if matched && self.carry(memory, rows) {
            let len = rows.len();
            let counts = Counts {
                quiet: true,
                ..Counts::default()
            };
            return (Outcome::Rows { len }, counts);
        }
        let outcome = cwar_relation::walk_owned(
            memory,
            countries,
            base,
            game_state,
            rows,
            snapshot,
            Some(&mut self.walked),
        );
        let counts = Counts {
            read: true,
            ..Counts::default()
        };
        match (key, outcome) {
            (Some(key), Outcome::Rows { len })
                if census && self.walked.len() == len && changes.quiet() == Some(key.token) =>
            {
                self.hold(&rows[..len], key);
            }
            _ => self.key = None,
        }
        (outcome, counts)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Report {
    pub table: acquisition_gather::Report,
    pub table_ticks: i64,
}
impl Report {
    pub fn failed(reason: &'static str) -> Self {
        Self {
            table: acquisition_gather::Report {
                result: Outcome::Unavailable { reason },
            },
            table_ticks: 0,
        }
    }
}
impl Request {
    pub fn run(&mut self, memory: &impl Memory) -> Report {
        self.run_with(memory)
    }

    fn run_with(&mut self, memory: &impl Memory) -> Report {
        let _reads =
            collector_memory::read_accounting::table(replay_data::rows::TableId::WarRelations);
        let Self {
            countries,
            table,
            snapshot,
            snapshot_sampled,
            store,
        } = self;
        let cached = countries.view(memory);
        let (base, game_state) = (table.base, table.game_state);
        let begin = qpc();
        *snapshot_sampled = true;
        let table = table.run(|rows| match store.as_deref_mut() {
            Some(store) => {
                let (outcome, counts) = store.capture(
                    memory,
                    &cached,
                    base,
                    game_state,
                    rows,
                    snapshot,
                    &collector_observers::war_changes::Observer,
                );
                collector_observers::war_changes::record(&counts);
                outcome
            }
            None => {
                cwar_relation::walk_owned(memory, &cached, base, game_state, rows, snapshot, None)
            }
        });
        match table.result {
            Outcome::Rows { len } => collector_observers::event_feed_observer::note_wars(len),
            Outcome::Truncated { len, unread_rows } => {
                collector_observers::event_feed_observer::note_wars(len + unread_rows as usize)
            }
            Outcome::Unavailable { .. } => {}
        }
        Report {
            table,
            table_ticks: qpc() - begin,
        }
    }
}
