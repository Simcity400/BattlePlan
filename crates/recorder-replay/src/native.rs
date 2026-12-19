use std::{fs::{self, File}, io, path::Path};

pub const COVERAGE: &str = "Native Linux preview. Orders, eAPM and peace settlements require Linux performance events. Event history, power changes and equipment losses can be partial. The recorder reports missed hours and unavailable production or combat data.";

pub const STATUS: &str = ".native-recorder.json";
pub const LOCK: &str = ".native-recorder.lock";

pub fn lock(target: &Path) -> io::Result<File> {
    fs::create_dir_all(target)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .read(true)
        .open(target.join(LOCK))?;
    file.try_lock()?;
    Ok(file)
}
