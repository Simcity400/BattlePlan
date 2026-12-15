use std::path::{Path, PathBuf};

use content_reader_layers::GameExecutable;
use serde::Deserialize;

const GAME_DIR_NAME: &str = "Hearts of Iron IV";
const PARADOX_DIR_NAME: &str = "Paradox Interactive";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Detected {
    pub game: Option<PathBuf>,
    pub user: Option<PathBuf>,
}

impl Detected {
    pub fn is_empty(&self) -> bool {
        self.game.is_none() && self.user.is_none()
    }
}

#[derive(Deserialize)]
struct LegacyContent {
    #[serde(default)]
    game_dir: Option<PathBuf>,
    #[serde(default)]
    user_dir: Option<PathBuf>,
}

pub fn game_installed(path: &Path) -> bool {
    path.is_absolute() && GameExecutable::find(path).is_some()
}

fn valid_game(path: PathBuf) -> Option<PathBuf> {
    game_installed(&path).then_some(path)
}

fn valid_user(path: PathBuf) -> Option<PathBuf> {
    (path.is_absolute() && path.is_dir()).then_some(path)
}

pub fn from_content_json(config_dir: &Path) -> Detected {
    let Ok(bytes) = std::fs::read(config_dir.join("content.json")) else {
        return Detected::default();
    };
    let Ok(legacy) = serde_json::from_slice::<LegacyContent>(&bytes) else {
        return Detected::default();
    };
    Detected {
        game: legacy.game_dir.and_then(valid_game),
        user: legacy.user_dir.and_then(valid_user),
    }
}

pub fn parse_vdf_paths(text: &str) -> Vec<PathBuf> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                let mut value = String::new();
                while let Some(inner) = chars.next() {
                    if inner == '\\' {
                        if let Some(escaped) = chars.next() {
                            match escaped {
                                '\\' => value.push('\\'),
                                '"' => value.push('"'),
                                'n' => value.push('\n'),
                                't' => value.push('\t'),
                                other => {
                                    value.push('\\');
                                    value.push(other);
                                }
                            }
                        }
                    } else if inner == '"' {
                        break;
                    } else {
                        value.push(inner);
                    }
                }
                tokens.push(Some(value));
            }
            '{' | '}' => tokens.push(None),
            '/' if chars.peek() == Some(&'/') => {
                for skipped in chars.by_ref() {
                    if skipped == '\n' {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    let mut index = 0;
    while index + 1 < tokens.len() {
        if let (Some(key), Some(value)) = (&tokens[index], &tokens[index + 1])
            && key.eq_ignore_ascii_case("path")
            && !value.is_empty()
        {
            out.push(PathBuf::from(value));
            index += 2;
            continue;
        }
        index += 1;
    }
    out
}

fn steam_libraries(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut libraries = Vec::new();
    for root in roots {
        libraries.push(root.clone());
        if let Ok(text) = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) {
            libraries.extend(parse_vdf_paths(&text));
        }
    }
    libraries
}

pub fn game_in_steam_roots(roots: &[PathBuf]) -> Option<PathBuf> {
    steam_libraries(roots)
        .into_iter()
        .map(|library| library.join("steamapps").join("common").join(GAME_DIR_NAME))
        .find_map(valid_game)
}

pub fn detect_folders(config_dir: Option<&Path>) -> Detected {
    let mut out = config_dir.map(from_content_json).unwrap_or_default();
    if out.game.is_none() {
        out.game = detect_game();
    }
    #[cfg(target_os = "linux")]
    if out.user.is_none()
        && let Some(data) = out.game.as_deref().and_then(proton_data)
    {
        out.user = valid_user(data.join("pfx/drive_c/users/steamuser/Documents").join(PARADOX_DIR_NAME).join(GAME_DIR_NAME));
        return out;
    }
    if out.user.is_none() {
        out.user = detect_user();
    }
    out
}

#[cfg(target_os = "linux")]
pub fn proton_data(game: &Path) -> Option<PathBuf> {
    let common = game.parent()?;
    let apps = common.parent()?;
    if !common.ends_with("common") || !apps.ends_with("steamapps") || !matches!(GameExecutable::find(game), Some(GameExecutable::Windows(_))) {
        return None;
    }
    Some(apps.join("compatdata/394360"))
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(text).encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn read_reg_string(hive: windows_sys::Win32::System::Registry::HKEY, subkey: &str, name: &str, expand: bool) -> Option<String> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
    use windows_sys::Win32::System::Registry::{RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW};

    let subkey = wide(subkey);
    let name = wide(name);
    let mut buffer = vec![0_u16; 32768];
    let mut bytes = (buffer.len() * 2) as u32;
    let flags = if expand { RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND } else { RRF_RT_REG_SZ };
    // SAFETY: subkey and name are NUL-terminated UTF-16 buffers, buffer holds 32768 u16 values (bytes = buffer.len() * 2), and pdwtype is null as permitted by RegGetValueW.
    let status = unsafe { RegGetValueW(hive, subkey.as_ptr(), name.as_ptr(), flags, std::ptr::null_mut(), buffer.as_mut_ptr().cast(), &raw mut bytes) };
    if status != 0 {
        return None;
    }
    if expand {
        let mut expanded = vec![0_u16; 32768];
        // SAFETY: buffer is NUL-terminated by RegGetValueW and expanded has length expanded.len() as u32.
        let len = unsafe { ExpandEnvironmentStringsW(buffer.as_ptr(), expanded.as_mut_ptr(), expanded.len() as u32) };
        if len > 0 && (len as usize) <= expanded.len() {
            return OsString::from_wide(&expanded[..len as usize - 1]).into_string().ok();
        }
        return None;
    }
    let len = buffer.iter().position(|&ch| ch == 0).unwrap_or(buffer.len());
    OsString::from_wide(&buffer[..len]).into_string().ok()
}

#[cfg(windows)]
fn detect_game() -> Option<PathBuf> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    for key in [
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 394360",
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 394360",
    ] {
        if let Some(found) = read_reg_string(HKEY_LOCAL_MACHINE, key, "InstallLocation", false).map(PathBuf::from).and_then(valid_game) {
            return Some(found);
        }
    }
    let mut roots = Vec::new();
    for (hive, key, value) in [
        (HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Valve\Steam", "InstallPath"),
    ] {
        if let Some(path) = read_reg_string(hive, key, value, false).map(PathBuf::from) {
            roots.push(path);
        }
    }
    for variable in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(base) = std::env::var_os(variable) {
            roots.push(PathBuf::from(base).join("Steam"));
        }
    }
    game_in_steam_roots(&roots)
}

