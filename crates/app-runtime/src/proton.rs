use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use app_agent::{Failure, Reply, request::Request};
use serde_json::{Value, json};

pub use crate::native_recorder::show_panel;
use crate::{agent, detect};

const APP_ID: &str = "394360";
const CLI: &str = "battleplan.exe";
pub(crate) const RECORDER: &str = "BattlePlan Recorder";
const WINDOWS_RECORDER: &str = "battleplan-recorder.exe";
const HELPERS: [&str; 3] = [CLI, WINDOWS_RECORDER, "collector.dll"];

pub(crate) fn open_panel() -> Result<(), String> {
    let mut child = app_update::relaunch_command()
        .map_err(|error| error.to_string())?
        .arg("--recorder")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|error| format!("Cannot open {RECORDER}: {error}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn digest(path: &Path) -> io::Result<blake3::Hash> {
    let mut hash = blake3::Hasher::new();
    hash.update_reader(File::open(path)?)?;
    Ok(hash.finalize())
}

fn helper_directory(source: &Path, cache: &Path) -> io::Result<PathBuf> {
    let mut bundle = blake3::Hasher::new();
    let mut files = Vec::new();
    for name in HELPERS {
        let path = source.join(name);
        let hash =
            digest(&path).map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))?;
        bundle.update(hash.as_bytes());
        files.push((name, path, hash));
    }
    let directory = cache.join("proton").join(bundle.finalize().to_hex().as_str());
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&directory)?;
    for (name, path, hash) in files {
        let target = directory.join(name);
        if target.symlink_metadata().is_ok_and(|file| file.is_file()) && digest(&target)? == hash {
            continue;
        }
        let stage = replay_settings::exit::stage_path(&target)?;
        let stage_name = stage.file_name().expect("a stage next to a named helper");
        replay_settings::publication::replace_in_folder(&target, stage_name, |mut file| {
            io::copy(&mut File::open(&path)?, &mut file)?;
            if digest(&stage)? != hash {
                return Err(io::Error::other(format!(
                    "{} changed while preparing the Proton recorder",
                    path.display()
                )));
            }
            Ok(())
        })?;
    }
    Ok(directory)
}

fn unavailable(why: impl Into<String>) -> Failure {
    Failure::unavailable("recorder.unreachable", why.into())
}

fn unconfigured(why: impl Into<String>) -> Failure {
    Failure::unavailable("recorder.unconfigured", why.into())
}

fn windows_path(path: &Path) -> Result<String, Failure> {
    let absolute = std::path::absolute(path).map_err(|error| unavailable(error.to_string()))?;
    let text = absolute.to_str().filter(|s| !s.contains(['\\', ':'])).ok_or_else(|| {
        Failure::usage(
            "args.invalid",
            format!("Proton cannot represent the Linux path {}.", path.display()),
        )
    })?;
    Ok(format!("Z:{}", text.replace('/', "\\")))
}

struct Proton {
    data: PathBuf,
    steam: PathBuf,
    program: PathBuf,
}

