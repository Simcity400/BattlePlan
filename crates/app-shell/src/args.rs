use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "battleplan [RECORDING] [--data DIR] [--recording FILE] [--library DIR] [--game DIR] [--user DIR] [--baker EXE] [--size WxH] [--scale S]
                  [--branch N] [--hour H] [--camera X,Z,HEIGHT] [--diagnostics]
                  [--headless --script FILE [--shot PNG] [--snapshot JSON]]
battleplan data ...

--branch, --hour and --camera open the recording in that history, at that game hour and with the map's camera there.
--diagnostics shows the map's technical overlay for this run without saving it.
--data names the folder that holds this run's settings, pages, caches and baked data; without it BattlePlan uses the user's own folder.
A recording given while BattlePlan already runs on the same data folder opens in that window.";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Args {
    pub data: Option<PathBuf>,
    pub recording: Option<PathBuf>,
    pub library: Option<PathBuf>,
    pub game: Option<PathBuf>,
    pub user: Option<PathBuf>,
    pub baker: Option<PathBuf>,
    pub size: Option<[u32; 2]>,
    pub scale: Option<f32>,
    pub headless: bool,
    pub script: Option<PathBuf>,
    pub shot: Option<PathBuf>,
    pub snapshot: Option<PathBuf>,
    pub branch: Option<u64>,
    pub hour: Option<i32>,
    pub camera: Option<[f32; 3]>,
    pub diagnostics: bool,
}

pub const NO_FRACTION: &str = "playback rests on whole game hours, so a phase past the hour cannot be opened";
pub const NO_FREE_CAMERA: &str = "--free-camera is not available: the map opens at a map camera given by --camera X,Z,HEIGHT";

#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Run(Box<Args>),
    Help,
}

