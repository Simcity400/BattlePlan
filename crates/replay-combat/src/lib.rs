pub mod air;
mod land;

pub fn install() {
    combat_readers::install(combat_readers::Readers {
        patrol_totals: air::patrol_totals,
        scenario_history: air::scenario_history,
        channel_total: air::channel_total,
        land_progress: land::land_progress,
    });
}