#[cfg(windows)]
fn detect_user() -> Option<PathBuf> {
    use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;

    if let Some(docs) = read_reg_string(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders", "Personal", true)
        && let Some(found) = valid_user(PathBuf::from(docs).join(PARADOX_DIR_NAME).join(GAME_DIR_NAME))
    {
        return Some(found);
    }
    for variable in ["OneDrive", "USERPROFILE"] {
        if let Some(base) = std::env::var_os(variable)
            && let Some(found) = valid_user(PathBuf::from(base).join("Documents").join(PARADOX_DIR_NAME).join(GAME_DIR_NAME))
        {
            return Some(found);
        }
    }
    None
}

#[cfg(not(windows))]
fn detect_game() -> Option<PathBuf> {
    game_in_steam_roots(&steam_roots())
}

#[cfg(not(windows))]
fn steam_roots() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    let mut roots = vec![
        home.join(".local").join("share").join("Steam"),
        home.join(".steam").join("steam"),
        home.join(".var").join("app").join("com.valvesoftware.Steam").join(".local").join("share").join("Steam"),
    ];
    if let Some(data) = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()) {
        roots.insert(0, data.join("Steam"));
    }
    roots
}

#[cfg(target_os = "linux")]
pub fn steam_tool(steam: &Path, tool: &Path) -> Option<PathBuf> {
    let steam = steam.canonicalize().ok()?;
    if !steam_roots().iter().any(|root| root.canonicalize().ok().as_ref() == Some(&steam)) {
        return None;
    }
    let program = tool.join("proton").canonicalize().ok()?;
    let parent = program.parent()?.parent()?;
    let installed = steam_libraries(std::slice::from_ref(&steam)).into_iter()
        .map(|library| library.join("steamapps/common"))
        .chain([steam.join("compatibilitytools.d")])
        .any(|root| root.canonicalize().as_deref().ok() == Some(parent));
    (installed && program.ends_with("proton") && program.is_file()).then_some(program)
}