fn text(flag: &str, value: OsString) -> Result<String, String> {
    value.into_string().map_err(|value| format!("{flag} takes text, and {} is not Unicode", value.to_string_lossy()))
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Asked, String> {
    let mut out = Args::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let Some(flag) = arg.to_str().filter(|flag| flag.starts_with('-')) else {
            if out.recording.replace(PathBuf::from(&arg)).is_some() {
                return Err(format!("only one recording can be given, and {} is another
{USAGE}", arg.to_string_lossy()));
            }
            continue;
        };
        let flag = flag.to_owned();
        let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value
{USAGE}"));
        match flag.as_str() {
            "--data" => out.data = Some(value()?.into()),
            "--recording" => out.recording = Some(value()?.into()),
            "--library" => out.library = Some(value()?.into()),
            "--game" | "--game-dir" => out.game = Some(value()?.into()),
            "--user" | "--user-dir" => out.user = Some(value()?.into()),
            "--baker" => out.baker = Some(value()?.into()),
            "--script" => out.script = Some(value()?.into()),
            "--shot" => out.shot = Some(value()?.into()),
            "--snapshot" => out.snapshot = Some(value()?.into()),
            "--size" => {
                let text = text(&flag, value()?)?;
                let (w, h) = text.split_once('x').ok_or("--size takes WxH")?;
                out.size = Some([w.parse().map_err(|_| "--size takes a whole width")?, h.parse().map_err(|_| "--size takes a whole height")?]);
            }
            "--scale" => out.scale = Some(text(&flag, value()?)?.parse().map_err(|_| "--scale takes a number")?),
            "--headless" => out.headless = true,
            "--diagnostics" => out.diagnostics = true,
            "--branch" => out.branch = Some(text(&flag, value()?)?.parse().map_err(|_| "--branch takes a history number")?),
            "--hour" => {
                let hour = text(&flag, value()?)?;
                if hour.contains('.') {
                    return Err(format!("--hour takes a whole game hour: {NO_FRACTION}"));
                }
                out.hour = Some(hour.parse().map_err(|_| "--hour takes a whole game hour")?);
            }
            "--hour-fraction" => return Err(format!("--hour-fraction is not available: {NO_FRACTION}")),
            "--free-camera" => return Err(NO_FREE_CAMERA.into()),
            "--camera" => {
                let camera = text(&flag, value()?)?;
                let parts: Vec<f32> = camera.split(',').map(|part| part.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| "--camera takes X,Z,HEIGHT")?;
                match parts[..] {
                    [x, z, height] if parts.iter().all(|part| part.is_finite()) && height > 0.0 => out.camera = Some([x, z, height]),
                    _ => return Err("--camera takes three numbers X,Z,HEIGHT with a height above zero".into()),
                }
            }
            "--help" | "-h" => return Ok(Asked::Help),
            other => return Err(format!("unknown argument {other}
{USAGE}")),
        }
    }
    if out.recording.is_none() && (out.branch.is_some() || out.hour.is_some() || out.camera.is_some()) {
        return Err(format!("--branch, --hour and --camera need a recording
{USAGE}"));
    }
    if out.headless && out.script.is_none() {
        return Err(format!("--headless needs --script
{USAGE}"));
    }
    for path in [&out.data, &out.library, &out.game, &out.user].into_iter().flatten() {
        if !path.is_absolute() {
            return Err(format!("{} is not a full path", path.display()));
        }
    }
    Ok(Asked::Run(Box::new(out)))
}

pub fn resolved(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        return Ok(path.to_owned());
    }
    std::path::absolute(path).map_err(|error| format!("Couldn’t find where {} is from this folder: {error}", path.display()))
}

pub fn folders(args: &Args) -> platform::Folders {
    match &args.data {
        Some(data) => platform::Folders::under(data, data),
        None => platform::Folders::from_env(),
    }
}

pub fn isolated_data(data: Option<&Path>, default: &platform::Folders) -> bool {
    let Some(data) = data else { return false };
    let chosen = platform::Folders::under(data, data);
    let candidate_roots: Vec<PathBuf> = std::iter::once(data.to_owned())
        .chain([chosen.config(), chosen.data(), chosen.cache()].into_iter().flatten())
        .collect();
    let default_roots: Vec<PathBuf> = [default.config(), default.data(), default.cache()].into_iter().flatten().collect();
    !candidate_roots.iter().any(|candidate| default_roots.iter().any(|def| crate::publish::overlaps(candidate, def)))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    fn root(path: &str) -> PathBuf {
        if cfg!(windows) { PathBuf::from(format!("C:{path}")) } else { PathBuf::from(path) }
    }

    #[test]
    fn explicit_data_must_be_present_and_disjoint_from_the_default_profile() {
        let default = platform::Folders::under(&root("/profile/roaming"), &root("/profile/local"));
        assert!(!isolated_data(None, &default));
        assert!(!isolated_data(Some(&root("/profile/local")), &default));
        assert!(!isolated_data(Some(&root("/profile/roaming")), &default));
        assert!(!isolated_data(Some(&default.data().unwrap()), &default));
        assert!(!isolated_data(Some(&default.data().unwrap().join("sub")), &default));
        assert!(!isolated_data(Some(&root("/profile")), &default));
        if cfg!(windows) {
            assert!(!isolated_data(Some(&root("/PROFILE/LOCAL/BattlePlan")), &default));
        }
        assert!(isolated_data(Some(&root("/tmp/fixture-data")), &default));
    }

    #[cfg(windows)]
    fn unpaired(text: &str) -> OsString {
        use std::os::windows::ffi::OsStringExt;
        OsString::from_wide(&text.encode_utf16().chain([0xD800]).collect::<Vec<_>>())
    }

    #[cfg(unix)]
    fn unpaired(text: &str) -> OsString {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(text.bytes().chain([0xFF]).collect())
    }

    #[test]
    fn launch_options_open_the_recording_at_a_history_hour_and_camera_and_name_what_they_cannot() {
        let recording = root("/campaigns/one.battleplan");
        let run = |args: &[&str]| parse(std::iter::once(recording.clone().into_os_string()).chain(args.iter().map(OsString::from)));
        let Ok(Asked::Run(asked)) = run(&["--branch", "3", "--hour", "1200", "--camera", "2100.5,900,450", "--diagnostics"]) else { panic!("the map options parse") };
        assert_eq!((asked.branch, asked.hour, asked.camera, asked.diagnostics), (Some(3), Some(1200), Some([2100.5, 900.0, 450.0]), true));
        assert_eq!(run(&[]).map(|asked| matches!(asked, Asked::Run(args) if args.branch.is_none() && args.hour.is_none() && args.camera.is_none() && !args.diagnostics)), Ok(true), "none is on unless given");
        for (args, said) in [
            (&["--hour", "12.5"][..], NO_FRACTION),
            (&["--hour-fraction", "0.5"][..], NO_FRACTION),
            (&["--free-camera", "1,2,3,0,0"][..], NO_FREE_CAMERA),
            (&["--camera", "1,2"][..], "X,Z,HEIGHT"),
            (&["--camera", "1,2,0"][..], "above zero"),
            (&["--branch", "main"][..], "history number"),
        ] {
            let refused = run(args).expect_err("refused by name");
            assert!(refused.contains(said), "{args:?}: {refused}");
        }
        let alone = parse(["--hour".into(), "5".into()]).expect_err("a map option needs a recording");
        assert!(alone.contains("need a recording"), "{alone}");
    }

    #[test]
    fn the_game_and_user_folders_are_each_their_own_override_under_either_spelling() {
        let (game, user) = (root("/games/hoi"), root("/documents/paradox"));
        let run = |args: &[&OsStr]| match parse(args.iter().map(|arg| arg.to_os_string())) {
            Ok(Asked::Run(args)) => Ok((args.game, args.user)),
            other => Err(format!("{other:?}")),
        };
        assert_eq!(run(&["--game".as_ref(), game.as_os_str()]), Ok((Some(game.clone()), None)), "the game folder alone overrides only the game folder");
        assert_eq!(run(&["--user".as_ref(), user.as_os_str()]), Ok((None, Some(user.clone()))), "the user folder alone overrides only the user folder");
        assert_eq!(run(&["--game-dir".as_ref(), game.as_os_str(), "--user-dir".as_ref(), user.as_os_str()]), Ok((Some(game.clone()), Some(user.clone()))), "the old spellings are the same options");
        let relative = parse(["--game-dir".into(), "games".into()]).expect_err("a folder is a full path under either spelling");
        assert!(relative.contains("not a full path"), "{relative}");
    }

    #[test]
    fn paths_keep_every_unit_and_one_positional_recording_is_the_recording() {
        let long = format!("{} Ünïcødé 戦役 с пробелами", "folder with spaces ".repeat(20));
        let recording = root(&format!("/{long}/the campaign {}.battleplan", "ü".repeat(40)));
        assert!(recording.as_os_str().len() > 260, "the path is longer than MAX_PATH");
        let strange = root("/odd").join(unpaired("not unicode "));
        let paths = [recording.clone(), strange.clone()];
        let every: Vec<OsString> = ["--recording", "--data", "--library", "--game", "--user", "--baker", "--script", "--shot", "--snapshot"].into_iter().flat_map(|flag| [OsString::from(flag), strange.clone().into()]).chain(["--recording".into(), recording.clone().into()]).collect();
        let Ok(Asked::Run(asked)) = parse(every) else { panic!("every path flag takes any path") };
        assert_eq!(asked.recording.as_ref(), Some(&recording));
        for slot in [&asked.data, &asked.library, &asked.game, &asked.user, &asked.baker, &asked.script, &asked.shot, &asked.snapshot] {
            assert_eq!(slot.as_ref(), Some(&strange), "a non-Unicode path is kept unit for unit");
        }
        for path in paths {
            assert_eq!(parse([path.clone().into_os_string()]), Ok(Asked::Run(Box::new(Args { recording: Some(path.clone()), ..Args::default() }))), "one positional argument is the recording, as a file manager passes it");
        }
        let two = parse([recording.clone().into_os_string(), strange.into_os_string()]).expect_err("a second positional recording is refused");
        assert!(two.contains("only one recording"), "{two}");
        assert_eq!(parse(["--help".into()]), Ok(Asked::Help));
        let size = parse(["--size".into(), unpaired("12x")]).expect_err("a text option that is not Unicode is refused");
        assert!(size.contains("--size takes text"), "{size}");
        assert_eq!(resolved(&recording), Ok(recording.clone()), "a full path is kept exactly");
        let relative = resolved(Path::new("here and there.battleplan")).unwrap();
        assert_eq!(relative, std::env::current_dir().unwrap().join("here and there.battleplan"), "a relative path is resolved against the folder it was given in");
    }
}
