pub const WRONG_FILE_TYPE: &str = "This file isn’t a BattlePlan recording.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenFailure {
    WrongFile,
    NewerFormat,
    Unreadable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedWith {
    pub game_version: String,
    pub format: Option<u32>,
    pub recorder: Option<String>,
    pub mods: Vec<String>,
    pub dlc: Vec<String>,
    pub histories: usize,
}
