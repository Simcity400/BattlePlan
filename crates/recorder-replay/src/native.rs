mod factories;
mod game;
mod journal;
mod mounts;

use crate::{game_facts, replay_io};
use content_reader_layers::{GatherOptions, gather};
use engine_executable::executable_tables;
use engine_sites::linux::Layout;
use game::{Clock, Game};
use journal::Journal;
use replay_data::identity::{CaptureMode, SampleBoundary, SessionStart, Verification};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    io,
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::AtomicBool,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

pub const COVERAGE: &str = "Native Linux preview records countries, players, politics, research, wars, territory, weather, parts of the economy, military units, regional air combat and game scores. Pause and speed changes are sampled. Player orders, eAPM, detailed naval results, production modifiers and other tables are unavailable. The recorder can miss hours when the game advances during capture.";

pub struct Installation {
    options: GatherOptions,
    layout: Layout,
    hash: [u8; 32],
    size: u64,
    executable: PathBuf,
}

fn game_command(executable: &Path) -> Command {
    let mut command = Command::new(executable);
    command
        .process_group(0)
        .env("SteamAppId", "394360")
        .env("SteamGameId", "394360")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

impl Installation {
    pub fn verify(mut options: GatherOptions) -> io::Result<Self> {
        options.game_dir = options.game_dir.canonicalize()?;
        let executable = options.game_dir.join("hoi4");
        let bytes = fs::read(&executable)?;
        let layout = Layout::verify(&bytes).map_err(io::Error::other)?;
        let tables = executable_tables::initialize_image(bytes, &options.game_dir)?;
        let hash = tables.identity().sha256;
        let size = tables.identity().size;
        if let Some(warning) = tables.build_warning() {
            eprintln!("{warning}");
        }
        for reason in tables.withheld() {
            eprintln!("{reason}");
        }
        options.user_dir = options.user_dir.canonicalize()?;
        Ok(Self {
            options,
            layout,
            hash,
            size,
            executable,
        })
    }

    pub fn launch(self, session: &Path, resume: bool, cancelled: impl Fn() -> bool) -> io::Result<Recorder> {
        let Self {
            options,
            layout,
            hash,
            size,
            executable,
        } = self;
        let version_file = options.game_dir.join("launcher-settings.json");
        let launcher: serde_json::Value = serde_json::from_slice(&fs::read(&version_file)?)?;
        let version = launcher["version"]
            .as_str()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| io::Error::other("The native launcher settings have no game version"))?;
        println!("{COVERAGE}");
        println!("Reading the enabled game content for {version}...");
        let content = gather(&options)?;
        let mut collector = Sha256::new();
        io::copy(&mut File::open(env::current_exe()?)?, &mut collector)?;
        let identity = content.identity(
            version.to_owned(),
            hash,
            size,
            format!("{} (Linux native preview)", env!("CARGO_PKG_VERSION")),
            collector.finalize().into(),
        )?;
        if let Some(reason) = content.order_note {
            return Err(io::Error::other(format!("Cannot verify native game content: {reason}")));
        }
        let expected_mounts = content.expected_mounts;
        if cancelled() {
            return Err(io::Error::other("Stopped before launching the game"));
        }
        let packed = game_facts::pack(
            &content.layers,
            BTreeMap::new(),
            &identity,
            &options.cache_dir,
            &session.join(replay::campaign::SESSION_FACTS_FILE),
            executable_tables::recorded_facts(),
            &AtomicBool::new(false),
        )
        .map_err(io::Error::other)?;
        println!(
            "Packed game facts for {} DLC and {} mods. {packed}",
            identity.dlc.len(),
            identity.mods.len()
        );
        drop(content.layers);
        if cancelled() {
            return Err(io::Error::other("Stopped before launching the game"));
        }
        let library_path = env::var_os("LD_LIBRARY_PATH").unwrap_or_default();
        let paths = std::iter::once(options.game_dir.clone())
            .chain(env::split_paths(&library_path).filter(|path| !path.as_os_str().is_empty()));
        let mut command = game_command(&executable);
        let mut profile = std::ffi::OsString::from("-userdir=");
        profile.push(options.user_dir);
        command
            .current_dir(&options.game_dir)
            .arg(profile)
            .env("LD_LIBRARY_PATH", env::join_paths(paths).map_err(io::Error::other)?);
        if resume {
            command.arg("-continuelastsave");
        }
        let mut verified_file = File::open(&executable)?;
        let metadata = verified_file.metadata()?;
        let mut fingerprint = Sha256::new();
        io::copy(&mut verified_file, &mut fingerprint)?;
        if fingerprint.finalize()[..] != hash {
            return Err(io::Error::other(
                "The native game was updated during setup. Start recording again.",
            ));
        }
        let child = command
            .spawn()
            .map_err(|error| io::Error::other(format!("Cannot launch {}: {error}", executable.display())))?;
        let process = PathBuf::from(format!("/proc/{}", child.id()));
        let image = fs::metadata(process.join("exe"))?;
        if (image.dev(), image.ino()) != (metadata.dev(), metadata.ino()) {
            return Err(io::Error::other(
                "The game process does not match the native hoi4 installation",
            ));
        }
        let mappings = fs::read_to_string(process.join("maps"))?;
        let base = mappings
            .lines()
            .find_map(|line| {
                let mut fields = line.split_whitespace();
                let range = fields.next()?;
                let offset = fields.nth(1)?;
                let inode = fields.nth(1)?.parse::<u64>().ok()?;
                if inode != image.ino() || offset != "00000000" {
                    return None;
                }
                usize::from_str_radix(range.split_once('-')?.0, 16).ok()
            })
            .ok_or_else(|| io::Error::other("Cannot locate the native HOI4 image"))?;
        let game = Game {
            pid: child.id() as libc::pid_t,
            image: layout
                .locate(base)
                .ok_or_else(|| io::Error::other("Native game image address overflow"))?,
            memory: File::open(process.join("mem"))
                .map_err(|error| io::Error::other(format!("Cannot read the launched HOI4 campaign: {error}")))?,
        };
        let stat = fs::read_to_string(process.join("stat"))?;
        let process_start_time = stat
            .rsplit_once(')')
            .and_then(|(_, tail)| tail.split_whitespace().nth(19))
            .and_then(|start| start.parse().ok())
            .ok_or_else(|| io::Error::other("Cannot read the game start time"))?;
        let start = SessionStart {
            id: session_id()?,
            process_id: child.id(),
            process_start_time,
            qpc_frequency: 1_000_000_000,
            sample_boundary: SampleBoundary::AfterHourlyUpdate,
            capture_mode: CaptureMode::Full,
            identity,
        };
        println!("Waiting for a campaign in native HOI4 (pid {})", child.id());
        Ok(Recorder {
            game,
            child,
            start,
            expected_mounts,
            session: session.to_owned(),
            epoch: Instant::now(),
            previous: None,
            research: game::ResearchHistory::default(),
            journals: BTreeMap::new(),
            hours: 0,
            missed_hours: 0,
        })
    }
}

