use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::SystemTime;

use crate::pool::off_frame;

pub const ANOTHER_REVISION: &str = "The file there now holds another revision of this campaign, so BattlePlan does not read it in place of the one that is open:";
pub const NOWHERE: &str = "The file this campaign was opened from now holds another revision, and no file in the library holds the open one, so BattlePlan keeps showing what it read and follows no other file. It looked at:";

type Stamp = (u64, Option<SystemTime>, Option<SystemTime>);

fn stamp(path: &Path) -> io::Result<Stamp> {
    let meta = std::fs::metadata(path)?;
    Ok((meta.len(), meta.modified().ok(), meta.created().ok()))
}

pub fn at(path: &Path) -> io::Result<String> {
    off_frame();
    static SEEN: OnceLock<Mutex<HashMap<PathBuf, (Stamp, String)>>> = OnceLock::new();
    let seen = SEEN.get_or_init(Mutex::default);
    let before = stamp(path)?;
    if let Some((held, revision)) = seen.lock().unwrap_or_else(PoisonError::into_inner).get(path)
        && *held == before
    {
        return Ok(revision.clone());
    }
    let identity = if crate::native::is_native(path) { crate::native::saved_identity(path)? } else { dataset::recording_identity(path)? };
    let revision = blake3::hash(&identity).to_hex().to_string();
    if stamp(path)? == before {
        seen.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_owned(), (before, revision.clone()));
    }
    Ok(revision)
}

pub fn follow(path: &Path, revision: &str) -> Result<(), String> {
    match at(path) {
        Ok(found) if found == revision => Ok(()),
        Ok(_) => Err(format!("{ANOTHER_REVISION} {}", path.display())),
        Err(error) => Err(format!("Couldn’t read the recording {}: {error}", path.display())),
    }
}

pub fn first(paths: &[PathBuf], revision: &str, at: impl Fn(&Path) -> io::Result<String>) -> Result<PathBuf, String> {
    paths.iter().find(|path| at(path).is_ok_and(|found| found == revision)).cloned().ok_or_else(|| format!("{NOWHERE} {}", paths.iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join(", ")))
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::{Path, PathBuf};

    #[test]
    fn relocation_follows_the_first_candidate_holding_the_revision_after_older_backups() {
        let held = |path: &Path| match path.to_str() {
            Some("one.battleplan") => Ok("restored".to_owned()),
            Some("archive/a-backup.battleplan") => Ok("older".to_owned()),
            Some("moved/one.battleplan") => Ok("open".to_owned()),
            _ => Err(io::Error::from(io::ErrorKind::NotFound)),
        };
        let paths = ["gone.battleplan", "one.battleplan", "archive/a-backup.battleplan", "moved/one.battleplan"].map(PathBuf::from);
        assert_eq!(super::first(&paths, "open", held), Ok(PathBuf::from("moved/one.battleplan")));
        let refused = super::first(&paths[..3], "open", held).unwrap_err();
        assert!(refused.starts_with(super::NOWHERE) && refused.contains("archive/a-backup.battleplan"), "{refused}");
    }
}
