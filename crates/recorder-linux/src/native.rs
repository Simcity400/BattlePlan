#[cfg(target_arch = "x86_64")]
mod collector;
mod factories;
mod game;
mod journal;
mod mounts;

use content_reader_layers::{GatherOptions, gather};
use engine_build::hash_executable;
use engine_executable::executable_tables;
use engine_sites::linux::Layout;
use game::{Clock, Game};
use journal::Journal;
use recorder_replay::{game_facts, native::COVERAGE, replay_io};
use replay_data::identity::{CaptureMode, SampleBoundary, SessionStart, Verification};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    io,
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub struct Installation {
    options: GatherOptions,
    layout: Layout,
    version: String,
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
        engine_sites::production(engine_executable::fixed_tokens::check);
        let hash = tables.identity().sha256;
        let size = tables.identity().size;
        let version = tables
            .version
            .as_ref()
            .cloned()
            .unwrap_or_else(|_| format!("unknown version, SHA-256 {}", replay_io::hex(&hash)));
        if let Some(warning) = tables.build_warning() {
            eprintln!("{warning}");
        }
        for reason in tables.withheld() {
            eprintln!("{reason}");
        }
        options.user_dir = options.user_dir.canonicalize()?;
        content_reader_layers::set_install_dirs(options.game_dir.clone(), options.user_dir.clone());
        content_reader_layers::set_hash_cache_dir(options.cache_dir.clone());
        Ok(Self {
            options,
            layout,
            version,
            hash,
            size,
            executable,
        })
    }

    pub fn launch(
        self,
        session: &Path,
        resume: bool,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<Recorder> {
        let Self {
            options,
            layout,
            version,
            hash,
            size,
            executable,
        } = self;
        println!("{COVERAGE}");
        println!("Reading the enabled game content for {version}...");
        let content = gather(&options)?;
        #[cfg(target_arch = "x86_64")]
        let library = collector::library()?;
        #[cfg(target_arch = "x86_64")]
        let collector = hash_executable(&library)?;
        #[cfg(not(target_arch = "x86_64"))]
        let collector = hash_executable(File::open("/proc/self/exe")?)?;
        let identity = content.identity(
            version,
            hash,
            size,
            format!("{} (Linux native preview)", env!("CARGO_PKG_VERSION")),
            collector.sha256,
        )?;
        if let Some(reason) = content.unproven_note() {
            return Err(io::Error::other(format!(
                "Cannot verify native game content: {reason}"
            )));
        }
        let sharing_roster =
            recorder_replay::scripted_map_demand::capture(&content)?.sharing_roster;
        let expected_mounts = content.expected_mounts;
        if cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Stopped before launching the game",
            ));
        }
        let packed = game_facts::pack(
            &content.layers,
            content.withheld,
            Some(Default::default()),
            &identity,
            &options.cache_dir,
            &session.join(replay::campaign::SESSION_FACTS_FILE),
            executable_tables::recorded_facts(),
        )
        .map_err(io::Error::other)?;
        println!(
            "Packed game facts for {} DLC and {} mods. {packed}",
            identity.dlc.len(),
            identity.mods.len()
        );
        drop(content.layers);
        if cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Stopped before launching the game",
            ));
        }
        let library_path = env::var_os("LD_LIBRARY_PATH").unwrap_or_default();
        let paths = std::iter::once(options.game_dir.clone())
            .chain(env::split_paths(&library_path).filter(|path| !path.as_os_str().is_empty()));
        let mut command = game_command(&executable);
        let mut profile = std::ffi::OsString::from("-userdir=");
        profile.push(options.user_dir);
        command.current_dir(&options.game_dir).arg(profile).env(
            "LD_LIBRARY_PATH",
            env::join_paths(paths).map_err(io::Error::other)?,
        );
        if resume {
            command.arg("-continuelastsave");
        }
        let verified_file = File::open(&executable)?;
        let metadata = verified_file.metadata()?;
        let fingerprint = hash_executable(&verified_file)?;
        if fingerprint.sha256 != hash || fingerprint.size != size {
            return Err(io::Error::other(
                "The native game was updated during setup. Start recording again.",
            ));
        }
        #[cfg(target_arch = "x86_64")]
        let (child, observer) = collector::launch(&mut command, library).map_err(|error| {
            io::Error::other(format!("Cannot launch {}: {error}", executable.display()))
        })?;
        #[cfg(not(target_arch = "x86_64"))]
        let child = command.spawn().map_err(|error| {
            io::Error::other(format!("Cannot launch {}: {error}", executable.display()))
        })?;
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
            timers: Default::default(),
            labels: Default::default(),
            #[cfg(target_arch = "x86_64")]
            collector: observer,
            sharing_roster,
            pid: child.id() as libc::pid_t,
            image: layout
                .locate(base)
                .ok_or_else(|| io::Error::other("Native game image address overflow"))?,
            memory: File::open(process.join("mem")).map_err(|error| {
                io::Error::other(format!("Cannot read the launched HOI4 campaign: {error}"))
            })?,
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
            observer: game::Observer::default(),
            start,
            expected_mounts,
            session: session.to_owned(),
            epoch: Instant::now(),
            previous: None,
            pending_refresh: None,
            waiting_since: None,
            history: game::CaptureHistory::default(),
            journals: BTreeMap::new(),
            progress: Progress::default(),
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

