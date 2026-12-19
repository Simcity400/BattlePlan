use std::{fs::{self, File}, io, path::Path};

pub const COVERAGE: &str = "Native Linux preview. Orders, eAPM and peace settlements require Linux performance events. Event history, power changes and equipment losses can be partial. The recorder reports missed hours and unavailable production or combat data.";

pub const STATUS: &str = ".native-recorder.json";
pub const LOCK: &str = ".native-recorder.lock";

pub fn clean_session(session: &Path) {
    if !crate::replay_io::written_campaigns(session).is_ok_and(|pending| pending.is_empty()) {
        return;
    }
    if let Err(error) = remove_session_files(session)
        && error.kind() != io::ErrorKind::DirectoryNotEmpty
    {
        eprintln!("Cannot clean up native recording session {}: {error}", session.display());
    }
}

fn remove_session_files(session: &Path) -> io::Result<()> {
    for entry in fs::read_dir(session)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == crate::refresh::DIRECTORY || replay_data::identity::is_campaign_uuid(name.as_encoded_bytes()) {
            fs::remove_dir(entry.path())?;
        }
    }
    for name in [replay::campaign::SESSION_FACTS_FILE, "progress.json", "stop", "discard", "native"] {
        if let Err(error) = fs::remove_file(session.join(name))
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
    }
    fs::remove_dir(session)
}

pub fn lock(target: &Path) -> io::Result<File> {
    fs::create_dir_all(target)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .read(true)
        .open(target.join(LOCK))?;
    if let Err(error) = file.try_lock() {
        if !matches!(error, fs::TryLockError::WouldBlock) {
            return Err(error.into());
        }
        file.try_lock_shared()?;
        file.unlock()?;
        std::thread::sleep(std::time::Duration::from_millis(10));
        file.try_lock()?;
    }
    Ok(file)
}