impl Proton {
    fn from_prefix(data: PathBuf) -> Result<Self, Failure> {
        let config = data.join("config_info");
        let text = std::fs::read_to_string(&config).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                return unconfigured("Start Hearts of Iron IV through Steam with Proton once to create its prefix.");
            }
            unavailable(format!("Cannot read {}: {error}", config.display()))
        })?;
        let mut fields = text.lines().skip(2);
        let invalid = || {
            unavailable(format!(
                "Unrecognised Proton installation in {}. Start the game through Steam again.",
                config.display()
            ))
        };
        let lib = Path::new(fields.next().ok_or_else(invalid)?);
        let tool = lib.parent().and_then(Path::parent).ok_or_else(invalid)?;
        let mut steam = PathBuf::from(fields.next().ok_or_else(invalid)?);
        if steam == tool.join("files/lib64") {
            steam = PathBuf::from(fields.next().ok_or_else(invalid)?);
        }
        if !steam.is_absolute() || !tool.is_absolute() || !lib.ends_with("files/lib") {
            return Err(invalid());
        }
        let program = detect::steam_tool(&steam, tool).ok_or_else(|| {
            unavailable(format!(
                "Cannot find {} in the installed Steam tools. Start Hearts of Iron IV through Steam with Proton first.",
                tool.display()
            ))
        })?;
        if std::fs::canonicalize(data.join("pfx/dosdevices/z:")).as_deref().ok() != Some(Path::new("/")) {
            return Err(unavailable(
                "This Proton prefix needs its standard Z: mapping to the Linux filesystem.",
            ));
        }
        Ok(Self { data, steam, program })
    }

    fn locate(folders: &platform::Folders, game: Option<PathBuf>) -> Result<Self, Failure> {
        if let Some(data) = std::env::var_os("STEAM_COMPAT_DATA_PATH").map(PathBuf::from)
            && data.is_absolute()
            && data.ends_with(APP_ID)
        {
            return Self::from_prefix(data);
        }
        let game = game
            .or_else(|| detect::detect_folders(folders.config().ok().as_deref()).game)
            .ok_or_else(|| {
                unconfigured("Choose the Hearts of Iron IV installation in BattlePlan’s folder settings.")
            })?;
        let data = detect::proton_data(&game).ok_or_else(|| {
            unconfigured(format!(
                "Choose the Steam game folder containing hoi4 or hoi4.exe. No Proton installation was found in {}.",
                game.display()
            ))
        })?;
        Self::from_prefix(data)
    }

    fn command(&self, binary: &str) -> Result<Command, Failure> {
        let source = std::env::current_exe()
            .map_err(|error| unavailable(error.to_string()))?
            .with_file_name("proton");
        let cache = platform::process()
            .cache()
            .map_err(|error| unavailable(error.to_string()))?;
        let directory = helper_directory(&source, &cache).map_err(|error| {
            unavailable(format!(
                "Cannot prepare the Proton recorder in {}: {error}",
                cache.display()
            ))
        })?;
        let mut command = Command::new(&self.program);
        command
            .arg("runinprefix")
            .arg(directory.join(binary))
            .env("STEAM_COMPAT_DATA_PATH", &self.data)
            .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", &self.steam)
            .env("SteamAppId", APP_ID)
            .env("SteamGameId", APP_ID)
            .env_remove("BATTLEPLAN_RECORDER_DIR")
            .env_remove("PROTON_LOG");
        if binary == CLI {
            command.env("BATTLEPLAN_CLI_SHIM", "1");
        }
        Ok(command)
    }
}

fn recorder_command(folders: &platform::Folders, binary: &str) -> Result<Command, Failure> {
    let settings = crate::io::settings_of(folders).map_err(unavailable)?;
    let mut command = Proton::locate(folders, settings.folders.game)?.command(binary)?;
    let default = folders.captures().map_err(|error| unavailable(error.to_string()))?;
    let library = settings.folders.recordings.as_deref().unwrap_or(&default);
    command.env("BATTLEPLAN_PROTON_RECORDINGS", windows_path(library)?);
    if let Some(user) = settings.folders.user {
        command.env("BATTLEPLAN_PROTON_USER", windows_path(&user)?);
    }
    Ok(command)
}

pub(crate) fn windows_panel() -> Result<(), Failure> {
    let mut command = recorder_command(platform::process(), WINDOWS_RECORDER)?;
    let status = command
        .status()
        .map_err(|error| unavailable(format!("Cannot start BattlePlan Recorder: {error}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(unavailable(format!(
            "BattlePlan Recorder exited unexpectedly ({status})."
        )))
    }
}