struct CapturedHour {
    clock: Clock,
    snapshot: game::Snapshot,
    observed: u64,
    elapsed: u64,
}

pub struct Recorder {
    game: Game,
    child: Child,
    observer: game::Observer,
    start: SessionStart,
    expected_mounts: Vec<String>,
    session: PathBuf,
    epoch: Instant,
    previous: Option<Clock>,
    pending_refresh: Option<CapturedHour>,
    waiting_since: Option<Instant>,
    history: game::CaptureHistory,
    journals: BTreeMap<Vec<u8>, Journal>,
    pub progress: Progress,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Progress {
    pub last: Option<i32>,
    pub missed_hours: u64,
    pub command_failure: Option<Arc<str>>,
}

pub(crate) const BOUNDARY_WAIT: Duration = Duration::from_secs(3);

pub enum Sample {
    Pending,
    Unchanged,
    Written,
}

impl Recorder {
    pub fn exited(&mut self) -> io::Result<bool> {
        let Some(status) = self.child.try_wait()? else {
            return Ok(false);
        };
        if !status.success() {
            return Err(io::Error::other(format!(
                "Native HOI4 exited unexpectedly ({status})"
            )));
        }
        Ok(true)
    }

    pub fn sample(&mut self, refresh: bool) -> io::Result<Sample> {
        let boundary = self.observer.hour_boundary();
        if self.pending_refresh.is_some() {
            if boundary.is_none() && self.observer.tracing() && !self.observer.campaign_ended() {
                return Ok(Sample::Pending);
            }
            let mut hour = self.pending_refresh.take().unwrap();
            if boundary.as_ref().is_some_and(|stop| stop.at_entry) {
                if let Err(reason) = self.refresh_at_entry(&mut hour) {
                    eprintln!("Native full read kept the end-of-update sample: {reason}");
                }
            } else {
                self.observer
                    .lost(self.epoch, "Missed the start of the requested game update.");
            }
            drop(boundary);
            return self.commit(hour, false);
        }
        let unstable = |reason| io::Error::new(io::ErrorKind::WouldBlock, reason);
        let Some(clock) = self.game.clock().map_err(unstable)? else {
            self.waiting_since = None;
            self.drain_commands();
            return Ok(Sample::Pending);
        };
        let new_session = self.observer.campaign_ended()
            || self
                .previous
                .as_ref()
                .is_none_or(|last| !clock.same_session(last) || clock.row.hour < last.row.hour);
        if new_session {
            self.observer.stop();
            if !self.game.ready_to_join(&clock).map_err(unstable)? {
                self.drain_commands();
                return Ok(Sample::Pending);
            }
        } else if self.observer.tracing()
            && boundary.is_none()
            && let Some(last) = &self.previous
            && !clock.same_hour(last)
        {
            let since = self.waiting_since.get_or_insert_with(Instant::now);
            if clock.follows(last) && since.elapsed() < BOUNDARY_WAIT {
                return Ok(Sample::Pending);
            }
            self.observer
                .lost(self.epoch, "Missed the end of a game hour.");
        }
        self.waiting_since = None;
        let observed = self.drain_commands();
        if !new_session
            && self
                .previous
                .as_ref()
                .is_some_and(|last| clock.same_hour(last))
        {
            if let Some(journal) = self.journals.get_mut(&clock.campaign) {
                journal.observe(&clock, observed);
            }
            return Ok(Sample::Unchanged);
        }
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
        let previous = self
            .previous
            .as_ref()
            .filter(|last| !new_session && clock.follows(last));
        let snapshot = self
            .game
            .snapshot(&clock, previous.map(|_| &self.history), refresh);
        if self.game.clock().map_err(unstable)?.as_ref() != Some(&clock)
            || (new_session && !self.game.ready_to_join(&clock).map_err(unstable)?)
        {
            return Ok(Sample::Pending);
        }
        let snapshot = snapshot.map_err(unstable)?;
        let elapsed = began.elapsed().as_nanos() as u64;
        if refresh && previous.is_some() && boundary.is_some() {
            self.pending_refresh = Some(CapturedHour {
                clock,
                snapshot,
                observed,
                elapsed,
            });
            self.observer.request_entry();
            return Ok(Sample::Pending);
        }
        drop(boundary);
        let observed = if new_session {
            let Some(started) = self.observer.start(&self.game, &clock, self.epoch) else {
                return Ok(Sample::Pending);
            };
            started
        } else {
            observed
        };
        self.commit(
            CapturedHour {
                clock,
                snapshot,
                observed,
                elapsed,
            },
            new_session,
        )
    }

