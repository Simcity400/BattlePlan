use replay_data::rows::{AIR_MENU_CHANNELS, AirNavalPatrolHistoryRow};
use std::{collections::BTreeMap, sync::OnceLock};

pub type PatrolTotals = BTreeMap<(u32, u32), (i64, i64)>;
pub type ScenarioTotals = BTreeMap<u32, Result<[i64; 8], &'static str>>;
pub type ScenarioHistory = Result<ScenarioTotals, &'static str>;
type Progress = fn(&[u64], &[u64], &dyn Fn(u64) -> Option<i64>) -> Result<i64, u64>;

pub struct Readers {
    pub patrol_totals: fn(&[AirNavalPatrolHistoryRow]) -> Result<PatrolTotals, &'static str>,
    pub scenario_history: fn(&[AirNavalPatrolHistoryRow], u32) -> Result<ScenarioHistory, &'static str>,
    pub channel_total: fn(&[[i64; AIR_MENU_CHANNELS]], usize, bool, usize) -> i64,
    pub land_progress: Progress,
}

static READERS: OnceLock<Readers> = OnceLock::new();

pub fn install(readers: Readers) {
    READERS.get_or_init(|| readers);
}

pub fn readers() -> &'static Readers {
    READERS.get().expect("the application installs its combat readers at startup")
}

pub fn land_progress(
    attackers: &[u64],
    defenders: &[u64],
    organisation: impl Fn(u64) -> Option<i64>,
) -> Result<i64, u64> {
    (readers().land_progress)(attackers, defenders, &organisation)
}
