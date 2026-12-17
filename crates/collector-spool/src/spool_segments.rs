use collector_workers::spool_phases::{HELPER, Phase, PhaseObserver, Steps};
use replay_data::rows::TABLE_COUNT;
use replay_data::{BranchId, Hour, rows::TableId};
use replay_frame::{
    frame::FrameEncoder, frame::FrameInput, frame::TableInput, frame::TableSegment,
    frame::TableView,
};
use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicUsize, Ordering},
};

const SEGMENT_ROWS: usize = 64;

fn weight(encoder: &FrameEncoder, table: TableId, input: &TableInput) -> usize {
    match input {
        TableInput::Sampled(TableView::Complete(rows) | TableView::Truncated { rows, .. }) => {
            rows.len()
        }
        TableInput::SharedComplete(rows) => {
            if encoder
                .shared_baseline(table)
                .is_some_and(|baseline| std::sync::Arc::ptr_eq(baseline, rows))
            {
                0
            } else {
                rows.len()
            }
        }
        TableInput::ComparedChanges { rows, .. } => rows.len(),
        TableInput::SliceUpdate { update, .. }
        | TableInput::UniformOptionalI32 { update, .. } => update.rows().len(),
        TableInput::ComparedEqual(_)
        | TableInput::Sampled(TableView::Unavailable { .. } | TableView::NotRecorded { .. }) => 0,
    }
}

pub(crate) fn encode_keeping(
    encoder: &FrameEncoder,
    source: &FrameInput,
    target: (BranchId, Hour, bool),
    kept: impl Fn(TableId) -> bool,
    helpers: collector_workers::spool_helper::Helpers<'_>,
) -> [Option<TableSegment>; TABLE_COUNT] {
    encode_keeping_with_steps(encoder, source, target, kept, helpers, &HELPER)
}

fn encode_keeping_with_steps(
    encoder: &FrameEncoder,
    source: &FrameInput,
    (branch, hour, force): (BranchId, Hour, bool),
    kept: impl Fn(TableId) -> bool,
    helpers: collector_workers::spool_helper::Helpers<'_>,
    steps: &Steps<impl PhaseObserver + Sync>,
) -> [Option<TableSegment>; TABLE_COUNT] {
    let context = encoder.frame_context(branch, hour, force);
    let mut order = [(0_usize, 0_usize, false); TABLE_COUNT];
    let mut count = 0;
    for table in TableId::ALL {
        let keep = kept(table);
        let rows = weight(encoder, table, &source.tables[table.index()]);
        if rows >= SEGMENT_ROWS {
            order[count] = (rows, table.index(), keep);
            count += 1;
        }
    }
    let order = &mut order[..count];
    let total_rows: usize = order.iter().map(|&(rows, _, _)| rows).sum();
    if order.len() < 2 || total_rows < 2048 {
        return std::array::from_fn(|_| None);
    }
    order.sort_unstable_by(|a, b| b.cmp(a));
    let segments: [Mutex<Option<TableSegment>>; TABLE_COUNT] =
        std::array::from_fn(|_| Mutex::new(None));
    let next = AtomicUsize::new(0);
    let order = &*order;
    let work = || loop {
        let slot = next.fetch_add(1, Ordering::Relaxed);
        let Some(&(_, index, keep)) = order.get(slot) else {
            break;
        };
        if collector_memory::terminal::failed() {
            break;
        }
        let table = TableId::ALL[index];
        let segment = if keep {
            encoder.encode_segment(&context, table, &source.tables[index])
        } else {
            encoder.validate_unencoded_segment(&context, table, &source.tables[index])
        };
        if let Ok(segment) = segment {
            *segments[index]
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(segment);
        }
    };
    let allocation_context = collector_memory::terminal::context();
    let job = || {
        let _phase = collector_memory::terminal::enter(collector_memory::terminal::Phase::Encode);
        collector_memory::terminal::set_context(allocation_context);
        let _span =
        // SAFETY: This worker records phases on the counters assigned to its spool role.
        unsafe { steps.span(Phase::Encode) };
        work();
    };
    // SAFETY: The spool owns this conversion round and uses no helper in a competing round.
    unsafe { helpers.join_each(&job, work) };
    segments.map(|segment| segment.into_inner().unwrap_or_else(PoisonError::into_inner))
}
