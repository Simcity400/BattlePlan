use crate::windows::{Process, ProcessMemory};
use engine_native::cgame_state;
use replay_data::Hour;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Loaded {
    pub campaign: String,
    pub load: i64,
    pub hour: Hour,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GameSaved {
    pub campaign: String,
    pub hour: Hour,
}

#[derive(Debug, Default)]
pub(crate) struct SaveWatch {
    transferring: Option<Option<(String, i64)>>,
}

impl SaveWatch {
    pub(crate) fn transferring(&self) -> bool {
        self.transferring.is_some()
    }

    pub(crate) fn observe(&mut self, done: bool, loaded: Option<Loaded>) -> Option<GameSaved> {
        if !done {
            self.transferring.get_or_insert(loaded.map(|loaded| (loaded.campaign, loaded.load)));
            return None;
        }
        let began = self.transferring.take()??;
        let ended = loaded?;
        (began == (ended.campaign.clone(), ended.load)).then_some(GameSaved { campaign: ended.campaign, hour: ended.hour })
    }
}

pub(crate) struct SaveProbe<'a> {
    memory: ProcessMemory<'a>,
    base: usize,
    watch: SaveWatch,
}

impl<'a> SaveProbe<'a> {
    pub(crate) fn open(process: &'a Process) -> Result<Self, String> {
        let base = crate::game_sites::module_base(process, process.pid)?;
        crate::game_sites::locate(&process.path, base)?;
        let memory = ProcessMemory(&process.handle);
        cgame_state::state_transfer_done(&memory, base)?;
        Ok(Self { memory, base, watch: SaveWatch::default() })
    }

    fn loaded(&self) -> Option<Loaded> {
        let clock = engine_allocation::advisory(|| cgame_state::read_clock(&self.memory, self.base))?;
        let campaign = std::str::from_utf8(clock.campaign_id.as_bytes())
            .ok()
            .filter(|id| replay_data::identity::is_campaign_uuid(id.as_bytes()))?
            .to_owned();
        Some(Loaded { campaign, load: clock.play_session_started_at, hour: clock.hour })
    }

    pub(crate) fn poll(&mut self) -> Option<GameSaved> {
        let done = cgame_state::state_transfer_done(&self.memory, self.base).ok()?;
        if done == !self.watch.transferring() {
            return None;
        }
        let loaded = self.loaded();
        self.watch.observe(done, loaded)
    }
}
