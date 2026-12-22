use content_reader_layers::content::facts::{Pack, PackSource};
use content_reader_layers::{ResolveOptions, content::ResolvedContent};
use playback_reader::Campaign;
use replay_data::{BranchId, Hour};
use replay_recording::branches::Gap;
use std::{io, sync::Arc};

pub struct OnReader {
    recorded: Arc<dyn Campaign>,
    choices: recording::Choices,
    lines: Vec<(BranchId, recording::Line)>,
    main: BranchId,
    facts: std::sync::OnceLock<Result<Arc<Pack>, String>>,
    scene: std::sync::Mutex<Option<Box<dyn std::any::Any + Send>>>,
}

struct SliceFacts(recording::FactSlice);

impl PackSource for SliceFacts {
    fn read_at(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        self.0.read_at(offset, out)
    }

    fn release(&self) {
        self.0.release();
    }

    fn recording(&self) -> Option<&std::path::Path> {
        self.0.recording()
    }
}

pub const NO_FACTS: &str = "this recording carries no game facts, so its map cannot be drawn";
pub const UNRECORDED: &str = "hour was not recorded";

impl OnReader {
    pub fn from_campaign(recorded: Arc<dyn Campaign>, branch: Option<BranchId>) -> io::Result<Arc<Self>> {
        Self::select(recorded, recording::Choices::default(), branch)
            .map(Arc::new)
            .map_err(|why| io::Error::new(io::ErrorKind::InvalidData, why))
    }

    pub fn new(recorded: Arc<impl Campaign + 'static>, choices: recording::Choices, main: BranchId) -> Result<Self, String> {
        Self::select(recorded, choices, Some(main))
    }

    fn select(recorded: Arc<dyn Campaign>, choices: recording::Choices, main: Option<BranchId>) -> Result<Self, String> {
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
        Ok(Self { recorded, choices, lines, main, facts: std::sync::OnceLock::new(), scene: std::sync::Mutex::default() })
    }

    pub fn scene(&self) -> &std::sync::Mutex<Option<Box<dyn std::any::Any + Send>>> {
        &self.scene
    }

    pub fn recorded(&self) -> &Arc<dyn Campaign> {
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


    pub fn facts(&self) -> Result<Arc<Pack>, String> {
        self.facts
            .get_or_init(|| {
                let (_, slice) = self
                    .recorded
                    .reader()
                    .facts()
                    .slice(playback_reader::SESSION_FACTS)
                    .ok_or(NO_FACTS)?;
                let key = slice.identity_key();
                let length = slice.len();
                let pack = Pack::open_shared(key, Arc::new(SliceFacts(slice)), 0, length)
                    .map_err(|error| format!("the recording's game facts cannot be read: {error}"))?;
                if let Some(why) = pack.binding_differs(self.recorded.identity()) {
                    return Err(why);
                }
                Ok(pack)
            })
            .clone()
    }

    pub fn content(&self, options: &ResolveOptions) -> io::Result<ResolvedContent> {
        content_reader_layers::playback(self.recorded.identity(), self.facts(), options)
    }

    pub fn content_shared(&self, options: &ResolveOptions) -> io::Result<Arc<ResolvedContent>> {
        content_reader_layers::playback_shared(self.recorded.identity(), self.facts(), options)
    }
}
