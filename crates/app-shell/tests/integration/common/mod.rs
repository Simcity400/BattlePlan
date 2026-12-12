use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn recording_readers() -> MutexGuard<'static, ()> {
    static READERS: Mutex<()> = Mutex::new(());
    app_shell::install();
    READERS.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn battleplan() -> String {
    std::env::var_os("NEXTEST_BIN_EXE_battleplan")
        .or_else(|| std::env::var_os("CARGO_BIN_EXE_battleplan"))
        .map_or_else(|| env!("CARGO_BIN_EXE_battleplan").to_owned(), |path| path.to_string_lossy().into_owned())
}

pub fn cached_fixture_recording(path: &Path, campaign: &[u8], hours: i32) {
    let Some(exe) = std::env::current_exe().ok().and_then(|p| std::fs::metadata(p).ok()) else {
        dashboard_base::test_fixtures::fixture_recording(path, campaign, hours);
        return;
    };
    let Ok(mtime) = exe.modified().and_then(|t| t.duration_since(UNIX_EPOCH).map_err(std::io::Error::other)) else {
        dashboard_base::test_fixtures::fixture_recording(path, campaign, hours);
        return;
    };
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"battleplan-test-fixtures-v1");
    hasher.update(&exe.len().to_le_bytes());
    hasher.update(&mtime.as_nanos().to_le_bytes());
    hasher.update(&hours.to_le_bytes());
    hasher.update(&(campaign.len() as u64).to_le_bytes());
    hasher.update(campaign);
    let key = hasher.finalize().to_hex();

    let cache_dir = std::env::temp_dir().join("battleplan-test-fixtures-v1");
    let cached = cache_dir.join(format!("{key}.battleplan"));
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if cached.is_file() && std::fs::copy(&cached, path).is_ok() {
        return;
    }
    let _ = std::fs::create_dir_all(&cache_dir);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = cache_dir.join(format!("{key}.{}.{seq}.tmp", std::process::id()));
    dashboard_base::test_fixtures::fixture_recording(&tmp, campaign, hours);
    if std::fs::rename(&tmp, &cached).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    if !cached.is_file() || std::fs::copy(&cached, path).is_err() {
        dashboard_base::test_fixtures::fixture_recording(path, campaign, hours);
    }
}
