use content_reader_layers::content::facts::{Pack, PackSource};
use content_reader_layers::{ResolveOptions, content::ResolvedContent};
use replay::campaign::{Replay, recorded::Recorded};
use replay_data::{BranchId, Hour, identity::{Identity, SessionStart}, scope::CaptureMode};
use replay_frame::branches::Gap;
use std::{borrow::Cow, io, sync::Arc};

pub struct OnReader {
    recorded: Arc<Recorded>,
    choices: recording::Choices,
    lines: Vec<(BranchId, recording::Line)>,
    main: BranchId,
}

struct ReaderFacts(Arc<Recorded>);

impl PackSource for ReaderFacts {
    fn read_at(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        let pack = self.0.facts().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, NO_FACTS))?;
        let start = usize::try_from(offset).map_err(|_| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        let held = start.checked_add(out.len()).and_then(|end| pack.get(start..end)).ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        out.copy_from_slice(held);
        Ok(())
    }
}

pub const NO_FACTS: &str = "this recording carries no game facts, so its map cannot be drawn";
pub const UNRECORDED: &str = "hour was not recorded";

impl OnReader {
    pub fn open(path: &std::path::Path, branch: Option<BranchId>) -> io::Result<Arc<Self>> {
        let recorded = Arc::new(Recorded::open_path(path)?);
        Self::select(recorded, recording::Choices::default(), branch)
            .map(Arc::new)
            .map_err(|why| io::Error::new(io::ErrorKind::InvalidData, why))
    }

    pub fn new(recorded: Arc<Recorded>, choices: recording::Choices, main: BranchId) -> Result<Self, String> {
        Self::select(recorded, choices, Some(main))
    }

    fn select(recorded: Arc<Recorded>, choices: recording::Choices, main: Option<BranchId>) -> Result<Self, String> {
        let reader = recorded.reader();
        let mut lines = Vec::new();
        for branch in &reader.branches().tips(&choices) {
            let line = reader.line(branch.id, &choices).map_err(|refused| format!("the recording's history {} cannot be read: {refused}", branch.id))?;
            if !line.stretches.is_empty() {
                lines.push((branch.id, line));
            }
        }
        let main = match main {
            Some(main) => main,
            None => {
                let latest = reader.branches().runs.iter().filter(|run| run.first <= run.last).map(|run| run.id).max();
                lines.iter().find(|(_, line)| line.stretches.iter().any(|stretch| Some(stretch.run) == latest))
                    .or(lines.first()).map(|(id, _)| *id).ok_or("The recording holds no recorded history")?
            }
        };
        if !lines.iter().any(|(id, _)| *id == main) {
            return Err(format!("branch {main} is not one of this recording's histories"));
        }
        Ok(Self { recorded, choices, lines, main })
    }

    pub fn recorded(&self) -> &Arc<Recorded> {
        &self.recorded
    }

    pub fn reader(&self) -> &recording::Reader {
        self.recorded.reader()
    }

    pub fn choices(&self) -> &recording::Choices {
        &self.choices
    }

    pub fn main(&self) -> BranchId {
        self.main
    }

    pub fn holds(&self, branch: BranchId) -> bool {
        self.lines.iter().any(|(id, _)| *id == branch)
    }

    pub fn line(&self, branch: BranchId) -> Option<&recording::Line> {
        self.lines.iter().find(|(id, _)| *id == branch).map(|(_, line)| line)
    }

    pub fn range(&self, branch: BranchId) -> Option<(Hour, Hour)> {
        let stretches = &self.line(branch)?.stretches;
        Some((stretches.first()?.first, stretches.last()?.last))
    }

    pub fn gaps(&self) -> Vec<Gap> {
        self.lines
            .iter()
            .flat_map(|(branch, line)| {
                line.stretches.windows(2).filter(|pair| pair[1].first > pair[0].last + 1).map(|pair| Gap { branch: *branch, first_hour: pair[0].last + 1, last_hour: pair[1].first - 1, reason: UNRECORDED.into() })
            })
            .collect()
    }

    pub fn records(&self, branch: BranchId, hour: Hour) -> bool {
        self.line(branch).is_some_and(|line| line.stretches.iter().any(|stretch| stretch.first <= hour && hour <= stretch.last))
    }

    pub fn first_hour_of_stretch(&self, branch: BranchId, hour: Hour) -> Option<Hour> {
        self.line(branch)?.stretches.iter().rev().find(|stretch| stretch.first <= hour).map(|stretch| stretch.first)
    }

    pub fn facts(&self) -> Result<Arc<Pack>, String> {
        let length = self.recorded.facts().ok_or(NO_FACTS)?.len() as u64;
        let pack = Pack::open(Arc::new(ReaderFacts(Arc::clone(&self.recorded))), 0, length).map_err(|error| format!("the recording's game facts cannot be read: {error}"))?;
        if let Some(why) = pack.binding_differs(&self.recorded.identity) {
            return Err(why);
        }
        Ok(Arc::new(pack))
    }

    pub fn content(&self, options: &ResolveOptions) -> io::Result<ResolvedContent> {
        content_reader_layers::playback(&self.recorded.identity, self.facts(), options)
    }

    pub fn content_shared(&self, options: &ResolveOptions) -> io::Result<Arc<ResolvedContent>> {
        content_reader_layers::playback_shared(&self.recorded.identity, self.facts(), options)
    }
}

#[derive(Clone)]
pub enum Held {
    Replay(Arc<Replay>),
    Reader(Arc<OnReader>),
}

impl Held {
    pub fn replay(&self) -> Option<&Arc<Replay>> {
        match self {
            Self::Replay(replay) => Some(replay),
            Self::Reader(_) => None,
        }
    }

