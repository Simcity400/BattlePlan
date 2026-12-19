use std::{fs::{self, File}, io, path::Path};

pub const COVERAGE: &str = "Native Linux preview. Orders, eAPM and peace settlements require Linux performance events. Production output and some combat events can be unavailable. If the game advances during capture, the recorder reports missed hours.";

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
