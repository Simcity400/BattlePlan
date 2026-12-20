#[cfg(target_arch = "x86_64")]
mod observe;

use super::{Result, Snapshot};
use replay_data::rows::{NuclearStrikeRow, TableId, TableRows};

#[derive(Default)]
pub(in crate::native) struct Batch {
    rows: Vec<NuclearStrikeRow>,
    failure: Option<&'static str>,
    #[cfg(target_arch = "x86_64")]
    impact: Option<observe::Impact>,
}

#[derive(Default)]
pub(in crate::native) struct Output {
    received: Option<Box<Batch>>,
}

impl Output {
    pub(in crate::native) fn interrupt(&mut self) {
        self.received.get_or_insert_default().failure =
            Some("native nuclear strike observation interrupted");
    }

    pub(in crate::native) fn observe(&mut self, mut batch: Box<Batch>) {
        if self.received.is_some() {
            batch.failure = Some("multiple native nuclear strike intervals before one snapshot");
        }
        self.received = Some(batch);
    }

    pub(in crate::native) fn assemble(
        &mut self,
        snapshot: &mut Snapshot,
        hour: i32,
        continuous: bool,
        sequence: &mut u64,
    ) {
        let received = self.received.take();
        let result = if continuous {
            received
                .ok_or("native nuclear strike update was not observed")
                .and_then(|batch| batch.finish(hour, sequence))
        } else {
            Err(replay_data::events::PARTIAL_INTERVAL)
        };
        snapshot.record(TableId::NuclearStrikes, result);
    }
}

impl Batch {
    fn finish(mut self, hour: i32, sequence: &mut u64) -> Result<TableRows> {
        if let Some(reason) = self.failure {
            return Err(reason);
        }
        #[cfg(target_arch = "x86_64")]
        if self.impact.is_some() {
            return Err("native nuclear strike did not finish");
        }
        let end = sequence
            .checked_add(self.rows.len() as u64)
            .ok_or("native nuclear strike sequence overflow")?;
        for (id, row) in (*sequence..end).zip(&mut self.rows) {
            if row.hour != hour {
                return Err("native nuclear strike belongs to another hour");
            }
            row.id = id;
        }
        *sequence = end;
        Ok(TableRows::NuclearStrikes(self.rows))
    }
}