    pub fn reading(&self) -> Option<&Arc<OnReader>> {
        match self {
            Self::Replay(_) => None,
            Self::Reader(on) => Some(on),
        }
    }

    pub fn identity(&self) -> &Identity {
        match self {
            Self::Replay(replay) => &replay.identity,
            Self::Reader(on) => &on.recorded.identity,
        }
    }

    pub fn sessions(&self) -> &[SessionStart] {
        match self {
            Self::Replay(replay) => &replay.sessions,
            Self::Reader(on) => &on.recorded.sessions,
        }
    }

    pub fn capture_mode(&self) -> CaptureMode {
        match self {
            Self::Replay(replay) => replay.capture_mode,
            Self::Reader(on) => on.recorded.capture_mode,
        }
    }

    pub fn campaign_id(&self) -> &[u8] {
        match self {
            Self::Replay(replay) => &replay.campaign_id,
            Self::Reader(on) => &on.recorded.campaign_id,
        }
    }

    pub fn partial(&self) -> Option<&replay_recording::control::ControlRecord> {
        match self {
            Self::Replay(replay) => replay.partial(),
            Self::Reader(on) => on.recorded.partial(),
        }
    }

    pub fn gaps(&self) -> Cow<'_, [Gap]> {
        match self {
            Self::Replay(replay) => Cow::Borrowed(&replay.gaps),
            Self::Reader(on) => Cow::Owned(on.gaps()),
        }
    }

    pub fn gap_reason(&self, branch: BranchId, hour: Hour) -> Option<String> {
        match self {
            Self::Replay(replay) => replay.block_at(branch, hour).is_none().then(|| crate::map_source::gap_reason(replay, branch, hour)),
            Self::Reader(on) => (!on.records(branch, hour)).then(|| UNRECORDED.to_owned()),
        }
    }

    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Replay(a), Self::Replay(b)) => Arc::ptr_eq(a, b),
            (Self::Reader(a), Self::Reader(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{map_source::Current, playback::Playback};

    struct Folder(std::path::PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_playback_over_the_reader_shows_every_map_table_as_the_older_format_of_the_same_campaign_at_any_hour() {
        let folder = Folder(std::env::temp_dir().join(format!("bp-on-reader-{}", std::process::id())));
        std::fs::create_dir_all(&folder.0).unwrap();
        let (old, new) = (folder.0.join("old.battleplan"), folder.0.join("new.battleplan"));
        let hours = 48;
        dashboard_base::test_fixtures::bakeable_recording(&old, dashboard_core::test_fixtures::CAMPAIGN, hours);
        dashboard_base::test_fixtures::bakeable_native_recording(&new, dashboard_core::test_fixtures::CAMPAIGN, hours);
        let replay = Arc::new(Replay::open_path(&old).unwrap());
        let recorded = Arc::new(Recorded::open_path(&new).unwrap());
        let [branch] = recorded.reader().branches().branches.iter().map(|branch| branch.id).collect::<Vec<_>>()[..] else { panic!("the campaign is one history") };
        let on = Arc::new(OnReader::new(Arc::clone(&recorded), recording::Choices::default(), branch).unwrap());
        assert!(OnReader::new(Arc::clone(&recorded), recording::Choices::default(), branch + 1000).is_err(), "a main history the reader does not hold is refused");
        let mut today = Playback::shared(Arc::clone(&replay)).unwrap();
        let mut ours = Playback::reading(Arc::clone(&on)).unwrap();
        let spool = today.branch();
        let (first, last) = today.range(spool).unwrap();
        assert_eq!(ours.branch(), branch, "the reader's history is the reader's own id");
        assert_eq!(ours.range(branch), Some((first, last)), "the reader's history covers the same hours as the older format's");
        assert_eq!(ours.recording().capture_mode(), replay.capture_mode);
        assert_eq!(ours.recording().identity().game_version, replay.identity.game_version);
        assert!(ours.replay().is_none() && ours.air_roster_source().is_none(), "no second copy of the recording is made");
        assert!(ours.frames().is_some(), "the playback hands its windows the one reader");
        let tables = dashboard_base::map_tables::selected_tables();
        let mut visits: Vec<Hour> = (first..=last).collect();
        visits.extend((first..=last).rev().step_by(5));
        let mut seed = 7_u64;
        for _ in 0..30 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            visits.push(first + Hour::try_from((seed >> 33) % u64::try_from(last - first + 1).unwrap()).unwrap());
        }
        let mut complete = 0;
        for &hour in &visits {
            today.seek(spool, hour).unwrap();
            ours.seek(branch, hour).unwrap();
            let (Current::Frame(expected), Current::Frame(frame)) = (today.current(), ours.current()) else {
                panic!("hour {hour}: the older format reads {:?}, the reader {:?}", today.current(), ours.current())
            };
            assert_eq!((ours.branch(), ours.hour(), frame.hour), (branch, hour, hour));
            for &table in tables {
                let (theirs, mine) = (&*expected.tables[table.index()], &*frame.tables[table.index()]);
                assert_eq!(mine, theirs, "{table:?} at hour {hour}");
                complete += usize::from(matches!(mine, replay_frame::frame::TableView::Complete(_)));
            }
        }
        assert!(complete > visits.len(), "the comparison holds tables with rows: {complete} over {} hours", visits.len());
        ours.seek(branch, last + 5).unwrap();
        assert!(matches!(ours.current(), Current::Gap { hour, .. } if *hour == last + 5), "an hour past the history is a gap: {:?}", ours.current());
        assert!(ours.seek(branch + 1000, first).is_err(), "a history the reader does not name is refused");
        let (pack, theirs) = (on.facts().unwrap(), dashboard_base::facts::recorded(&replay).unwrap());
        assert_eq!(pack.tables().is_ok(), theirs.tables().is_ok(), "the facts pack read in place opens as the older format's does");
    }
}
