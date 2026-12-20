use std::path::{Path, PathBuf};

pub use engine_availability as availability;
pub mod build;
pub mod executable_tables;
pub mod fixed_tokens;
pub mod modifier_keys;

pub use engine_reference_values::native_values;

pub const WINDOWS_EXECUTABLE: &str = "hoi4.exe";
pub const NATIVE_EXECUTABLE: &str = "hoi4";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameExecutable {
    Windows(PathBuf),
    Native(PathBuf),
}

impl GameExecutable {
    pub fn find(game_dir: &Path) -> Option<Self> {
        let windows = game_dir.join(WINDOWS_EXECUTABLE);
        if windows.is_file() {
            return Some(Self::Windows(windows));
        }
        let native = game_dir.join(NATIVE_EXECUTABLE);
        (!cfg!(windows) && native.is_file()).then_some(Self::Native(native))
    }

    pub fn into_path(self) -> PathBuf {
        match self {
            Self::Windows(path) | Self::Native(path) => path,
        }
    }
}
