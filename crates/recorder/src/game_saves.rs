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

#[cfg(test)]
mod tests {
    use super::*;

    const SPAIN: &str = "00000000-0000-4000-8000-000000000001";
    const OTHER: &str = "00000000-0000-4000-8000-000000000002";

    fn at(campaign: &str, load: i64, hour: Hour) -> Option<Loaded> {
        Some(Loaded { campaign: campaign.into(), load, hour })
    }

    #[test]
    fn a_save_is_a_finished_state_transfer_that_kept_the_loaded_campaign() {
        let mut watch = SaveWatch::default();
        assert_eq!(watch.observe(true, at(SPAIN, 7, 100)), None, "nothing is saved while the flag stays set");
        assert_eq!(watch.observe(false, at(SPAIN, 7, 100)), None, "a save in progress is not yet a save");
        assert_eq!(watch.observe(false, at(SPAIN, 7, 100)), None);
        assert_eq!(watch.observe(true, at(SPAIN, 7, 100)), Some(GameSaved { campaign: SPAIN.into(), hour: 100 }));
        assert_eq!(watch.observe(true, at(SPAIN, 7, 101)), None, "each save is reported once");
    }

    #[test]
    fn a_load_or_a_transfer_the_campaign_could_not_be_read_across_is_never_a_save() {
        let mut watch = SaveWatch::default();
        watch.observe(false, at(SPAIN, 7, 100));
        assert_eq!(watch.observe(true, at(SPAIN, 8, 2000)), None, "loading the same campaign again changes its load signal");
        watch.observe(false, at(SPAIN, 8, 2000));
        assert_eq!(watch.observe(true, at(OTHER, 9, 50)), None, "loading another campaign");
        watch.observe(false, None);
        assert_eq!(watch.observe(true, at(SPAIN, 9, 50)), None, "the game had no readable campaign when the transfer began, as at the menu");
        watch.observe(false, at(SPAIN, 9, 50));
        assert_eq!(watch.observe(true, None), None, "nor when it ended");
    }
}
