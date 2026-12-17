use crate::{
    clock::qpc,
    projection::{Projection, project_table},
    table_capture::CaptureRows,
};
use engine_allocation::{copy_vec, owned_vec};
use engine_native_memory::{Memory, walk::Outcome};
use engine_native::{corders_group::Root, cunit_leader};
use replay_data::{rows::LeaderPortraitRow, rows::TableId, rows::tables};
use replay_frame::frame::TableInput;

pub const N: usize = 1;
pub const TABLES: [TableId; N] = [TableId::LeaderPortraits];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    rows: usize,
    sources: usize,
}

collector_primitives::capacity_max!(Capacities { rows, sources });

impl Capacities {
    pub fn presize(&mut self, memory: &impl Memory, base: usize) -> Result<(), &'static str> {
        let count = collector_extended_support::demand::rows(
            engine_native::corders_group::count_roots(memory, base),
        )?;
        crate::table_capture::grow_capacity(&mut self.rows, count);
        crate::table_capture::grow_capacity(&mut self.sources, count);
        Ok(())
    }
}

pub struct Captured {
    rows: CaptureRows<cunit_leader::PortraitRow<engine_native_memory::capture_text::Owned>>,
    sources: CaptureRows<(u64, usize)>,
}
impl Captured {
    pub fn fail_capture(&mut self, hour: i32, force_full: bool, reason: &'static str) {
        self.rows
            .fail(super::failed_capture(TABLES[0], hour, force_full, reason));
        self.sources.fail(self.rows.outcome);
    }

    pub fn vacant() -> Self {
        Self::with_capacities(&Capacities {
            rows: 0,
            sources: 0,
        })
    }

    pub fn with_capacities(capacity: &Capacities) -> Self {
        Self {
            rows: CaptureRows::new(capacity.rows),
            sources: CaptureRows::new(capacity.sources),
        }
    }
    pub fn reset(&mut self) {
        self.rows.reset();
        self.sources.reset();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes()
            + self.sources.allocated_bytes()
            + self
                .rows
                .rows
                .iter()
                .flat_map(|row| &row.strings)
                .map(engine_native_memory::capture_text::Owned::allocated_bytes)
                .sum::<usize>()
    }
    pub fn grow(&mut self, capacity: &mut Capacities) {
        self.rows.grow(&mut capacity.rows);
        self.sources.grow(&mut capacity.sources);
    }
    pub fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        roots: &[Root],
        outcome: Outcome,
    ) -> [u64; N] {
        let _reads = crate::read_accounting::table(TABLES[0]);
        let begin = qpc();
        self.sources.reset();
        if let Outcome::Rows { len } = outcome
            && let Some(roots) = roots.get(..len)
        {
            let acquired = cunit_leader::walk_hq_portraits(
                memory,
                base,
                roots,
                &mut self.sources.rows,
                &mut self.rows.rows,
            );
            self.rows.outcome = acquired.outcome;
            self.sources.outcome = acquired.sources;
        } else {
            let reason = match outcome {
                Outcome::Unavailable { reason } => reason,
                _ => "HQ portrait orders census incomplete",
            };
            self.rows.outcome = Outcome::Unavailable { reason };
            self.sources.outcome = self.rows.outcome;
        }
        [qpc().saturating_sub(begin).max(0) as u64]
    }
    pub fn sources(&self) -> Option<&[(u64, usize)]> {
        match (self.rows.outcome, self.sources.outcome) {
            (Outcome::Rows { .. }, Outcome::Rows { len }) => self.sources.rows.get(..len),
            _ => None,
        }
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [self.rows.outcome]
    }

    pub fn table_inputs(&self, projection: Option<&mut Projection<'_>>) -> [TableInput; N] {
        [project_table::<tables::LeaderPortraits, _>(
            projection,
            self.outcomes()[0],
            &self.rows.rows,
            |row| u128::from(row.leader),
            |row, previous| {
                row.leader == previous.leader
                    && row.character == previous.character
                    && row.strings[0].as_bytes() == previous.portrait_c0
                    && row.strings[1].as_bytes() == previous.portrait_e0
                    && row.strings[2].as_bytes() == previous.portrait_100
            },
            |r| LeaderPortraitRow {
                leader: r.leader,
                character: r.character,
                portrait_c0: owned_vec(copy_vec(r.strings[0].as_bytes())),
                portrait_e0: owned_vec(copy_vec(r.strings[1].as_bytes())),
                portrait_100: owned_vec(copy_vec(r.strings[2].as_bytes())),
            },
        )]
    }
}
