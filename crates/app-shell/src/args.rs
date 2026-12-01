use std::path::{Path, PathBuf};

pub const USAGE: &str = "battleplan [--data DIR] [--recording FILE] [--library DIR] [--game DIR --user DIR] [--baker EXE] [--size WxH] [--scale S]
                  [--headless --script FILE [--shot PNG] [--snapshot JSON]]

--data names the folder that holds this run's settings, pages, caches and baked data; without it BattlePlan uses the user's own folder.";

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
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut out = Args::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value\n{USAGE}"));
        match arg.as_str() {
            "--data" => out.data = Some(value()?.into()),
            "--recording" => out.recording = Some(value()?.into()),
            "--library" => out.library = Some(value()?.into()),
            "--game" => out.game = Some(value()?.into()),
            "--user" => out.user = Some(value()?.into()),
            "--baker" => out.baker = Some(value()?.into()),
            "--script" => out.script = Some(value()?.into()),
            "--shot" => out.shot = Some(value()?.into()),
            "--snapshot" => out.snapshot = Some(value()?.into()),
            "--size" => {
                let text = value()?;
                let (w, h) = text.split_once('x').ok_or("--size takes WxH")?;
                out.size = Some([w.parse().map_err(|_| "--size takes a whole width")?, h.parse().map_err(|_| "--size takes a whole height")?]);
            }
            "--scale" => out.scale = Some(value()?.parse().map_err(|_| "--scale takes a number")?),
            "--headless" => out.headless = true,
            "--help" | "-h" => return Err(USAGE.into()),
            other => return Err(format!("unknown argument {other}\n{USAGE}")),
        }
    }
    if out.headless && out.script.is_none() {
        return Err(format!("--headless needs --script\n{USAGE}"));
    }
    if out.game.is_some() != out.user.is_some() {
        return Err("--game and --user go together".into());
    }
    for path in [&out.data, &out.library, &out.game, &out.user].into_iter().flatten() {
        if !path.is_absolute() {
            return Err(format!("{} is not a full path", path.display()));
        }
    }
    Ok(out)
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
}
