use super::Report;
use replay::campaign::recorded::Recorded as Recording;
use replay_data::{
    event_feed_rows::EventFeedCounts, event_feed_rows::EventFeedCoverage,
    event_feed_rows::EventFeedHistoryRow, rows::TableId, rows::tables,
};
use replay_frame::frame::DecodedFrame;
use std::io;

pub fn compare(
    replay: &Recording,
    frame: &DecodedFrame,
    document: &content_reader_save::SaveDocument,
    report: &mut Report,
) -> io::Result<()> {
    report.limitation(
        "recording self-check only: the war-link observation records the second war link, the annex observation precedes annex on-actions and the provenance entries observe the operations that join and end wars, start peace conferences, release countries and change state owners. Text saves retain neither these calls, their causes nor the native actor/target instance words. Saved war and country state cannot certify action kind, sequence, exact hour, actor roles or complete capture; matched native observations and world/load, unwind and detach checks are required",
        "EventFeedHistory",
    );
    let selected = [TableId::EventFeedHistory];
    let mut check = Check::default();
    let mut state = replay_data::event_feed_rows::ScriptEventState::default();
    let mut windows = super::windows::Witness::default();
    let mut join = None;
    let mut blocks: Vec<_> = replay
        .index
        .iter()
        .filter(|block| block.branch == frame.branch && block.first_hour <= frame.hour)
        .collect();
    blocks.sort_by_key(|block| block.first_hour);
    for block in blocks {
        replay.visit(
            &[block],
            &selected,
            |_, hour_frame| {
            if hour_frame.hour > frame.hour {
                return Ok(false);
            }
            let decoded = Ok::<&replay_frame::frame::DecodedFrame, std::io::Error>(hour_frame)?;
            let rows = decoded.complete::<tables::EventFeedHistory>()?;
            let [row] = rows else {
                report.difference(
                    "EventFeedHistory.pack",
                    rows.len().to_string(),
                    "one hourly history row",
                );
                return Ok(true);
            };
            if let Err(reason) = check.observe(row, decoded.hour) {
                report.difference(
                    format!("EventFeedHistory hour {}", decoded.hour),
                    reason.to_string(),
                    "valid consecutive event accounting",
                );
            }
            state.observe(row)?;
            windows.observe(row);
            report_coverage(row, decoded.hour, frame.hour, report);
            report_world_change(row, decoded.hour, *join.get_or_insert(decoded.hour), report);
                Ok(true)
            },
            || Ok(()),
        )?;
    }
    super::script_events::compare(frame, document, &state, &windows, report)
}

fn report_coverage(row: &EventFeedHistoryRow, hour: i32, save_hour: i32, report: &mut Report) {
    for family in row.refused_script_families() {
        report.limitation(
            "unobserved native writers refuse this family's interval coverage; sampled values do not prove unchanged carry or between-sample lifecycle completeness",
            format!("EventFeedHistory hour {hour}: {family}"),
        );
    }
    if row.coverage == EventFeedCoverage::Complete {
        return;
    }
    let reason = row.failure.as_deref().map_or_else(
        || "partial native interval".to_owned(),
        |reason| String::from_utf8_lossy(reason).into_owned(),
    );
    let subject = format!("EventFeedHistory hour {hour}: {reason}");
    report.limitation(
        "native event interval coverage is incomplete; the save retains no event history and cannot certify the unobserved interval",
        subject.clone(),
    );
    if hour == save_hour {
        report.incomplete("EventFeedHistory interval", subject);
    }
}

const WORLD_CHANGE: [&[u8]; 5] = [
    b"Event feed world observation unavailable",
    b"Event feed unsampled prior-world events discarded",
    b"Event feed prior world awaits output acceptance",
    b"Event feed prior world has unsettled native ownership",
    b"native world observation has not reached an hourly boundary",
];

fn report_world_change(row: &EventFeedHistoryRow, hour: i32, join: i32, report: &mut Report) {
    if let Some(reason) = row.failure.as_deref()
        && hour > join
        && WORLD_CHANGE.contains(&reason)
    {
        report.difference(
            format!("EventFeedHistory hour {hour}"),
            String::from_utf8_lossy(reason).into_owned(),
            format!("a world change refuses only the hour {join} its branch joins at"),
        );
    }
}

#[derive(Default)]
struct Check {
    hour: Option<i32>,
    generation: Option<u64>,
    sequence: Option<u64>,
    counts: Option<EventFeedCounts>,
}

impl Check {
    fn observe(&mut self, row: &EventFeedHistoryRow, hour: i32) -> io::Result<()> {
        row.validate()?;
        if row.read_hour != hour
            || row
                .events
                .iter()
                .any(|event| self.sequence.is_some_and(|last| event.sequence <= last))
        {
            return Err(io::Error::other(
                "event date, supplying hour or sequence differs",
            ));
        }
        if self
            .generation
            .is_some_and(|generation| generation != row.generation)
        {
            return Err(io::Error::other(
                "native world generation changed within a recording branch",
            ));
        }
        if let (Some(previous), Some(next)) = (self.counts, row.counts)
            && (next.acquired < previous.acquired
                || next.settled < previous.settled
                || next.failed < previous.failed
                || next.rejected < previous.rejected)
        {
            return Err(io::Error::other("cumulative event counts decreased"));
        }
        let consecutive = self.hour.is_none_or(|old| old.checked_add(1) == Some(hour));
        self.hour = Some(hour);
        self.generation = Some(row.generation);
        self.sequence = row
            .events
            .last()
            .map(|event| event.sequence)
            .or(self.sequence);
        self.counts = row.counts;
        if !consecutive {
            return Err(io::Error::other("event history has an unobserved hour"));
        }
        Ok(())
    }
}