pub fn session_id() -> io::Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos()
        .try_into()
        .map_err(io::Error::other)
}

pub struct Recorder {
    game: Game,
    child: Child,
    start: SessionStart,
    expected_mounts: Vec<String>,
    session: PathBuf,
    epoch: Instant,
    previous: Option<Clock>,
    research: game::ResearchHistory,
    journals: BTreeMap<Vec<u8>, Journal>,
    pub hours: u64,
    pub missed_hours: u64,
}

pub enum Sample {
    Pending,
    Unchanged,
    Written(i32),
}

impl Recorder {
    pub fn exited(&mut self) -> io::Result<bool> {
        let Some(status) = self.child.try_wait()? else {
            return Ok(false);
        };
        if !status.success() {
            return Err(io::Error::other(format!("Native HOI4 exited unexpectedly ({status})")));
        }
        Ok(true)
    }

    pub fn sample(&mut self) -> io::Result<Sample> {
        let unstable = |reason| io::Error::new(io::ErrorKind::WouldBlock, reason);
        let Some(clock) = self.game.clock().map_err(unstable)? else {
            return Ok(Sample::Pending);
        };
        let observed = self.epoch.elapsed().as_nanos() as u64;
        if self.previous.as_ref().is_some_and(|last| clock.same_hour(last)) {
            if let Some(journal) = self.journals.get_mut(&clock.campaign) {
                journal.observe(&clock, observed);
            }
            return Ok(Sample::Unchanged);
        }
        let new_session = self.previous.as_ref().is_none_or(|last| {
            last.row.play_session_started_at != clock.row.play_session_started_at || last.campaign != clock.campaign
        });
        if new_session {
            self.game
                .verify_content(&self.expected_mounts)
                .map_err(io::Error::other)?;
            let launcher = self.start.identity.roster();
            self.start.identity.verification = Verification::Verified {
                memory: launcher.clone(),
                launcher,
            };
        }
        let began = Instant::now();
        let previous = self.previous.as_ref().filter(|last| clock.follows(last));
        let snapshot = self.game.snapshot(&clock, previous.map(|_| &self.research));
        if self.game.clock().map_err(unstable)?.as_ref() != Some(&clock) {
            return Ok(Sample::Pending);
        }
        let mut snapshot = snapshot.map_err(unstable)?;
        let research = std::mem::take(&mut snapshot.research);
        let elapsed = began.elapsed().as_nanos() as u64;
        let journal = match self.journals.entry(clock.campaign.clone()) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(Journal::create(&self.session, &self.start, &clock.campaign)?)
            }
        };
        if new_session {
            println!(
                "Verified all {} game content mounts in priority order",
                self.expected_mounts.len()
            );
        }
        self.missed_hours += journal.append(&clock, snapshot, observed, elapsed)?;
        let hour = clock.row.hour;
        self.hours += 1;
        self.research = research;
        self.previous = Some(clock);
        println!("Native HOI4 hour {hour} written in {:.1} ms", elapsed as f64 / 1e6);
        Ok(Sample::Written(hour))
    }

    pub fn finish(self, target: &Path) -> Result<Vec<PathBuf>, String> {
        if self.hours == 0 {
            return Err("Native HOI4 closed before a complete campaign hour was observed".into());
        }
        for journal in self.journals.into_values() {
            journal.finish().map_err(|error| error.to_string())?;
        }
        replay_io::finalize_session(&self.session, target)
    }
}

#[test]
fn recorder_oracle_native_game_has_an_independent_process_group() {
    let mut child = game_command(Path::new("cat")).stdin(Stdio::piped()).spawn().unwrap();
    let pid = child.id() as libc::pid_t;
    // SAFETY: getpgid only queries the child, held open by its stdin pipe.
    let group = unsafe { libc::getpgid(pid) };
    assert!(child.wait().unwrap().success());
    assert_eq!(group, pid, "ending the recorder's terminal would also close the game");
}
