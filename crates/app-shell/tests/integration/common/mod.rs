use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;

pub mod charts;
pub mod columns;
pub mod map;
pub mod navy;
pub mod recorder;
#[cfg(windows)]
pub mod recovery;
pub mod rich;
pub mod served;

pub fn see(details: &mut app_state::details::Details, ready: impl Fn(&app_state::details::Window) -> bool) {
    use app_state::Machine as _;
    let seen: Vec<_> = details.windows().iter().filter(|window| !window.seen && ready(window)).map(|window| window.id).collect();
    for id in seen {
        details.step(app_state::details::DetailsEvent::Seen { id, playing: false });
    }
}

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[used]
#[cfg_attr(windows, unsafe(link_section = ".CRT$XCU"))]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
static OWN_FOLDERS: extern "C" fn() = take_folders_of_the_tests;

extern "C" fn take_folders_of_the_tests() {
    let temp = std::env::temp_dir();
    let shared = std::path::absolute(&temp).unwrap_or(temp).join("battleplan-test-user");
    for name in ["BATTLEPLAN_AGENT_DIR", "BATTLEPLAN_CACHE", "BATTLEPLAN_FORM_CACHE", "BATTLEPLAN_TEST_SHADER_CACHE"] {
        // SAFETY: this runs before main, so no other thread of this program reads or writes the environment.
        unsafe { std::env::remove_var(name) };
    }
    for (name, folder) in platform::redirect(&shared, &shared) {
        // SAFETY: this runs before main, so no other thread of this program reads or writes the environment.
        unsafe { std::env::set_var(name, folder) };
    }
}

pub fn one_pixel_per_point() -> String {
    app_state::settings::interface_zoom(app_state::settings::DEFAULT_INTERFACE_SCALE).recip().to_string()
}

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

pub fn manifest_dir() -> PathBuf {
    std::env::var_os("CARGO_MANIFEST_DIR").map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")), PathBuf::from)
}

pub fn files_in(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    entries.flat_map(|path| if path.is_dir() { files_in(&path) } else { vec![path] }).collect()
}

pub fn save_folders(profile: &Path, game: &Path, user: &Path) {
    let folders = platform::Folders::under(profile, profile);
    let config = folders.config().expect("a profile config folder");
    std::fs::create_dir_all(&config).unwrap();
    let mut settings = app_state::settings::Settings::default();
    settings.folders.game = Some(game.to_owned());
    std::fs::write(config.join("settings.json"), serde_json::to_vec(&app_state::document::Stored(settings)).unwrap()).unwrap();
    let shared = replay_settings::shared_folders::SharedFolders { user: Some(user.to_owned()), ..Default::default() };
    std::fs::write(folders.data().unwrap().join(replay_settings::shared_folders::FILE), serde_json::to_vec(&shared).unwrap()).unwrap();
}

pub fn player_campaign(path: &Path, campaign: &[u8], date: &str, country: u32) -> i32 {
    use replay_data::rows::{LocalPlayerRow, Recorded, ReservedCountryNamingRow, TableId, TableRows};
    use replay_frame::frame::TableView;

    let first = dataset::definitions::game_start_hour(date).unwrap();
    let files = [
        ("common/defines/00_defines.lua", r#"NDefines = { NGame = { START_DATE = "1936.1.1.1" } }"#),
        ("localisation/english/zz_l_english.yml", if country == 801 {
            "\u{feff}l_english:\n ZZA:0 \"Alpha\"\n ZZB:0 \"Bravo\"\n ZZC:0 \"Charlie\"\n"
        } else {
            "\u{feff}l_english:\n ZZA:0 \"Zedland\"\n ZZB:0 \"Bexmark\"\n"
        }),
    ];
    dashboard_base::test_fixtures::fixture_loads_with_files(path, campaign, &[(first..first + 5, 0)], &files, &|hour, frame| {
        frame.tables[TableId::LocalPlayer.index()] = TableView::Complete(TableRows::LocalPlayer(vec![LocalPlayerRow { country, observer_country: 0 }])).into();
        if country == 801 {
            let boundary = ReservedCountryNamingRow { dynamic_tag_boundary: Recorded::Value(Some(8)), ..Default::default() };
            frame.tables[TableId::ReservedCountryNaming.index()] = TableView::Complete(TableRows::ReservedCountryNaming(vec![boundary])).into();
            let TableView::Complete(TableRows::CountryAppearance(rows)) = &*frame.tables[TableId::CountryAppearance.index()] else { unreachable!() };
            let mut rows = rows.clone();
            rows.iter_mut().find(|row| row.country == 801).unwrap().original_tag_reference = Recorded::Value(Some(if hour == first + 4 { 0 } else { 1 }));
            if hour == first + 3 {
                rows.iter_mut().find(|row| row.country == 701).unwrap().name_tag = b"ZZA".to_vec();
            }
            frame.tables[TableId::CountryAppearance.index()] = TableView::Complete(TableRows::CountryAppearance(rows)).into();
        }
        if country == 801 && hour >= first + 2 {
            let TableView::Complete(TableRows::Countries(rows)) = &*frame.tables[TableId::Countries.index()] else { unreachable!() };
            let mut rows = rows.clone();
            rows.iter_mut().find(|row| row.id == 701).unwrap().tag = if hour == first + 3 { b"ZZB" } else { b"ZZC" }.to_vec();
            frame.tables[TableId::Countries.index()] = TableView::Complete(TableRows::Countries(rows)).into();
        }
    });
    first
}

pub fn one_hour_owner_campaign(path: &Path, campaign: &[u8]) {
    use replay_data::rows::{LocalPlayerRow, ProvinceRow, StateRow, TableId, TableRows};
    use replay_frame::frame::TableView;

    dashboard_base::test_fixtures::fixture_loads_with(path, campaign, &[(0..3, 0)], &|hour, frame| {
        let owner = if hour == 1 { 701 } else { 0 };
        let state = StateRow { id: 1, owner, controller: 801, ..Default::default() };
        let province = ProvinceRow { id: 1, state: 1, owner, controller: 801, ..Default::default() };
        frame.tables[TableId::States.index()] = TableView::Complete(TableRows::States(vec![state])).into();
        frame.tables[TableId::Provinces.index()] = TableView::Complete(TableRows::Provinces(vec![province])).into();
        frame.tables[TableId::LocalPlayer.index()] = TableView::Complete(TableRows::LocalPlayer(vec![LocalPlayerRow { country: 701, observer_country: 0 }])).into();
    });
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