#[cfg(not(windows))]
fn detect_user() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from)
        && let Some(found) = valid_user(xdg.join(PARADOX_DIR_NAME).join(GAME_DIR_NAME))
    {
        return Some(found);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    valid_user(home.join(".local").join("share").join(PARADOX_DIR_NAME).join(GAME_DIR_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bp-detect-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_exe(game_dir: &Path) {
        std::fs::create_dir_all(game_dir).unwrap();
        let exe = if cfg!(windows) { content_reader_layers::WINDOWS_EXECUTABLE } else { content_reader_layers::NATIVE_EXECUTABLE };
        std::fs::write(game_dir.join(exe), b"synthetic").unwrap();
    }

    #[test]
    fn parses_steam_libraryfolders_vdf_with_escaped_backslashes() {
        let vdf = r#"
        "libraryfolders"
        {
            "0"
            {
                "path"      "C:\\Program Files (x86)\\Steam"
            }
            "1"
            {
                "path"      "D:\\SteamLibrary"
            }
        }
        "#;
        let paths = parse_vdf_paths(vdf);
        assert_eq!(paths, vec![PathBuf::from(r"C:\Program Files (x86)\Steam"), PathBuf::from(r"D:\SteamLibrary")]);
    }

    #[test]
    fn locates_game_inside_secondary_steam_library_and_requires_executable() {
        let root = scratch("steam");
        let steam = root.join("steam");
        let second = root.join("second");
        let game = second.join("steamapps").join("common").join(GAME_DIR_NAME);
        std::fs::create_dir_all(steam.join("steamapps")).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        let escaped = second.display().to_string().replace('\\', r"\\");
        std::fs::write(steam.join("steamapps").join("libraryfolders.vdf"), format!("\"libraryfolders\" {{ \"0\" {{ \"path\" \"{escaped}\" }} }}")).unwrap();

        assert_eq!(game_in_steam_roots(std::slice::from_ref(&steam)), None, "a folder without the game executable is rejected");
        assert!(!game_installed(&game));
        write_exe(&game);
        assert!(game_installed(&game));
        assert_eq!(game_in_steam_roots(&[steam]), Some(game), "a valid game executable in a VDF library is found");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reads_legacy_content_json_only_when_folders_are_valid() {
        let root = scratch("legacy");
        let game = root.join("game");
        let user = root.join("user");
        write_exe(&game);
        std::fs::create_dir_all(&user).unwrap();
        std::fs::write(
            root.join("content.json"),
            serde_json::json!({ "game_dir": game, "user_dir": user }).to_string(),
        )
        .unwrap();
        assert_eq!(from_content_json(&root), Detected { game: Some(game), user: Some(user) });

        std::fs::write(
            root.join("content.json"),
            serde_json::json!({ "game_dir": root.join("empty"), "user_dir": root.join("missing") }).to_string(),
        )
        .unwrap();
        assert_eq!(from_content_json(&root), Detected::default());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn proton_uses_the_game_librarys_prefix_and_respects_an_explicit_user_folder() {
        let root = scratch("proton");
        let apps = root.join("Steam Library/steamapps");
        let game = apps.join("common").join(GAME_DIR_NAME);
        let user = apps.join("compatdata/394360/pfx/drive_c/users/steamuser/Documents")
            .join(PARADOX_DIR_NAME).join(GAME_DIR_NAME);
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(&user).unwrap();
        std::fs::write(game.join(content_reader_layers::WINDOWS_EXECUTABLE), b"synthetic").unwrap();
        let config = root.join("content.json");
        std::fs::write(&config, serde_json::json!({"game_dir": game}).to_string()).unwrap();
        assert_eq!(detect_folders(Some(&root)).user, Some(user.clone()));

        let chosen = root.join("custom");
        std::fs::create_dir_all(&chosen).unwrap();
        std::fs::write(&config, serde_json::json!({"game_dir": game, "user_dir": chosen}).to_string()).unwrap();
        assert_eq!(detect_folders(Some(&root)).user, Some(chosen));

        std::fs::write(&config, serde_json::json!({"game_dir": game}).to_string()).unwrap();
        std::fs::remove_file(game.join(content_reader_layers::WINDOWS_EXECUTABLE)).unwrap();
        write_exe(&game);
        assert_ne!(detect_folders(Some(&root)).user, Some(user), "a stale prefix must not override the native game");
        let _ = std::fs::remove_dir_all(root);
    }
}
