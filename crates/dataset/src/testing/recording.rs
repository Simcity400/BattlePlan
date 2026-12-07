use crate::live::Standing;
use crate::fold::{Hour, Input, column};
use crate::source::StoreInputs;
use replay_columnar::{manifest::Status, store::Store};
use replay_journal::synthetic::JournalStore;
use std::sync::Arc;

#[derive(Clone)]
pub struct Recording(Arc<[Run]>);

struct Run {
    first: i32,
    hours: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Recording {
    pub(super) fn generate(runs: &[(i32, u32)], mut write: impl FnMut(&mut replay_journal::synthetic::Synthetic, u32, u32)) -> Self {
        let runs = runs.iter().enumerate().map(|(index, &(first, count))| {
            let mut synthetic = replay_journal::synthetic::Synthetic::new(1, first).unwrap();
            let hours = (0..count).map(|ordinal| {
                write(&mut synthetic, index as u32, ordinal);
                synthetic.end_encoded(|manifest, sections| (manifest.to_vec(), sections.to_vec())).unwrap()
            }).collect();
            Run { first, hours }
        }).collect::<Vec<_>>();
        Self(runs.into())
    }

    pub fn cursor(&self, run: u32, inputs: &[Input]) -> Cursor<'_> {
        Cursor(self.cursors(run, &[inputs]))
    }

    pub fn cursors(&self, run: u32, readers: &[&[Input]]) -> Cursors<'_> {
        let run = &self.0[run as usize];
        let mut journal = JournalStore::empty();
        journal.begin(run.first);
        let readers = readers
            .iter()
            .map(|inputs| {
                let tables: Vec<_> = inputs.iter().map(|i| (i.table, i.columns.iter().map(|c| column(i.table, c)).collect(), i.keyed)).collect();
                Reader { inputs: StoreInputs::new(journal.store(), &tables), map: (0..tables.len()).collect(), before: vec![None; tables.len()] }
            })
            .collect();
        Cursors { run, next: 0, journal, readers }
    }

    pub fn hours(&self, run: u32) -> usize {
        self.0[run as usize].hours.len()
    }
}

struct Reader {
    inputs: StoreInputs,
    map: Vec<usize>,
    before: Vec<Option<Status>>,
}

pub struct Cursors<'a> {
    run: &'a Run,
    next: usize,
    journal: JournalStore,
    readers: Vec<Reader>,
}

impl Cursors<'_> {
    pub fn advance(&mut self, hour: i32) {
        let ordinal = usize::try_from(i64::from(hour) - i64::from(self.run.first)).unwrap();
        assert!(ordinal >= self.next);
        while self.next <= ordinal {
            for reader in &mut self.readers {
                reader.inputs.statuses(self.journal.store(), &mut reader.before);
            }
            let (header, sections) = &self.run.hours[self.next];
            let store = self.journal.apply(header, sections);
            for reader in &mut self.readers {
                reader.inputs.hour(store, self.next == 0).unwrap();
            }
            self.next += 1;
        }
    }

    pub fn at(&mut self, reader: usize, hour: i32, fresh: bool) -> Hour<'_> {
        let ordinal = usize::try_from(i64::from(hour) - i64::from(self.run.first)).unwrap();
        assert_eq!(ordinal + 1, self.next, "an hour is read after the cursor reaches it");
        let reader = &mut self.readers[reader];
        if fresh { reader.before.fill(None); }
        Hour::stored(hour, fresh, reader.inputs.inputs(), self.journal.store(), &reader.map, &reader.before)
    }
}

pub struct Cursor<'a>(Cursors<'a>);

impl Cursor<'_> {
    pub fn at(&mut self, hour: i32, fresh: bool) -> Hour<'_> {
        self.0.advance(hour);
        self.0.at(0, hour, fresh)
    }

    pub fn standing(&self) -> Standing {
        let store = self.0.journal.store();
        self.0.readers[0].inputs.inputs().iter().map(|input| of(input.table(), crate::source::Source { input, store })).max_by_key(rank).unwrap_or(Standing::Complete)
    }

    pub(super) fn store(&self) -> &Store {
        self.0.journal.store()
    }
}

fn rank(standing: &Standing) -> u8 {
    match standing {
        Standing::Complete => 0,
        Standing::Truncated { .. } => 1,
        Standing::NotRecorded(_) => 2,
        Standing::Unavailable(_) => 3,
        Standing::Withheld(_) => 4,
    }
}

fn of(table: replay_data::rows::TableId, src: crate::source::Source) -> Standing {
    let title = || format!("{:?}", table);
    match src.status() {
        Status::Complete => Standing::Complete,
        Status::Truncated { missing } => Standing::Truncated { missing },
        Status::NotRecorded => Standing::NotRecorded(Arc::from(format!("{} is not recorded at this hour", title()))),
        Status::Unavailable { .. } => Standing::Unavailable(Arc::from(src.reason().filter(|r| !r.is_empty()).map_or_else(|| format!("{} is not available at this hour", title()), |r| format!("{}: {r}", title())))),
    }
}
