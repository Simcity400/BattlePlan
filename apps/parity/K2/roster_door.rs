
pub mod parity {
    use super::*;
    pub struct Sampled {
        pub sampled: bool,
        pub hour: Option<i32>,
        pub texts: [Vec<Vec<u8>>; 3],
        pub rows: [Vec<(Vec<u8>, Vec<u8>, bool)>; 2],
        pub outcomes: [u32; 5],
    }
    pub fn roster(given: &Sampled) -> Roster {
        let text = |bytes: &Vec<u8>| Owned { bytes: bytes.clone(), len: bytes.len() };
        let texts = |rows: &Vec<Vec<u8>>| rows.iter().map(text).collect::<Vec<_>>();
        let entries = |rows: &Vec<(Vec<u8>, Vec<u8>, bool)>| rows.iter().map(|(name, descriptor, active)| { let mut row = cdlc_manager::Entry::<Owned, Owned>::default(); row.name = text(name); row.descriptor = text(descriptor); row.reported_active = *active; row }).collect::<Vec<_>>();
        let outcome = |at: usize, len: usize| match given.outcomes[at] { 0 => Outcome::Rows { len }, 1 => Outcome::Truncated { len, unread_rows: 3 }, _ => Outcome::Unavailable { reason: "bad pointer" } };
        let mut roster = Roster::with_counts(cdlc_manager::Counts::default());
        roster.sampled = given.sampled;
        roster.hour = given.hour;
        roster.ticks = 7;
        if given.sampled {
            roster.pass = Pass {
                observation: cdlc_manager::Observation { dlc_filter_strings: outcome(0, given.texts[0].len()), requested_mods: outcome(1, given.texts[1].len()), dlcs: outcome(2, given.rows[0].len()), mods: outcome(3, given.rows[1].len()) },
                mount_outcome: outcome(4, given.texts[2].len()),
                dlc_filter_strings: texts(&given.texts[0]), requested_mods: texts(&given.texts[1]), mounts: texts(&given.texts[2]), dlcs: entries(&given.rows[0]), mods: entries(&given.rows[1]),
            };
        }
        roster
    }
}
