
use replay_data::rows::TableId;
use replay_frame::frame::{DecodedFrame, ViewIdentity, view_reads};
use std::sync::{Arc, Mutex};

pub struct Carried<V, E> {
    held: Mutex<Option<Held<V, E>>>,
}

struct Held<V, E> {
    reads: Vec<(TableId, ViewIdentity)>,
    extra: E,
    value: Arc<V>,
}

impl<V, E> Default for Carried<V, E> {
    fn default() -> Self {
        Self { held: Mutex::new(None) }
    }
}

impl<V, E: PartialEq> Carried<V, E> {
    pub fn get_or_build<Error>(
        &self,
        frame: &DecodedFrame,
        also: &[TableId],
        extra: E,
        build: impl FnOnce() -> Result<V, Error>,
    ) -> Result<Arc<V>, Error> {
        {
            let held = self.held.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(last) = held.as_ref()
                && last.extra == extra
                && last.reads.iter().all(|(table, identity)| identity.is(&frame.tables[table.index()]))
            {
                for (table, _) in &last.reads {
                    let _ = &*frame.tables[table.index()];
                }
                return Ok(Arc::clone(&last.value));
            }
        }
        let (value, views, walked) = view_reads::record_walked(|| {
            for table in also {
                let _ = &*frame.tables[table.index()];
            }
            build()
        });
        let value = Arc::new(value?);
        *self.held.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = walked.is_empty().then(|| Held {
            reads: TableId::ALL
                .iter()
                .filter_map(|&table| {
                    let view = &frame.tables[table.index()];
                    views.iter().find(|read| read.is(view)).map(|read| (table, read.clone()))
                })
                .collect(),
            extra,
            value: Arc::clone(&value),
        });
        Ok(value)
    }
}
