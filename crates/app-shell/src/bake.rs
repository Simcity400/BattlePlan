use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use app_state::bake::{Exit, Part, Wants, STOP_SECONDS};
use app_state::layout::Placement;
use app_state::Token;
use platform::child::Tied;

use crate::pool::off_frame;

pub use app_state::bake::{BUSY_TRIES, STILL_HELD};

pub const WORKER: &str = "--bake-worker";
pub const NOT_STARTED: &str = "Couldn’t start the background bake";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Baker {
    pub program: PathBuf,
    pub prefix: Vec<OsString>,
}

impl Baker {
    pub fn worker(program: PathBuf) -> Self {
        Self { program, prefix: vec![WORKER.into()] }
    }

    pub fn program(program: PathBuf) -> Self {
        Self { program, prefix: Vec::new() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

fn read(placement: &Placement) -> Vec<dataset::Instance> {
    let Some(view) = crate::catalogue::find(&placement.view) else { return Vec::new() };
    let sources = crate::catalogue::options(view, &placement.options).ok().and_then(|options| view.sources(&options).ok()).unwrap_or_default();
    let mut sources = sources.into_iter();
    sources.next().into_iter().chain(sources.take_while(|instance| matches!(instance.descriptor.shape, dataset::Shape::Table | dataset::Shape::Series))).collect()
}

fn default(instance: &dataset::Instance) -> bool {
    instance.params == instance.descriptor.defaults()
}

pub fn wants<'a>(shown: impl IntoIterator<Item = &'a Placement>, elsewhere: impl IntoIterator<Item = &'a Placement>) -> Wants {
    let mut wants = Wants::default();
    for (placement, on_shown) in shown.into_iter().map(|placement| (placement, true)).chain(elsewhere.into_iter().map(|placement| (placement, false))) {
        for instance in read(placement).into_iter().filter(|instance| !crate::io::live(instance)) {
            let label = instance.to_string();
            if on_shown && !wants.first.contains(&label) {
                wants.first.push(label.clone());
            }
            if !default(&instance) {
                wants.also.insert(label);
            }
        }
    }
    wants
}

pub fn planned(instance: &dataset::Instance) -> impl Fn(&Wants) -> bool + '_ {
    let label = instance.to_string();
    move |wants: &Wants| default(instance) || wants.also.contains(&label)
}

pub fn workers() -> usize {
    std::thread::available_parallelism().map_or(1, |cores| cores.get().saturating_sub(1).max(1))
}

pub fn order(baker: &Baker, recording: &Path, branch: u64, from: Option<i32>, cache: &Path, content_cache: &Path, joins: &BTreeMap<u64, u64>, wants: &Wants) -> Order {
    let mut args = baker.prefix.clone();
    args.extend([recording.into(), "--cache".into(), cache.into(), "--branch".into(), branch.to_string().into(), "--content-cache".into(), content_cache.into(), "--workers".into(), workers().to_string().into(), "--not-live".into()]);
    if let Some(hour) = from {
        args.extend(["--from".into(), hour.to_string().into()]);
    }
    for (segment, parent) in joins {
        args.extend(["--join".into(), format!("{segment}:{parent}").into()]);
    }
    for first in &wants.first {
        args.extend(["--first".into(), first.into()]);
    }
    for also in &wants.also {
        args.extend(["--also".into(), also.into()]);
    }
    Order { program: baker.program.clone(), args }
}

pub fn joins(chosen: &app_state::session::Joins) -> Result<BTreeMap<u64, u64>, String> {
    chosen
        .iter()
        .map(|(segment, parent)| match (segment.parse::<u64>(), parent.parse::<u64>()) {
            (Ok(segment), Ok(parent)) => Ok((segment, parent)),
            _ => Err(format!("The saved history choice {segment} → {parent} names a history this recording cannot hold.")),
        })
        .collect()
}

pub fn part(damage: &dashboard_engine::Damage) -> Part {
    let instance = &damage.instance;
    Part { dataset: instance.name().to_owned(), params: instance.params.iter().map(|(name, value)| (name.to_owned(), value.to_owned())).collect(), first: damage.chunk.first(), last: damage.chunk.last() }
}

pub fn damage(part: &Part) -> Result<dashboard_engine::Damage, String> {
    let descriptor = ::catalogue::dataset(&part.dataset).ok_or_else(|| format!("No dataset is named {}.", part.dataset))?.descriptor();
    let params = descriptor.params(part.params.iter().map(|(name, value)| (name.as_str(), value.as_str()))).map_err(|error| error.to_string())?;
    let chunk = timeline::Span::new(part.first, part.last).ok_or_else(|| format!("Hours {} to {} are not a span.", part.first, part.last))?;
    Ok(dashboard_engine::Damage { instance: descriptor.instance(params), chunk })
}

#[derive(Clone)]
pub struct Exits {
    sender: Sender<(Token, Exit)>,
    wake: Arc<dyn Fn() + Send + Sync>,
    cpu: Arc<std::sync::Mutex<Vec<crate::measure::ProcessCpu>>>,
}

pub fn start(token: Token, order: &Order, exits: Exits) -> Result<Tied, String> {
    off_frame();
    let mut command = Command::new(&order.program);
    command.args(&order.args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let (tied, waiting) = platform::child::spawn(&mut command, true).map_err(|error| format!("{NOT_STARTED}: {error}"))?;
    dashboard_base::stamps::mark("bake child spawned");
    exits.cpu.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(crate::measure::ProcessCpu::open(tied.pid()));
    std::thread::Builder::new()
        .name(format!("battleplan bake {}", tied.pid()))
        .spawn(move || {
            let code = waiting.wait().ok().flatten();
            if exits.sender.send((token, Exit { code })).is_ok() {
                (exits.wake)();
            }
        })
        .map_err(|error| format!("Couldn’t watch the background bake: {error}"))?;
    Ok(tied)
}

pub struct Children {
    held: BTreeMap<Token, Tied>,
    stopped: BTreeSet<Token>,
    ended: BTreeSet<Token>,
    exits: Receiver<(Token, Exit)>,
    sender: Exits,
}

pub const BAKE_WAIT: Duration = Duration::from_secs(120);

impl Children {
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (sender, exits) = mpsc::channel();
        Self { held: BTreeMap::new(), stopped: BTreeSet::new(), ended: BTreeSet::new(), exits, sender: Exits { sender, wake, cpu: Arc::default() } }
    }

    pub fn memory(&self) -> (u64, u64, usize) {
        let held = self.sender.cpu.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        held.iter().filter_map(crate::measure::ProcessCpu::memory).fold((0, 0, 0), |(private, peak, count), sample| (private + sample.memory.private, peak.max(sample.memory.peak_private), count + 1))
    }

    pub fn cpu_ns(&self) -> Option<u64> {
        self.sender.cpu.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().map(crate::measure::ProcessCpu::cpu_ns).sum()
    }

    pub fn exits(&self) -> Exits {
        self.sender.clone()
    }

    pub fn adopt(&mut self, token: Token, tied: Tied) {
        if !self.ended.remove(&token) {
            self.held.insert(token, tied);
        }
    }

    pub fn forget(&mut self, token: Token) {
        self.held.remove(&token);
        self.stopped.remove(&token);
    }

    pub fn stop(&mut self, token: Token) {
        if let Some(tied) = self.held.get(&token) {
            tied.stop();
            self.stopped.insert(token);
        }
    }

    fn ended(&mut self, token: Token) {
        self.stopped.remove(&token);
        if self.held.remove(&token).is_none() {
            self.ended.insert(token);
        }
    }

    pub fn exited(&mut self) -> Vec<(Token, Exit)> {
        let out: Vec<(Token, Exit)> = self.exits.try_iter().collect();
        for (token, _) in &out {
            self.ended(*token);
        }
        out
    }

    fn wait_for(&mut self, bound: Duration, done: impl Fn(&Self) -> bool) -> Vec<(Token, Exit)> {
        off_frame();
        let until = Instant::now() + bound;
        let mut out = self.exited();
        while !done(self) {
            match self.exits.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok((token, exit)) => {
                    self.ended(token);
                    out.push((token, exit));
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
        }
        out
    }

    pub fn settle(&mut self) -> Vec<(Token, Exit)> {
        self.wait_for(Duration::from_secs_f64(STOP_SECONDS), |children| children.stopped.is_empty())
    }

    pub fn finished(&mut self) -> Vec<(Token, Exit)> {
        self.wait_for(BAKE_WAIT, |children| children.held.is_empty())
    }

    pub fn close(&mut self) {
        let tokens: Vec<Token> = self.held.keys().copied().collect();
        for token in tokens {
            self.stop(token);
        }
        self.wait_for(Duration::from_secs_f64(STOP_SECONDS), |children| children.held.is_empty());
        self.held.clear();
        self.stopped.clear();
    }

    pub fn held(&self) -> usize {
        self.held.len()
    }
}

impl Drop for Children {
    fn drop(&mut self) {
        self.held.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(raw: u64) -> Token {
        let mut mint = app_state::machine::Mint::default();
        (1..=raw).map(|_| mint.next()).last().unwrap_or_else(|| mint.next())
    }

    fn lingering() -> Order {
        if cfg!(windows) {
            let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_default();
            Order { program: root.join("System32").join("PING.EXE"), args: ["-n", "60", "127.0.0.1"].map(OsString::from).into() }
        } else {
            Order { program: PathBuf::from("/bin/sleep"), args: vec!["60".into()] }
        }
    }

    #[test]
    fn a_damaged_part_of_every_registered_dataset_is_identified_for_repair() {
        let chunk = timeline::Span::new(0, 47).unwrap();
        for registration in ::catalogue::datasets() {
            let descriptor = registration.descriptor();
            let reported = dashboard_engine::Damage { instance: descriptor.instance(descriptor.defaults()), chunk };
            assert_eq!(damage(&part(&reported)), Ok(reported.clone()), "{} is read by the store, so its damage can be repaired", descriptor.name);
        }
    }

    #[test]
    fn a_stop_returns_at_once_and_its_exit_arrives_as_a_reply() {
        let mut children = Children::new(Arc::new(|| {}));
        let token = token(7);
        let tied = start(token, &lingering(), children.exits()).expect("the stand-in bake starts");
        children.adopt(token, tied);
        children.stop(token);
        assert_eq!(children.held(), 1, "the stop asked; the child is held until its exit is seen");
        let exits = children.settle();
        assert_eq!(exits.iter().map(|(token, _)| *token).collect::<Vec<_>>(), vec![token], "the stopped child's exit arrives with its own token");
        assert_eq!(children.held(), 0);
    }

    #[test]
    fn an_exit_seen_before_its_spawn_reply_is_not_held_afterwards() {
        let mut children = Children::new(Arc::new(|| {}));
        let token = token(8);
        let tied = start(token, &lingering(), children.exits()).expect("the stand-in bake starts");
        tied.stop();
        let exits = children.wait_for(Duration::from_secs_f64(STOP_SECONDS), |children| children.ended.contains(&token));
        assert_eq!(exits.len(), 1, "the exit came first");
        children.adopt(token, tied);
        assert_eq!(children.held(), 0, "a child already gone is not held when its spawn reply comes");
    }

    #[test]
    fn closing_ends_every_child_it_holds() {
        let mut children = Children::new(Arc::new(|| {}));
        for raw in [1, 2] {
            let token = token(raw);
            let tied = start(token, &lingering(), children.exits()).expect("the stand-in bake starts");
            children.adopt(token, tied);
        }
        children.close();
        assert_eq!(children.held(), 0);
    }

    #[test]
    fn the_bake_is_asked_for_the_shown_branch_into_the_app_s_own_cache() {
        let root = std::env::temp_dir();
        let (exe, recording, cache, content) = (root.join("battleplan-absent.exe"), root.join("r.battleplan"), root.join("data"), root.join("viewer"));
        let workers = workers().to_string();
        let rest: Vec<OsString> = [recording.as_os_str(), "--cache".as_ref(), cache.as_os_str(), "--branch".as_ref(), "7".as_ref(), "--content-cache".as_ref(), content.as_os_str(), "--workers".as_ref(), workers.as_ref(), "--not-live".as_ref(), "--from".as_ref(), "40".as_ref(), "--join".as_ref(), "3:2".as_ref()].into_iter().map(OsString::from).collect();
        let worker = order(&Baker::worker(exe.clone()), &recording, 7, Some(40), &cache, &content, &[(3, 2)].into(), &Wants::default());
        let mut expected = vec![OsString::from(WORKER)];
        expected.extend(rest.iter().cloned());
        assert_eq!(worker, Order { program: exe.clone(), args: expected });
        let stand_in = order(&Baker::program(exe.clone()), &recording, 7, Some(40), &cache, &content, &[(3, 2)].into(), &Wants::default());
        assert_eq!(stand_in, Order { program: exe, args: rest });
        let children = Children::new(Arc::new(|| {}));
        let Err(why) = start(token(1), &worker, children.exits()) else {
            panic!("an absent program cannot start");
        };
        let prefix = format!("{NOT_STARTED}: ");
        let detail = why.strip_prefix(&prefix).unwrap_or_else(|| panic!("an unstartable bake names the OS refusal, got: {why}"));
        assert!(!detail.trim().is_empty(), "the OS reason is named: {why}");
    }

    #[test]
    fn the_bake_is_asked_only_for_what_the_live_path_cannot_serve() {
        let baked: Vec<&str> = bake_app::cli::not_live(::catalogue::datasets().collect()).into_iter().map(dataset::Registration::name).collect();
        let (mut reads, mut live, mut placements, mut prepared) = (0usize, 0usize, Vec::new(), Vec::new());
        for (id, view) in (1u32..).zip(::catalogue::views()) {
            let Ok(options) = crate::catalogue::options(view, &BTreeMap::new()) else { continue };
            let Ok(sources) = view.sources(&options) else { continue };
            let windowed = view.program.trailing(&options).is_some();
            for (at, instance) in sources.iter().enumerate() {
                assert!(::catalogue::dataset(instance.name()).is_some(), "{} reads {instance}, which is registered", view.view);
                let request = dashboard_engine::Request { source: 0, hour: 0, generation: 0, serial: 0, window: (at == 0 && windowed).then_some(views::Scope { trailing: None, px: 1, zoom: None, log: None }) };
                reads += 1;
                if dashboard_engine::live::serves(::catalogue::dataset, ::catalogue::recorded_series, instance, &request) {
                    live += 1;
                } else {
                    assert!(baked.contains(&instance.name()), "the {} {} view reads {instance} in a way the live path cannot serve, so the bake plans it", view.kind, view.view);
                    prepared.push(format!("{}/{} ({instance})", view.kind, view.view));
                }
            }
            placements.push(crate::catalogue::build().placement(&crate::catalogue::view_ref(view), app_state::layout::PlacementId(id), None).expect("a catalogued view places"));
        }
        let wants = wants(&placements, &[]);
        for instance in placements.iter().flat_map(read) {
            let asked = wants.first.contains(&instance.to_string());
            assert_eq!(asked, !crate::io::live(&instance), "{instance} is asked of the bake exactly when some read of it is not served live");
            let planned = baked.contains(&instance.name());
            assert_eq!(planned, !crate::io::live(&instance), "{instance} is planned by the bake exactly when some read of it is not served live");
        }
        assert!(live > 0, "some catalogued reads are served live");
        let holders = dataset::holders::HOLDERS.instance(dataset::holders::HOLDERS.defaults());
        assert!(crate::io::live(&holders) && !baked.contains(&holders.name()), "who held each slot is read from the recording at the hour, never waited for from the bake");
        eprintln!("catalogued reads served live: {live} of {reads}");
        eprintln!("reads still on the prepared path:\n{}", prepared.join("\n"));
        let order = order(&Baker::worker(std::env::temp_dir().join("battleplan.exe")), &std::env::temp_dir().join("r.battleplan"), 7, None, &std::env::temp_dir(), &std::env::temp_dir(), &BTreeMap::new(), &wants);
        assert!(order.args.iter().any(|arg| arg == "--not-live"), "the bake is told to leave out what the app reads live");
    }

    fn placed(kind: &str, view: &str, id: u32, count_for: Option<&str>) -> Placement {
        let view = app_state::layout::ViewRef { kind: kind.into(), view: view.into() };
        let mut placement = crate::catalogue::build().placement(&view, app_state::layout::PlacementId(id), None).expect("the view is in the catalogue");
        if let Some(choice) = count_for {
            placement.options.insert("countFor".into(), app_state::layout::OptionValue::Choice(choice.into()));
        }
        placement
    }

    fn after(args: &[OsString], flag: &str) -> Vec<String> {
        args.windows(2).filter(|pair| pair[0] == flag).map(|pair| pair[1].to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn the_bake_is_asked_for_every_default_and_each_placed_instance_with_the_shown_page_first() {
        let shown = [placed("factories", "race", 1, None), placed("army-size", "race", 2, Some("host")), placed("army-size", "mix", 3, Some("host"))];
        let elsewhere = [placed("army-size", "table", 4, None), placed("army-size", "lines", 5, None)];
        let wants = wants(&shown, &elsewhere);
        assert_eq!(wants.first, ["world.factories", "land.army?count=host&parts=none"], "the shown page's instances, in placement order, each once");
        assert_eq!(wants.also, BTreeSet::from(["land.army?count=host&parts=none".to_owned()]), "only placed instances that no default run bakes are added");
        let root = std::env::temp_dir();
        let asked = order(&Baker::worker(root.join("battleplan.exe")), &root.join("r.battleplan"), 7, None, &root.join("data"), &root.join("viewer"), &BTreeMap::new(), &wants);
        assert_eq!(after(&asked.args, "--first"), wants.first, "the bake folds the shown page's instances over every chunk before the rest");
        assert_eq!(after(&asked.args, "--also"), ["land.army?count=host&parts=none"], "a placed instance no default run bakes is named beside the defaults, shown first or not");
        assert!(after(&asked.args, "--dataset").is_empty(), "no instance is named alone, so the bake plans every default beside these and its run is full");

        let elsewhere = [placed("army-size", "race", 6, Some("host"))];
        let wants = self::wants(&shown[..1], &elsewhere);
        assert_eq!((wants.first.clone(), wants.also.clone()), (vec!["world.factories".to_owned()], BTreeSet::from(["land.army?count=host&parts=none".to_owned()])), "an instance placed on another page is baked too, after the shown page");
        let asked = order(&Baker::worker(root.join("battleplan.exe")), &root.join("r.battleplan"), 7, None, &root.join("data"), &root.join("viewer"), &BTreeMap::new(), &wants);
        assert_eq!(after(&asked.args, "--also"), ["land.army?count=host&parts=none"]);

        let mut navy = placed("generals", "default", 7, None);
        navy.options.insert("leaders".into(), app_state::layout::OptionValue::Choice("navy".into()));
        let admirals = self::wants(&[], &[navy, placed("generals", "default", 8, None)]);
        let leaders = ::catalogue::dataset("land.leaders").expect("leaders are registered").descriptor();
        assert!(crate::io::live(&leaders.instance(leaders.defaults())), "leaders at an hour are read live");
        assert!(admirals.also.is_empty() && admirals.first.is_empty(), "a view whose every read is served live asks nothing of the bake, at any parameter: {admirals:?}");
        let tension = self::wants(&[placed("world-tension", "tension", 9, None)], &[]);
        assert!(!tension.first.iter().any(|label| label.starts_with("world.threat-events")), "the log beside a chart is read only through a new-format recording's reader, so an older recording's bake is never asked for it first: {tension:?}");
        let stability = self::wants(&[placed("stability", "default", 10, None)], &[]);
        assert!(
            !stability.first.iter().any(|label| ["politics.feed", "politics.ideas", "wars.faction-history", "politics.idea-names", "politics.focus"].iter().any(|name| label.starts_with(name))),
            "a table read after the log or history beside a chart serves only its markers, so an older recording's bake is never asked for it first either: {stability:?}"
        );
    }
}
