
use engine_allocation as allocation;
use engine_map_air::{map_air_base_reference::BaseReference, map_air_base_reference::Host};
use engine_native_air::cair_base;
use engine_native_memory::walk::Outcome;
use replay_data::{rows::AirReferenceWitnessRow, rows::tables};
use replay_frame::frame::TableView;

use crate::table_conversion::table;

#[derive(Clone, Copy, Default)]
pub struct BaseWitness {
    pub handle: u64,
    pub base: Option<BaseReference>,
    pub host_owner: Option<u32>,
    pub host_without_task_force: bool,
}

pub fn capture_hosts(
    witnesses: &mut [BaseWitness],
    mut read: impl FnMut(u64) -> Result<Host, &'static str>,
) -> Result<(), &'static str> {
    witnesses.sort_unstable_by_key(|witness| witness.base.map_or(0, |base| base.host));
    let result = (|| {
        let mut previous = 0;
        let mut host = Host::Unresolved;
        for witness in witnesses.iter_mut() {
            let handle = witness.base.map_or(0, |base| base.host);
            if handle != previous {
                host = read(handle)?;
                previous = handle;
            }
            witness.host_owner = match host {
                Host::Owner(owner) => Some(owner),
                _ => None,
            };
            witness.host_without_task_force = host == Host::NoTaskForce;
        }
        Ok(())
    })();
    witnesses.sort_unstable_by_key(|witness| witness.handle);
    result
}

pub fn table_view(
    outcome: Outcome,
    witnesses: &[BaseWitness],
    manager: Option<&[cair_base::Row]>,
) -> TableView {
    let mut listed: Vec<&cair_base::Row> = Vec::new();
    if allocation::reserve(&mut listed, manager.map_or(0, <[cair_base::Row]>::len)).is_err() {
        return crate::table_conversion::unavailable("");
    }
    listed.extend(manager.into_iter().flatten());
    listed.sort_unstable_by_key(|row| row.id);
    let mut rows = Vec::new();
    let count = witnesses
        .iter()
        .filter(|witness| witness.base.is_some())
        .count();
    if allocation::reserve_push_batch(&mut rows, count).is_err() {
        return crate::table_conversion::unavailable("");
    }
    rows.extend(witnesses.iter().filter_map(|witness| {
        let base = witness.base?;
        let listed = listed
            .binary_search_by_key(&witness.handle, |row| row.id)
            .ok()
            .map(|index| listed[index])
            .is_some_and(|row| {
                row.kind == base.kind
                    && row.state == base.state
                    && row.host == base.host
                    && match base.state {
                        Some(_) => row.province == base.province,
                        None => true,
                    }
            });
        Some(if listed {
            AirReferenceWitnessRow {
                handle: witness.handle,
                host_owner: witness.host_owner,
                host_without_task_force: witness.host_without_task_force,
                ..Default::default()
            }
        } else {
            AirReferenceWitnessRow {
                handle: witness.handle,
                base_kind: Some(base.kind),
                state: base.state,
                province: base.province,
                host: Some(base.host),
                host_owner: witness.host_owner,
                host_without_task_force: witness.host_without_task_force,
            }
        })
    }));
    let outcome = match outcome {
        Outcome::Rows { .. } => Outcome::Rows { len: rows.len() },
        Outcome::Truncated { unread_rows, .. } => Outcome::Truncated {
            len: rows.len(),
            unread_rows,
        },
        unavailable => unavailable,
    };
    table::<tables::AirReferenceWitnesses, _>(outcome, &rows, Clone::clone)
}
