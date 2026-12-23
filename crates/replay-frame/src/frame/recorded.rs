use super::{Frame, Metrics, TableUpdate};
use crate::{BranchId, Hour};
use engine_allocation as allocation;
use std::{io, sync::Arc};

pub trait FrameSource {
    fn branch(&self) -> BranchId;
    fn hour(&self) -> Hour;
    fn keyframe(&self) -> bool;
    fn metrics(&self) -> &Metrics;
    fn update(&self, index: usize) -> &TableUpdate;
    fn shared_update(&self, index: usize) -> Option<&Arc<TableUpdate>> {
        let _ = index;
        None
    }
}
macro_rules! source {
    ($name:ty) => {
        impl FrameSource for $name {
            fn branch(&self) -> BranchId {
                self.branch
            }
            fn hour(&self) -> Hour {
                self.hour
            }
            fn keyframe(&self) -> bool {
                self.keyframe
            }
            fn metrics(&self) -> &Metrics {
                &self.metrics
            }
            fn update(&self, index: usize) -> &TableUpdate {
                &self.tables[index]
            }
        }
    };
}
source!(Frame);
macro_rules! forwarded_source {
    ($wrapper:ty) => {
        impl<T: FrameSource + ?Sized> FrameSource for $wrapper {
            fn branch(&self) -> BranchId {
                (**self).branch()
            }
            fn hour(&self) -> Hour {
                (**self).hour()
            }
            fn keyframe(&self) -> bool {
                (**self).keyframe()
            }
            fn metrics(&self) -> &Metrics {
                (**self).metrics()
            }
            fn update(&self, index: usize) -> &TableUpdate {
                (**self).update(index)
            }
            fn shared_update(&self, index: usize) -> Option<&Arc<TableUpdate>> {
                (**self).shared_update(index)
            }
        }
    };
}
forwarded_source!(Arc<T>);
forwarded_source!(Box<T>);
forwarded_source!(&T);

pub(super) fn copy_update(update: &TableUpdate) -> io::Result<TableUpdate> {
    Ok(match update {
        TableUpdate::Snapshot(rows) => TableUpdate::Snapshot(rows.try_clone_validated()?),
        TableUpdate::Truncated { rows, missing } => TableUpdate::Truncated {
            rows: rows.try_clone_validated()?,
            missing: *missing,
        },
        TableUpdate::Delta {
            baseline,
            changed,
            deleted,
        } => {
            let mut rows = allocation::vec(changed.len())?;
            for row in changed {
                rows.push(crate::rows::DeltaRow {
                    format: row.format,
                    key: row.key,
                    mask: row.mask,
                    recorded_fields: row.recorded_fields,
                    values: allocation::copy_vec(&row.values)?,
                });
            }
            TableUpdate::Delta {
                baseline: *baseline,
                changed: rows,
                deleted: allocation::copy_vec(deleted)?,
            }
        }
        TableUpdate::Unchanged { baseline } => TableUpdate::Unchanged {
            baseline: *baseline,
        },
        TableUpdate::Unavailable { reason } => TableUpdate::Unavailable {
            reason: allocation::string(reason)?,
        },
        TableUpdate::NotRecorded { mode } => TableUpdate::NotRecorded { mode: *mode },
        TableUpdate::Incompatible {
            reason,
            source_format,
            recorded_bytes,
        } => TableUpdate::Incompatible {
            reason: allocation::string(reason)?,
            source_format: *source_format,
            recorded_bytes: *recorded_bytes,
        },
    })
}
