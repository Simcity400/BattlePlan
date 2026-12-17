use super::Report;
use recorder_oracle_support::support::eq;
use replay::campaign::recorded::Recorded as Recording;
use replay_data::{
    event_feed_rows::EventFeedSource,
    rows::{FeedEventRow, TableId, tables},
};
use replay_frame::frame::DecodedFrame;
use std::{collections::HashMap, io};

pub fn compare(replay: &Recording, frame: &DecodedFrame, report: &mut Report) -> io::Result<()> {
    report.limitation(
        "recording self-check only: a save keeps no event once it is answered, so the link from each chosen option to the firing of the same pending event instance is checked within the recording",
        "FeedEvents",
    );
    let mut links = Links::default();
    let mut blocks: Vec<_> = replay.index.iter().filter(|block| block.branch == frame.branch && block.first_hour <= frame.hour).collect();
    blocks.sort_by_key(|block| block.first_hour);
    for block in blocks {
        replay.visit(
            &[block],
            &[TableId::FeedEvents],
            |_, decoded| {
                if decoded.hour > frame.hour {
                    return Ok(false);
                }
                match decoded.complete::<tables::FeedEvents>() {
                    Ok(rows) => rows.iter().for_each(|row| links.observe(row, report)),
                    Err(why) => report.limitation("the feed was withheld at this hour, so its choices are not checked", format!("FeedEvents hour {}: {why}", decoded.hour)),
                }
                Ok(true)
            },
            || Ok(()),
        )?;
    }
    report.compared("FeedEvents choice links", links.checked);
    Ok(())
}

#[derive(Default)]
struct Links {
    fired: HashMap<(u64, u32, u32, u32), u64>,
    checked: usize,
}

impl Links {
    fn observe(&mut self, row: &FeedEventRow, report: &mut Report) {
        let (Some(kind), Some(id), Some(instance)) = (row.native_event_kind, row.native_event_id, row.instance) else { return };
        let pending = (row.generation, kind, id, instance);
        if row.kind == EventFeedSource::ScriptEvent as u8 || row.kind == EventFeedSource::NewsEvent as u8 {
            self.fired.insert(pending, row.sequence);
        } else if row.kind == EventFeedSource::EventOption as u8
            && let Some(&fired) = self.fired.get(&pending)
        {
            self.checked += 1;
            eq(report, &format!("FeedEvents option {} of pending event {instance} links its firing", row.sequence), row.opener, Some(fired));
        }
    }
}