pub fn record(request: &Request) -> Result<Reply, Failure> {
    let folders = agent::user_folders(request.data.as_deref());
    if let Some(reply) = crate::native_recorder::record(&folders, request)? {
        return Ok(reply);
    }
    let mut command = recorder_command(&folders, CLI)?;
    command.args(request.command.words());
    for flag in ["confirm", "discard"] {
        if request.flag(flag) {
            command.arg(format!("--{flag}"));
        }
    }
    if let Some(timeout) = request.number("timeout") {
        command.arg("--timeout").arg(timeout.to_string());
    }
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| unavailable(format!("Cannot run Proton: {error}")))?;
    let reply = output
        .stdout
        .split(|&byte| byte == b'\n')
        .rev()
        .find_map(|line| recorder_reply(line, request.command.name))
        .ok_or_else(|| {
            unavailable(format!(
                "Proton returned no recorder reply ({}). {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        })?;
    if reply.result.is_ok() && !output.status.success() {
        return Err(unavailable(format!(
            "The Proton recorder exited unexpectedly ({}).",
            output.status
        )));
    }
    Ok(reply)
}

fn recorder_reply(line: &[u8], command: &str) -> Option<Reply> {
    let value: Value = serde_json::from_slice(line).ok()?;
    if value["command"] != command || value.get("schemaVersion").is_none() {
        return None;
    }
    let mut reply = Reply::from_envelope(&value)?;
    if let Ok(result) = &mut reply.result {
        for field in ["/settings/saveFolder", "/recording/session"] {
            if let Some(value) = result.pointer_mut(field)
                && let Some(text) = value.as_str()
                && let Some(path) = text.strip_prefix(r"\\?\").unwrap_or(text).strip_prefix(r"Z:\")
            {
                *value = json!(format!("/{}", path.replace('\\', "/")));
            }
        }
    }
    Some(reply)
}

fn arguments(tool: &str, args: &[OsString]) -> Result<Vec<OsString>, Failure> {
    let mut translated = Vec::new();
    let mut path = tool == "finalize";
    let mut output = false;
    for arg in args {
        if path {
            if arg.is_empty() || arg.as_encoded_bytes().starts_with(b"--") {
                return Err(Failure::usage(
                    "dev.outRequired",
                    format!("Use dev {tool} with --out DIR and a path for each folder."),
                ));
            }
            translated.push(OsString::from(windows_path(Path::new(arg))?));
            path = false;
        } else {
            output |= arg == "--out";
            path = matches!(arg.to_str(), Some("--out" | "--user-dir" | "--cache-dir"));
            translated.push(arg.clone());
        }
    }
    if !output || path {
        return Err(Failure::usage(
            "dev.outRequired",
            format!("Use dev {tool} with --out DIR and a path for each folder."),
        ));
    }
    if tool == "record" {
        translated.push("--confirm".into());
    }
    Ok(translated)
}

pub fn dev(tool: &str, args: &[OsString]) -> Result<Reply, Failure> {
    if let Some(reply) = crate::native_recorder::dev(tool, args)? {
        return Ok(reply);
    }
    let args = arguments(tool, args)?;
    let folders = platform::process();
    let settings = crate::io::settings_of(folders).map_err(unavailable)?;
    let mut command = Proton::locate(folders, settings.folders.game)?.command(CLI)?;
    if let Some(cache) = std::env::var_os("BATTLEPLAN_CACHE").filter(|s| !s.is_empty()) {
        command.env("BATTLEPLAN_CACHE", windows_path(Path::new(&cache))?);
    }
    let mut child = command
        .args(["dev", tool])
        .args(args)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| unavailable(format!("Cannot run Proton: {error}")))?;
    let mut stream = BufReader::new(child.stdout.take().expect("piped stdout"));
    let mut line = Vec::new();
    let mut out = std::io::stdout().lock();
    let mut reply = None;
    let name = format!("dev {tool}");
    loop {
        line.clear();
        match stream.read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(_) => {
                if let Some(result) = recorder_reply(&line, &name) {
                    reply = Some(result);
                    continue;
                }
                let _ = out.write_all(&line);
                let _ = out.flush();
            }
            Err(error) => {
                drop(stream);
                let _ = child.wait();
                return Err(unavailable(format!("Cannot read the Proton recorder reply: {error}")));
            }
        }
    }
    let status = child.wait().map_err(|error| unavailable(error.to_string()))?;
    let reply = reply.ok_or_else(|| unavailable(format!("Proton exited without a recorder reply ({status}).")))?;
    if reply.result.is_ok() && !status.success() {
        return Err(unavailable(format!(
            "The Proton recorder exited unexpectedly ({status})."
        )));
    }
    Ok(reply)
}
