use std::path::Path;

pub const TITLE: &str = "BattlePlan Recorder";
pub const REFRESH: std::time::Duration = std::time::Duration::from_millis(500);

pub struct Status<'a> {
    pub running: bool,
    pub stopping: bool,
    pub recoverable: bool,
    pub phase: Option<&'a str>,
    pub date: Option<String>,
    pub missed_hours: u64,
    pub problem: Option<&'a str>,
    pub folder: &'a Path,
    pub coverage: &'a str,
}

pub trait Controller {
    fn status(&mut self) -> Status<'_>;
    fn launch(&mut self, resume: bool);
    fn recover(&mut self);
    fn stop(&mut self);
}