    fn refresh_at_entry(&mut self, hour: &mut CapturedHour) -> Result<(), &'static str> {
        let clock = self
            .game
            .clock()?
            .filter(|current| current.same_hour(&hour.clock))
            .ok_or("native refresh crossed a campaign or hour boundary")?;
        let began = Instant::now();
        let snapshot = self.game.snapshot(&clock, Some(&self.history), true)?;
        if self.game.clock()?.as_ref() != Some(&clock) {
            return Err("native refresh clock changed during capture");
        }
        hour.elapsed += began.elapsed().as_nanos() as u64;
        hour.observed = self.drain_commands();
        hour.clock = clock;
        hour.snapshot = snapshot;
        Ok(())
    }

    fn commit(&mut self, hour: CapturedHour, new_session: bool) -> io::Result<Sample> {
        let CapturedHour {
            clock,
            mut snapshot,
            observed,
            elapsed,
        } = hour;
        let history = std::mem::take(&mut snapshot.history);
        let journal = match self.journals.entry(clock.campaign.clone()) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => entry.insert(Journal::create(
                &self.session,
                &self.start,
                &clock.campaign,
            )?),
        };
        if new_session {
            println!(
                "Verified all {} game content mounts in priority order",
                self.expected_mounts.len()
            );
        }
        let (missed, commands_observed) = journal.append(
            &clock,
            snapshot,
            observed,
            elapsed,
            new_session,
            &self.observer,
        )?;
        self.progress.missed_hours += missed;
        if !commands_observed {
            self.progress
                .command_failure
                .get_or_insert_with(|| self.observer.failure());
        }
        let hour = clock.row.hour;
        self.progress.last = Some(hour);
        self.history = history;
        self.previous = Some(clock);
        println!(
            "Native HOI4 hour {hour} written in {:.1} ms",
            elapsed as f64 / 1e6
        );
        Ok(Sample::Written)
    }

    fn drain_commands(&mut self) -> u64 {
        let observed = self.epoch.elapsed().as_nanos() as u64;
        if let Some(previous) = &self.previous
            && let Some(journal) = self.journals.get_mut(&previous.campaign)
            && journal.commands(&self.observer, observed)
        {
            self.progress
                .command_failure
                .get_or_insert_with(|| self.observer.failure());
        }
        observed
    }

    pub fn stop(&mut self) -> io::Result<()> {
        self.observer.stop();
        if let Some(hour) = self.pending_refresh.take() {
            self.commit(hour, false)?;
        }
        self.drain_commands();
        Ok(())
    }

    pub fn finish(
        self,
        target: &Path,
        writers: fn() -> recorder_derive_framework::framework::Writers,
    ) -> Result<Vec<PathBuf>, String> {
        if self.progress.last.is_none() {
            return Err("Native HOI4 closed before a complete campaign hour was observed".into());
        }
        for journal in self.journals.into_values() {
            journal.finish().map_err(|error| error.to_string())?;
        }
        replay_io::finalize_session(&self.session, target, writers)
    }
}
