pub mod host;
pub mod ops;
pub mod reach;
pub mod simulator;
pub mod widgets;
pub mod window;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use app_agent::registry::{self, Runs};
use app_agent::request::{self, Asked, Request, Topic};
use app_agent::sessions::{self, Standing};
use app_agent::{Failure, Reply, Warning};
use serde_json::{Value, json};

use crate::data;

pub const STARTUP: Duration = Duration::from_secs(120);
pub const WAIT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(5);
pub const CLI_NAME: &str = "battleplan-cli";

type StartedSessions = Mutex<BTreeMap<String, sessions::Record>>;

pub struct Ctx<'a> {
    pub progress: &'a (dyn Fn(Value) + Sync),
    pub cancel: &'a Arc<AtomicBool>,
    pub local: Option<&'a mut dyn ops::App>,
    pub started: Option<&'a StartedSessions>,
}

pub(crate) fn build_id() -> String {
    let stamp = std::env::current_exe().ok().and_then(|exe| std::fs::metadata(exe).ok()).and_then(|meta| meta.modified().ok()).and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |at| at.as_secs());
    format!("{}+{stamp}", app_update::current_version())
}

pub(crate) fn user_folders(data: Option<&Path>) -> platform::Folders {
    match data {
        Some(data) => platform::Folders::under(data, data),
        None => platform::Folders::from_env(),
    }
}

fn cancelled() -> Failure {
    Failure::failed("request.cancelled", "The request was cancelled.")
}

fn session_request(wire: &Value, waited: Duration, cancel: &AtomicBool) -> Result<Request, Failure> {
    if cancel.load(Ordering::Acquire) {
        return Err(cancelled());
    }
    if waited > Duration::from_secs(wire["wait"].as_u64().unwrap_or(WAIT.as_secs())) {
        return Err(Failure::busy("session.busy", format!("The session was busy for {} seconds before it reached this request.", waited.as_secs())).hint("Try again, or start another session."));
    }
    let request = Request::from_wire(wire)?;
    if request.command.runs == Runs::Here {
        return Err(Failure::usage("args.invalid", "This command cannot run in a session."));
    }
    Ok(request)
}

pub fn execute(request: &Request, ctx: &mut Ctx<'_>) -> Reply {
    let command = request.command;
    if ctx.cancel.load(Ordering::Acquire) {
        return Reply::failed(cancelled());
    }
    if ctx.local.is_none() && (command.runs == Runs::App || (command.runs == Runs::SessionOptional && request.session().is_some())) {
        return app_route(request, ctx);
    }
    let snapshot = ctx.local.as_deref().map(|app| SessionSnapshot::for_request(request, app.view())).unwrap_or_default();
    execute_here(request, ctx, snapshot)
}

#[derive(Default)]
struct SessionSnapshot {
    data: Option<crate::publish::Protection>,
    media: Option<crate::export::SessionProfile>,
}

impl SessionSnapshot {
    fn for_request(request: &Request, shell: &crate::shell::Shell) -> Self {
        match request.command.name {
            "data read" | "data export" => Self { data: Some(shell.export_protection()), media: None },
            "render" | "export" => Self { data: None, media: Some(shell.export_profile()) },
            _ => Self::default(),
        }
    }
}

pub(crate) fn resolved_install_dirs(data: Option<&Path>) -> (PathBuf, PathBuf) {
    let folders = user_folders(data);
    let mut game = None;
    let mut user = None;
    if let Ok(settings) = settings_of(&folders) {
        game = settings.folders.game;
        user = settings.folders.user;
    }
    if data.is_none() && (game.is_none() || user.is_none()) {
        let detected = crate::detect::detect_folders(folders.config().ok().as_deref());
        if game.is_none() {
            game = detected.game;
        }
        if user.is_none() {
            user = detected.user;
        }
    }
    (game.unwrap_or_default(), user.unwrap_or_default())
}

fn with_users_content<T>(request: &Request, work: impl FnOnce() -> T) -> T {
    let (game, user) = resolved_install_dirs(request.data.as_deref());
    content_reader_layers::with_install_dirs(game, user, || {
        content_reader_layers::set_hash_cache_dir(content_cache_for(request).unwrap_or_default());
        work()
    })
}

fn content_cache_for(request: &Request) -> Option<PathBuf> {
    let (mut protection, _) = protected_roots(request.data.as_deref()).ok()?;
    let (game, user) = content_reader_layers::install_dirs();
    protection.folders.extend([game, user]);
    let cache = cache_root_for(request)?.parent()?.to_owned();
    crate::publish::data_inside(&cache, &protection).is_ok().then_some(cache)
}

fn execute_here(request: &Request, ctx: &mut Ctx<'_>, snapshot: SessionSnapshot) -> Reply {
    let command = request.command;
    if ctx.local.is_none()
        && matches!(
            command.name,
            "recording info" | "recording branches" | "data read" | "data export" | "dev widgets" | "simulator setup" | "simulator run" | "simulator search" | "simulator catalogue"
        )
    {
        return with_users_content(request, || dispatch_here(request, ctx, snapshot));
    }
    dispatch_here(request, ctx, snapshot)
}

fn dispatch_here(request: &Request, ctx: &mut Ctx<'_>, snapshot: SessionSnapshot) -> Reply {
    let command = request.command;
    let result = match command.name {
        "schema" => schema(request),
        "library list" => library_list(request),
        "simulator catalogue" => simulator::catalogue(request),
        "simulator run" => simulator::run(request),
        "simulator search" => simulator::search(request),
        "simulator setup" => simulator::setup(request),
        "recording info" | "recording branches" => return recording_details(request).unwrap_or_else(Reply::failed),
        "data datasets" => Ok(data::datasets(request.str("match"), request.str("kind"))),
        "data describe" => data::describe(request.str("dataset").unwrap_or_default()),
        "data read" | "data export" => return data_run(request, ctx, app_agent::channel::LONGEST_FRAME, snapshot.data),
        "render" | "export" => return export_command(request, ctx, snapshot.media),
        "session start" => session_start(request, ctx),
        "session list" => return session_list(request).unwrap_or_else(Reply::failed),
        "session stop" => session_stop(request),
        name if name.starts_with("record ") => return record(request, ctx.cancel),
        "dev widgets" => return widgets::run(request, ctx),
        name if name.starts_with("dev ") && command.runs != Runs::App => return dev_child(request, ctx.cancel),
        _ if command.runs == Runs::App => match ctx.local.as_deref_mut() {
            Some(app) => return app.run(request, ctx.cancel),
            None => Err(Failure::internal("an app command reached a process without an app")),
        },
        other => Err(Failure::internal(format!("{other} has no executor"))),
    };
    match result {
        Ok(value) => Reply::ok(value),
        Err(failure) => Reply::failed(failure),
    }
}

fn schema(request: &Request) -> Result<Value, Failure> {
    let names = request.list("command");
    let only = request::resolve_schema_names(&names)?;
    Ok(request::document(&build_id(), &only))
}

fn modified(path: &Path) -> Option<String> {
    std::fs::metadata(path).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|at| sessions::iso(at.as_secs()))
}

use crate::io::{settings_of, shared_folders};

fn library_folder(request: &Request) -> Result<PathBuf, Failure> {
    if let Some(folder) = request.path("folder") {
        return Ok(folder);
    }
    let unreadable = |error: std::io::Error| Failure::failed("library.unreadable", error.to_string());
    let store = replay_settings::shared_folders::Store::in_folders(&user_folders(request.data.as_deref())).map_err(unreadable)?;
    let folder = store.effective_recordings(&store.peek().map_err(unreadable)?);
    if folder.is_dir() { Ok(folder) } else { Err(Failure::unavailable("library.noFolder", format!("The library folder {} doesn't exist.", folder.display())).hint("Give the folder with --folder.")) }
}

fn limit(request: &Request, default: usize) -> usize {
    request.int("limit").map_or(default, |limit| usize::try_from(limit).unwrap_or(default))
}

fn library_list(request: &Request) -> Result<Value, Failure> {
    let folder = library_folder(request)?;
    let entries = crate::library::entries_of(&folder).map_err(|why| Failure::failed("library.unreadable", why))?;
    let after = data::cursor(request.str("after"))?;
    let take = limit(request, 100);
    let end = if take == 0 { entries.len() } else { after.saturating_add(take).min(entries.len()) };
    let listed: Vec<Value> = entries
        .iter()
        .skip(after)
        .take(end.saturating_sub(after))
        .map(|entry| {
            let mut out = json!({ "path": entry.path, "name": entry.name, "id": entry.id.0, "bytes": std::fs::metadata(&entry.path).map_or(0, |meta| meta.len()), "modified": modified(&entry.path) });
            if let Some(why) = &entry.unread {
                out["unread"] = json!(why);
            }
            out
        })
        .collect();
    let mut out = json!({ "folder": folder, "recordings": listed, "truncated": end < entries.len() });
    if end < entries.len() {
        out["next"] = json!(format!("r{end}"));
    }
    Ok(out)
}

fn joins(request: &Request) -> Result<BTreeMap<u64, u64>, Failure> {
    data::joins(&request.list("join"))
}

fn recording_of(request: &Request) -> Result<PathBuf, Failure> {
    data::recording_path(request.path("recording").ok_or_else(|| Failure::usage("args.missing", "A recording is needed."))?)
}

fn cache_root_for(request: &Request) -> Option<PathBuf> {
    if request.data.is_none()
        && std::env::var_os(recorder_forms::local_cache::FORM_CACHE_ENV).is_some_and(|v| !v.is_empty())
    {
        return None;
    }
    let folders = user_folders(request.data.as_deref());
    dashboard_core::config::Config::content_cache_dir_in(&folders).ok().map(|dir| dir.join("form-cache"))
}

fn recording_details(request: &Request) -> Result<Reply, Failure> {
    let path = recording_of(request)?;
    let cache_root = cache_root_for(request);
    let viewed = recorder_forms::recorded::open_immediate(&path, replay::campaign::recorded::Threads::Global, cache_root.as_deref()).map_err(|error| data::open_failure(&path, &error.to_string(), data::Unopened::of(&error)))?;
    let result = if request.command.name == "recording info" {
        recording_info(request, &path, &viewed.recorded, &viewed.views)
    } else {
        recording_branches(request, &path, &viewed.recorded)
    };
    let mut reply = result.map_or_else(Reply::failed, Reply::ok);
    reply.warnings.extend(data::reader::damage_warning(&viewed.recorded));
    Ok(reply)
}

fn recording_info(request: &Request, path: &Path, recorded: &replay::campaign::recorded::Recorded, views: &recorder_forms::recorded::Views) -> Result<Value, Failure> {
    let reader = recorded.reader();
    let choices = data::reader::chosen(&reader.branches().runs, &BTreeMap::new()).unwrap_or_default();
    let lines = data::reader::lines(reader, &choices).map_err(|why| data::open_failure(path, &why, data::Unopened::Unreadable))?;
    let main = data::reader::main_of(&reader.branches().runs, &lines);
    let span = lines.iter().find(|(id, _)| Some(*id) == main).and_then(|(_, line)| Some((line.stretches.first()?.first, line.stretches.last()?.last)));
    let identity = &recorded.identity;
    let mut out = json!({
        "path": path,
        "bytes": std::fs::metadata(path).map_or(0, |meta| meta.len()),
        "format": recorded.format.version(),
        "revision": recorded.revision().number,
        "campaign": { "id": String::from_utf8_lossy(&recorded.campaign_id) },
        "game": { "build": identity.game_version, "language": identity.language },
        "modStack": identity.mods.iter().map(|m| json!({ "id": m.id, "name": m.display_name, "version": m.declared_version })).collect::<Vec<_>>(),
        "dlc": identity.dlc.iter().map(|d| d.id.clone()).collect::<Vec<_>>(),
        "captureMode": format!("{:?}", recorded.capture_mode).to_lowercase(),
        "sessions": recorded.sessions.iter().map(|session| json!({ "id": session.id, "build": session.identity.game_version })).collect::<Vec<_>>(),
        "span": span.map(|(first, last)| json!({ "first": data::time(first), "last": data::time(last) })),
        "branches": lines.len(),
        "mainBranch": main,
        "contentVerified": recorded.content_verified(),
        "contentWithheld": recording_facts::partly_withheld(&recorded.identity, recorded.sessions.iter().map(|session| &session.identity)),
        "analytics": analytics(views),
    });
    let fields = request.list("fields");
    if !fields.is_empty()
        && let Some(object) = out.as_object_mut()
    {
        object.retain(|key, _| fields.iter().any(|field| field == key));
    }
    Ok(out)
}

fn analytics(views: &recorder_forms::recorded::Views) -> Value {
    use app_details::native::{ANALYTICS_NOT_UPDATED, ANALYTICS_STALE, ANALYTICS_STILL_RECORDING, ANALYTICS_THIS_SESSION, ANALYTICS_UPDATING};
    use recorder_forms::recorded::Views;
    match views {
        Views::Current => json!({ "state": "current" }),
        Views::Updating => json!({ "state": "updating", "reason": ANALYTICS_UPDATING }),
        Views::Stale { stale_groups, total_groups } => json!({ "state": "stale", "staleGroups": stale_groups, "totalGroups": total_groups, "reason": ANALYTICS_STALE }),
        Views::ThisSession => json!({ "state": "thisSessionOnly", "reason": ANALYTICS_THIS_SESSION }),
        Views::StillRecording => json!({ "state": "stillRecording", "reason": ANALYTICS_STILL_RECORDING }),
        Views::NotUpdated(error) => json!({ "state": "notUpdated", "reason": ANALYTICS_NOT_UPDATED, "error": error }),
    }
}

const LOAD_GAP: &str = "The game wasn't recorded between these hours (a load, a new session or a jump in time).";

fn recording_branches(request: &Request, path: &Path, recorded: &replay::campaign::recorded::Recorded) -> Result<Value, Failure> {
    let reader = recorded.reader();
    let runs = &reader.branches().runs;
    let choices = data::reader::chosen(runs, &joins(request)?).map_err(|why| Failure::usage("join.invalid", why).hint("Use the child and parent run ids listed under joins."))?;
    let lines = data::reader::lines(reader, &choices).map_err(|why| data::open_failure(path, &why, data::Unopened::Unreadable))?;
    let main = data::reader::main_of(runs, &lines);
    let span_of = |run: recording::RunId| runs.iter().find(|held| held.id == run).map(|held| json!({ "first": data::time(held.first), "last": data::time(held.last) }));
    let mut reasons = app_agent::envelope::Reasons::default();
    let branches: Vec<Value> = lines
        .iter()
        .map(|(id, line)| {
            let stretches = &line.stretches;
            let gaps: Vec<Value> = stretches.windows(2).filter(|pair| pair[0].last + 1 <= pair[1].first - 1).map(|pair| json!({ "first": data::time(pair[0].last + 1), "last": data::time(pair[1].first - 1), "reason": reasons.index(LOAD_GAP) })).collect();
            let joins: Vec<Value> = line
                .joins
                .iter()
                .map(|join| {
                    let run = runs.iter().find(|run| run.id == join.child);
                    let evidence = match choices.parents.get(&join.child) {
                        Some(_) => "chosen".to_owned(),
                        None => run.and_then(|run| run.parent).map_or("unrecorded".to_owned(), |parent| format!("{:?}", parent.evidence).to_lowercase()),
                    };
                    let candidates: Vec<Value> = run.map(|run| run.candidates.iter().filter_map(|candidate| span_of(candidate.run).map(|span| json!({ "run": candidate.run.0, "span": span }))).collect()).unwrap_or_default();
                    json!({ "child": join.child.0, "parent": join.parent.0, "at": data::time(join.hour), "evidence": evidence, "candidates": candidates })
                })
                .collect();
            json!({
                "number": id,
                "main": Some(*id) == main,
                "start": data::time(stretches[0].first),
                "end": data::time(stretches[stretches.len() - 1].last),
                "recordedHours": stretches.iter().map(|stretch| i64::from(stretch.last - stretch.first + 1)).sum::<i64>(),
                "joins": joins,
                "gaps": gaps,
            })
        })
        .collect();
    Ok(json!({ "main": main, "branches": branches, "reasons": reasons.into_json() }))
}

pub(super) struct Ancestry {
    pub asked: BTreeMap<u64, u64>,
    pub held: Option<app_state::session::Joins>,
    pub notes: app_state::session::CampaignNotes,
}

impl Ancestry {
    fn of(self, recorded: &replay::campaign::recorded::Recorded) -> BTreeMap<u64, u64> {
        use app_details::native::{campaign_of, origin};
        if !self.asked.is_empty() {
            return self.asked;
        }
        let numbers = |child: &str, parent: &str| Some((child.parse().ok()?, parent.parse().ok()?));
        if let Some(held) = self.held {
            return held.iter().filter_map(|(child, parent)| numbers(child, parent)).collect();
        }
        let Some(saved) = self.notes.of(&campaign_of(recorded)).filter(|saved| !saved.joins.is_empty()) else { return BTreeMap::new() };
        let origin = origin(recorded);
        let runs = &recorded.reader().branches().runs;
        let own = saved.joins.iter().filter_map(|(key, parent)| numbers(key.strip_prefix(origin.as_str())?.strip_prefix(':')?, parent));
        own.filter(|(child, parent)| data::reader::chosen(runs, &BTreeMap::from([(*child, *parent)])).is_ok()).collect()
    }
}

pub(super) fn history_to_open(path: &Path, ancestry: Ancestry, branch: Option<i64>, hour: Option<i32>) -> Result<Option<u64>, Failure> {
    let viewed = recorder_forms::recorded::open_immediate(path, replay::campaign::recorded::Threads::bounded(), None).map_err(|error| data::open_failure(path, &error.to_string(), data::Unopened::of(&error)))?;
    let reader = viewed.recorded.reader();
    let runs = &reader.branches().runs;
    let choices = data::reader::chosen(runs, &ancestry.of(&viewed.recorded)).map_err(|why| Failure::usage("join.invalid", why).hint("`recording branches` lists the history numbers."))?;
    let lines = data::reader::lines(reader, &choices).map_err(|why| data::open_failure(path, &why, data::Unopened::Unreadable))?;
    let asked = branch.map(|branch| u64::try_from(branch).unwrap_or(u64::MAX));
    let wanted = asked.or_else(|| hour.and_then(|_| data::reader::main_of(runs, &lines)));
    let held = lines.iter().find(|(id, _)| Some(*id) == wanted);
    if let (Some(branch), None) = (branch, held) {
        return Err(Failure::usage("branch.unknown", format!("The recording holds no history {branch}.")).hint("`recording branches` lists them."));
    }
    if let (Some(hour), Some((id, line))) = (hour, held)
        && let (Some(first), Some(last)) = (line.stretches.first(), line.stretches.last())
        && !(first.first..=last.last).contains(&hour)
    {
        return Err(data::outside(hour, *id, timeline::Span::new(first.first, last.last).expect("a recorded history has a valid span")));
    }
    Ok(wanted)
}

pub struct Readers {
    held: Vec<(ReaderKey, data::reader::Opened)>,
}

pub static READERS: LazyLock<Mutex<Readers>> = LazyLock::new(|| Mutex::new(Readers { held: Vec::new() }));
const KEPT_READERS: usize = 4;

fn when_of(request: &Request, key: &str) -> Result<Option<i32>, Failure> {
    request.str(key).map(data::when).transpose()
}

#[derive(PartialEq, Eq)]
struct ReaderKey {
    path: PathBuf,
    branch: Option<u64>,
    joins: BTreeMap<u64, u64>,
    show_hidden: bool,
    cache_root: Option<PathBuf>,
    install_dirs: (PathBuf, PathBuf),
}

struct PreparedData {
    instance: dataset::Instance,
    ask: data::Ask,
    page: data::PageAsk,
    head: data::Header,
    key: ReaderKey,
    opened: data::reader::Opened,
    out: Option<Output>,
}

fn refresh_guard(request: &Request, session: Option<&crate::publish::Protection>) -> recorder_forms::recorded::CanWriteIn {
    let data = request.data.clone();
    let session = session.cloned();
    Arc::new(move |folder| {
        let Ok((mut caller, extra)) = protected_roots(data.as_deref()) else { return false };
        caller.folders.extend(extra);
        caller.can_refresh_in(folder) && session.as_ref().is_none_or(|guard| guard.can_refresh_in(folder))
    })
}

fn prepare_data(request: &Request, ctx: &Ctx<'_>, session: Option<&crate::publish::Protection>, warnings: &mut Vec<Warning>) -> Result<PreparedData, Failure> {
    let path = recording_of(request)?;
    let params = request.pairs("param");
    let instance = data::instance(request.str("dataset").unwrap_or_default(), &params)?;
    let (from, to) = match (when_of(request, "hour")?, when_of(request, "from")?, when_of(request, "to")?) {
        (Some(hour), None, None) => (hour, hour),
        (None, Some(from), Some(to)) if from <= to => (from, to),
        (None, Some(from), Some(to)) => return Err(Failure::usage("args.invalid", format!("--from {from} comes after --to {to}."))),
        _ => return Err(Failure::usage("args.missing", "Give either --hour, or both --from and --to.").hint(format!("Example: `{CLI_NAME} {}`.", request.command.example))),
    };
    let every = request.int("every").map(|hours| u32::try_from(hours).unwrap_or(u32::MAX));
    let ask = data::Ask { from, to, every, columns: request.list("columns"), keys: request.list("keys"), sort: request.str("sort").map(str::to_owned), desc: request.flag("desc"), ..Default::default() };
    data::check_selection(&instance, &ask)?;
    let export = request.command.name == "data export";
    let out = if export { Some(check_out(request, &["json", "csv"], Some(&path))?) } else { None };
    let page = data::PageAsk {
        limit: if request.str("format") == Some("csv") { limit(request, 0) } else { limit(request, 200) },
        after: data::cursor(request.str("after"))?,
    };
    let branch = request.int("branch").map(|branch| u64::try_from(branch).unwrap_or(u64::MAX));
    let cache_root = cache_root_for(request);
    let key = ReaderKey {
        path,
        branch,
        joins: joins(request)?,
        show_hidden: request.flag("showHidden"),
        cache_root: cache_root.clone(),
        install_dirs: content_reader_layers::install_dirs(),
    };
    let path = &key.path;
    let held = {
        let mut readers = READERS.lock().unwrap_or_else(PoisonError::into_inner);
        readers.held.iter().position(|(held, _)| *held == key).map(|at| readers.held.remove(at).1)
    };
    let mut opened = match held.filter(|opened| {
        !opened.needs_refresh(&instance) && opened.reading.is_as_read() && replay::campaign::file::newest(path).is_ok_and(|current| current.saved == Some(opened.revision) && current.damaged_roots == 0)
    }) {
        Some(opened) => opened,
        None => {
            let replaced = Arc::default();
            let control = recorder_forms::recorded::OpenControl {
                cancel: Some(Arc::clone(ctx.cancel)),
                can_write_in: Some(refresh_guard(request, session)),
                replaced_in_place: Some(Arc::clone(&replaced)),
                cache_root,
                ..Default::default()
            };
            let asked = data::reader::Asked { instance: &instance, hours: [from, to], show_hidden: key.show_hidden };
            let opened = data::reader::open(path, branch, &key.joins, &asked, &control, &|| {
                (ctx.progress)(json!({ "what": "waiting", "reason": app_details::native::ANALYTICS_UPDATING }));
            });
            warnings.extend(data::refresh_warning(replaced.load(Ordering::Acquire)));
            opened.map_err(|unread| {
                if ctx.cancel.load(Ordering::Acquire) {
                    return cancelled();
                }
                match unread.cause {
                    data::reader::Cause::NoSuchBranch => Failure::usage("branch.unknown", unread.why).hint("`recording branches` lists the history numbers."),
                    data::reader::Cause::NoJoin => Failure::usage("join.invalid", unread.why),
                    data::reader::Cause::Recording(unopened) => data::open_failure(path, &unread.why, unopened),
                }
            })?
        }
    };
    warnings.extend(opened.damage.clone());
    if let Some(outside) = [from, to].into_iter().find(|hour| !(opened.span.first()..=opened.span.last()).contains(hour)).map(|hour| data::outside(hour, opened.branch, opened.span)) {
        return_reader(key, opened);
        return Err(outside);
    }
    let head = data::Header { recording: path.display().to_string(), branch: opened.branch, warnings: warnings.clone() };
    opened.reading.cancel = Some(Arc::clone(ctx.cancel));
    Ok(PreparedData { instance, ask, page, head, key, opened, out })
}

fn return_reader(key: ReaderKey, mut opened: data::reader::Opened) {
    if opened.damage.is_some() || opened.incomplete {
        return;
    }
    opened.reading.watch();
    opened.reading.cancel = None;
    let mut readers = READERS.lock().unwrap_or_else(PoisonError::into_inner);
    readers.held.insert(0, (key, opened));
    readers.held.truncate(KEPT_READERS);
}

fn data_run(request: &Request, ctx: &Ctx<'_>, reply_bytes: usize, protection: Option<crate::publish::Protection>) -> Reply {
    let mut warnings = Vec::new();
    let result = prepare_data(request, ctx, protection.as_ref(), &mut warnings).and_then(|mut prepared| {
        let result = match prepared.out.take() {
            Some(out) => export_data(request, ctx, &mut prepared, out, protection),
            None => read_data(request, ctx, &mut prepared, reply_bytes),
        };
        return_reader(prepared.key, prepared.opened);
        result.map_err(|failure| if ctx.cancel.load(Ordering::Acquire) { cancelled() } else { failure })
    });
    let mut reply = result.unwrap_or_else(Reply::failed);
    reply.warnings.extend(warnings);
    reply
}

impl PreparedData {
    fn stream(&mut self, csv: bool, page: data::PageAsk, out: &mut dyn Write, ctx: &Ctx<'_>) -> Result<data::StreamSummary, Failure> {
        let progress = |done: usize, of: usize| (ctx.progress)(json!({ "done": done, "of": of, "what": "hours" }));
        let streamed = if csv {
            data::stream_csv(&mut self.opened.reading, &self.instance, &self.ask, page, out, &progress)
        } else {
            data::stream_json(&mut self.opened.reading, &self.instance, &self.ask, &self.head, page, None, false, out, &progress)
        };
        if ctx.cancel.load(Ordering::Acquire) {
            return Err(cancelled());
        }
        streamed.map_err(data::StreamError::into_failure)
    }
}

fn export_data(request: &Request, ctx: &Ctx<'_>, prepared: &mut PreparedData, output: Output, session: Option<crate::publish::Protection>) -> Result<Reply, Failure> {
    use crate::publish::{MediaStage, Overwrite, Published};
    let mut protection = session.unwrap_or_default();
    protection.open.push(prepared.key.path.clone());
    let out = &output.protect(&mut protection)?;
    let csv = out.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("csv"));
    let overwrite = if request.flag("overwrite") { Overwrite::Confirmed } else { Overwrite::CreateOnly };
    let published = Published::default();
    published.set(protection);
    let stage = MediaStage::create(&published, out).map_err(|why| Failure::failed("write.failed", why))?;
    let write_error = |error: std::io::Error| Failure::failed("write.failed", error.to_string());
    let mut file = std::fs::OpenOptions::new().write(true).open(stage.path()).map_err(write_error)?;
    let summary = prepared.stream(csv, data::PageAsk::default(), &mut file, ctx)?;
    file.flush().map_err(write_error)?;
    let bytes = file.metadata().map_err(write_error)?.len();
    drop(file);
    let saved = stage.publish(&published, overwrite, ctx.cancel, |_| Ok(())).map_err(|why| {
        if overwrite == Overwrite::CreateOnly && out.exists() {
            already_exists(out)
        } else {
            Failure::failed("write.failed", why)
        }
    })?;
    let mut reply = Reply::ok(noting(json!({ "path": out, "bytes": bytes, "readings": summary.readings, "rows": summary.rows, "format": if csv { "csv" } else { "json" } }), &summary));
    if let Some(warning) = saved.warning {
        reply = reply.warn(Warning::new("export.warning", warning));
    }
    Ok(reply)
}

fn read_data(request: &Request, ctx: &Ctx<'_>, prepared: &mut PreparedData, reply_bytes: usize) -> Result<Reply, Failure> {
    let csv = request.str("format") == Some("csv");
    let page = prepared.page;
    if let Some(session) = request.session() {
        let mut blank = Reply::ok(if csv { json!({ "format": "csv", "csv": "" }) } else { json!("") });
        blank.session = Some(session.to_owned());
        blank.warnings.clone_from(&prepared.head.warnings);
        let overhead = serde_json::to_vec(&blank.into_envelope(request.command.name)).map_err(|e| Failure::internal(e.to_string()))?.len() - 2;
        let mut frame = app_agent::channel::Frame::new(reply_bytes.saturating_sub(overhead));
        let result = if csv {
            let mut escaped = JsonStringEscape { out: &mut frame, prefix: Some(b"\"") };
            prepared.stream(true, page, &mut escaped, ctx).and_then(|summary| frame.write_all(b"\"").map(|()| summary).map_err(|e| Failure::internal(e.to_string())))
        } else {
            prepared.stream(false, page, &mut frame, ctx)
        };
        if frame.exceeded() {
            return Err(app_agent::channel::reply_too_large());
        }
        let summary = result?;
        let value: Value = serde_json::from_slice(frame.bytes()).map_err(|e| Failure::internal(e.to_string()))?;
        if csv {
            return Ok(Reply::ok(noting(json!({ "format": "csv", "csv": value }), &summary)));
        }
        return Ok(Reply::ok(value));
    }
    if csv {
        let mut text = Vec::new();
        let summary = prepared.stream(true, page, &mut text, ctx)?;
        return Ok(Reply::ok(noting(json!({ "format": "csv", "csv": String::from_utf8_lossy(&text) }), &summary)));
    }
    let progress = |done: usize, of: usize| (ctx.progress)(json!({ "done": done, "of": of, "what": "hours" }));
    data::read_paged(&mut prepared.opened.reading, &prepared.instance, &prepared.ask, &prepared.head, page, &progress).map(Reply::ok)
}

fn noting(mut result: Value, summary: &data::StreamSummary) -> Value {
    if !summary.unmatched.is_empty() {
        result["unmatchedKeys"] = json!(summary.unmatched);
    }
    result
}

struct JsonStringEscape<'a, W: Write> {
    out: &'a mut W,
    prefix: Option<&'a [u8]>,
}

impl<W: Write> Write for JsonStringEscape<'_, W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Some(prefix) = self.prefix.take() {
            self.out.write_all(prefix)?;
        }
        let mut start = 0;
        for (at, &byte) in buf.iter().enumerate() {
            let escaped: Option<&[u8]> = match byte {
                b'"' => Some(b"\\\""),
                b'\\' => Some(b"\\\\"),
                b'\n' => Some(b"\\n"),
                b'\r' => Some(b"\\r"),
                b'\t' => Some(b"\\t"),
                8 => Some(b"\\b"),
                12 => Some(b"\\f"),
                0x00..=0x1f => None,
                _ => continue,
            };
            if start < at {
                self.out.write_all(&buf[start..at])?;
            }
            if let Some(escaped) = escaped {
                self.out.write_all(escaped)?;
            } else {
                write!(self.out, "\\u{byte:04x}")?;
            }
            start = at + 1;
        }
        if start < buf.len() {
            self.out.write_all(&buf[start..])?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

fn stream_cli_data_read(request: &Request, ctx: &Ctx<'_>) -> Option<u8> {
    if request.command.name != "data read" || request.session().is_some() {
        return None;
    }
    with_users_content(request, || stream_cli_data_read_scoped(request, ctx))
}

fn stream_cli_data_read_scoped(request: &Request, ctx: &Ctx<'_>) -> Option<u8> {
    let is_csv = request.str("format") == Some("csv");
    let mut warnings = Vec::new();
    let prepared = prepare_data(request, ctx, None, &mut warnings);
    let failed = |failure| {
        let mut reply = Reply::failed(failure);
        reply.warnings = warnings;
        let exit = reply.exit();
        print_reply(reply, request.command.name, request.pretty);
        exit
    };
    let mut prepared = match prepared {
        Ok(prepared) => prepared,
        Err(failure) => return Some(failed(failure)),
    };
    let page_ask = prepared.page;
    let progress = |done: usize, of: usize| (ctx.progress)(json!({ "done": done, "of": of, "what": "hours" }));
    let result = if is_csv {
        let mut out = std::io::BufWriter::with_capacity(64 << 10, std::io::stdout().lock());
        let mut prefix = prepared.head.stream_prefix(request.command.name);
        prefix.push_str("{\"format\":\"csv\",\"csv\":\"");
        let (res, wrote_prefix) = {
            let mut esc = JsonStringEscape { out: &mut out, prefix: Some(prefix.as_bytes()) };
            let res = data::stream_csv(&mut prepared.opened.reading, &prepared.instance, &prepared.ask, page_ask, &mut esc, &progress);
            (res, esc.prefix.is_none())
        };
        match res {
            Ok(summary) => {
                let unmatched = if summary.unmatched.is_empty() { String::new() } else { format!(",\"unmatchedKeys\":{}", json!(summary.unmatched)) };
                if let Err(error) = write!(out, "\"{unmatched}}}}}\n").and_then(|()| out.flush()) {
                    Err(data::StreamError::MidStream(Failure::failed("write.failed", error.to_string())))
                } else {
                    Ok(())
                }
            }
            Err(err) => {
                if wrote_prefix {
                    let _ = out.flush();
                    Err(data::StreamError::MidStream(err.into_failure()))
                } else {
                    Err(err)
                }
            }
        }
    } else {
        let mut stdout = std::io::stdout().lock();
        data::stream_json(&mut prepared.opened.reading, &prepared.instance, &prepared.ask, &prepared.head, page_ask, Some(request.command.name), request.pretty, &mut stdout, &progress).map(|_| ())
    };
    return_reader(prepared.key, prepared.opened);
    Some(match result {
        Ok(()) => 0,
        Err(data::StreamError::BeforeOutput(failure)) => failed(failure),
        Err(data::StreamError::MidStream(failure)) => {
            eprintln!("{CLI_NAME} {}: {}", request.command.name, failure.message);
            print_text("\n");
            failed(failure)
        }
    })
}

fn protected_roots(data: Option<&Path>) -> Result<(crate::publish::Protection, Vec<PathBuf>), Failure> {
    let folders = user_folders(data);
    let config = folders.config().ok();
    let saved = settings_of(&folders).map_err(|why| Failure::refused("path.protected", format!("Could not verify protected folders: {why}")))?.folders;
    let detected = crate::detect::detect_folders(config.as_deref());
    let session = app_state::settings::Folders { game: detected.game, user: detected.user, recordings: None };
    let protection = crate::publish::Protection::of(Vec::new(), &saved, &session);
    let defaults = platform::Folders::from_env();
    let mut extra: Vec<PathBuf> = [defaults.config(), defaults.data(), defaults.cache(), folders.config()].into_iter().flatten().collect();
    if let Ok(agent) = sessions::agent_dir() {
        extra.push(agent.join("sessions"));
    }
    Ok((protection, extra))
}

pub(super) fn unwritable(path: &Path, data: Option<&Path>) -> Option<Failure> {
    let mut request = Request::new(registry::find("render").expect("registered"), Default::default());
    request.args.insert("out".into(), json!(path));
    request.data = data.map(Path::to_path_buf);
    check_out(&request, &["json", "mp4", "gif", "webp", "png"], None).err()
}

#[derive(Debug)]
struct Output {
    path: PathBuf,
    protected: Vec<PathBuf>,
}

impl Output {
    fn protect(self, session: &mut crate::publish::Protection) -> Result<PathBuf, Failure> {
        session.folders.extend(self.protected);
        crate::publish::judge(session, &self.path).map_err(|why| Failure::refused("path.protected", why))?;
        Ok(self.path)
    }
}

fn check_out(request: &Request, extensions: &[&str], recording: Option<&Path>) -> Result<Output, Failure> {
    let out = request.path("out").ok_or_else(|| Failure::usage("args.missing", "--out names the file to write."))?;
    let refuse = |code: &str, why: String| Failure::refused(code, why);
    if out.as_os_str().to_string_lossy().starts_with(r"\\.\") || ["con", "nul", "prn", "aux"].contains(&out.file_stem().map(|stem| stem.to_string_lossy().to_lowercase()).unwrap_or_default().as_str()) {
        return Err(refuse("path.protected", format!("{} is a device, not a file.", out.display())));
    }
    if cfg!(windows) && out.file_name().is_some_and(|name| name.to_string_lossy().contains(':')) {
        return Err(refuse("path.protected", format!("{} names a hidden stream inside a file, not a file.", out.display())));
    }
    let extension = out.extension().map(|extension| extension.to_string_lossy().to_lowercase()).unwrap_or_default();
    if crate::publish::is_recording_name(&out) {
        return Err(refuse("path.isRecording", format!("{} is a recording name; BattlePlan never writes into a recording.", out.display())));
    }
    if !extensions.contains(&extension.as_str()) {
        return Err(refuse("path.extension", format!("The file written must end in .{}, not {}.", extensions.join(" or ."), out.display())));
    }
    if out.is_dir() {
        return Err(refuse("path.protected", format!("{} is a folder.", out.display())));
    }
    if !out.parent().is_some_and(Path::is_dir) {
        return Err(Failure::usage("args.invalid", format!("{} is in a folder that doesn't exist.", out.display())));
    }
    if let Some(recording) = recording
        && let (Ok(a), Ok(b)) = (std::fs::canonicalize(&out), std::fs::canonicalize(recording))
        && a == b
    {
        return Err(refuse("path.isRecording", format!("{} is the recording read; BattlePlan never writes into a recording.", out.display())));
    }
    let (mut protection, extra) = protected_roots(request.data.as_deref())?;
    if let Err(why) = crate::publish::judge(&protection, &out) {
        return Err(refuse("path.protected", format!("{why} (it is inside the game install or the Paradox folder, which BattlePlan never writes).")));
    }
    if let Some(parent) = crate::publish::nearest_existing(&out)
        && crate::publish::within(&parent, &extra)
    {
        return Err(refuse("path.protected", format!("{} is inside the user's BattlePlan data or the agent's session folders, which agents never write.", out.display())));
    }
    if out.exists() && !request.flag("overwrite") {
        return Err(already_exists(&out));
    }
    protection.folders.extend(extra);
    Ok(Output { path: out, protected: protection.folders })
}

fn already_exists(out: &Path) -> Failure {
    Failure::refused("path.exists", format!("{} exists, so nothing was written.", out.display())).hint("Add --overwrite to replace it.")
}

struct Forward<'a>(&'a (dyn Fn(Value) + Sync));

impl crate::export::Watch for Forward<'_> {
    fn progress(&mut self, progress: app_state::export::Progress) {
        (self.0)(json!({ "done": progress.frame, "of": progress.frames, "what": "frames", "hour": progress.hour }));
    }
}

fn export_argv(request: &Request, out: &Path) -> Result<Vec<OsString>, Failure> {
    let mut argv: Vec<OsString> = Vec::new();
    let mut push = |flag: &str, value: String| {
        argv.push(flag.into());
        argv.push(value.into());
    };
    push("--recording", request.str("recording").unwrap_or_default().to_owned());
    let target = request.str("target").unwrap_or_default();
    crate::args::target(target).map_err(|why| Failure::usage("target.invalid", why))?;
    push("--target", target.to_owned());
    let map = target == "map";
    let framings = request.list("framing");
    let stray = if map {
        [("follow-pinned", request.flag("followPinned")), ("framing", framings.iter().any(|framing| !framing.contains(':')))].into_iter().find(|(_, given)| *given)
    } else {
        let map_only = ["camera", "viewport", "crop", "follow", "country", "follow-zoom", "layout", "corner"].into_iter().map(|key| (key, request.get(&registry::camel(key)).is_some()));
        map_only.chain([("framing", framings.iter().any(|framing| framing.contains(':')))]).find(|(_, given)| *given)
    };
    if request.flag("audio") {
        return Err(Failure::usage("options.invalid", if map { app_base::export_meta::NO_MAP_AUDIO } else { app_base::export_meta::NO_AUDIO_SOURCE }));
    }
    if let Some((key, _)) = stray {
        return Err(Failure::usage("options.invalid", format!("--{key} is for {}, and --target is {target}.", if map { "pages and widgets" } else { "the map" })));
    }
    if target.starts_with("widget:") && !request.list("slot").is_empty() {
        return Err(Failure::usage("options.invalid", format!("--slot is for the map and pages, and --target is {target}.")));
    }
    push("--out", out.display().to_string());
    if let Some(data) = &request.data {
        push("--data", data.display().to_string());
    }
    if request.command.name == "render" {
        let hour = request.str("hour").unwrap_or_default();
        let fraction = hour.matches('.').count() == 1 && hour.parse::<f64>().is_ok();
        push("--hour", if fraction { hour.to_owned() } else { data::when(hour)?.to_string() });
    } else {
        push("--from-hour", data::when(request.str("from").unwrap_or_default())?.to_string());
        push("--to-hour", data::when(request.str("to").unwrap_or_default())?.to_string());
        match out.extension().map(|extension| extension.to_string_lossy().to_lowercase()).as_deref() {
            Some("gif") => push("--format", "gif".into()),
            Some("webp") => push("--format", "webp".into()),
            _ => {}
        }
    }
    for key in ["size", "date-stamp", "preset", "interface-scale", "camera", "viewport", "crop", "quality", "seam", "follow", "country", "layout", "corner"] {
        if let Some(value) = request.str(&registry::camel(key)) {
            push(&format!("--{key}"), value.to_owned());
        }
    }
    for key in ["fps", "branch"] {
        if let Some(value) = request.int(key) {
            push(&format!("--{key}"), value.to_string());
        }
    }
    for key in ["speed", "cut-seconds", "size-limit", "follow-zoom"] {
        if let Some(value) = request.number(&registry::camel(key)) {
            push(&format!("--{key}"), value.to_string());
        }
    }
    for key in ["framing", "slot"] {
        for value in request.list(key) {
            push(&format!("--{key}"), value);
        }
    }
    for join in request.list("join") {
        let (child, parent) = join.split_once(':').ok_or_else(|| Failure::usage("join.invalid", format!("--join takes CHILD:PARENT, not {join:?}.")))?;
        push("--join", format!("{child}={parent}"));
    }
    for key in ["follow-pinned", "linear", "audio", "overwrite"] {
        if request.flag(&registry::camel(key)) {
            argv.push(format!("--{key}").into());
        }
    }
    Ok(argv)
}

fn export_failure(unfinished: crate::export::Unfinished) -> Failure {
    use crate::export::Fault;
    let why = unfinished.why;
    match unfinished.fault {
        Fault::Gpu => Failure::failed("gpu.unavailable", why),
        Fault::Encoder => Failure::failed("encoder.unavailable", why),
        Fault::HourOutside => Failure::usage("hour.outside", why),
        Fault::Target => Failure::usage("target.invalid", why).hint("`app state --fields pages,page` lists a session's pages and widgets. Pages come from --data's saved pages, or from the session given with --session."),
        Fault::Export => Failure::failed("export.failed", why),
    }
}

fn export_command(request: &Request, ctx: &Ctx<'_>, mut profile: Option<crate::export::SessionProfile>) -> Reply {
    let render = request.command.name == "render";
    let replaced = Arc::default();
    let run = || -> Result<Reply, Failure> {
        let recording = recording_of(request)?;
        let output = check_out(request, if render { &["png"] } else { &["mp4", "gif", "webp"] }, Some(&recording))?;
        let (out, caller_folders) = match &mut profile {
            Some(session) => (output.protect(&mut session.protection)?, Vec::new()),
            None => (output.path, output.protected),
        };
        let argv = export_argv(request, &out)?;
        let name = if render { crate::args::RENDER } else { crate::args::EXPORT };
        let mut parsed = crate::args::parse_export(name, argv).map_err(|why| Failure::usage("options.invalid", why))?;
        if profile.is_none() {
            let detected = crate::detect::detect_folders(platform::Folders::from_env().config().ok().as_deref());
            (parsed.game, parsed.user) = (detected.game, detected.user);
        }
        let progress = ctx.progress;
        let cancel = Arc::clone(ctx.cancel);
        let report = Arc::clone(&replaced);
        let finished = std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("battleplan export".into())
                .stack_size(crate::window::FRAME_STACK)
                .spawn_scoped(scope, move || crate::export::command_for_profile(&parsed, &mut crate::export::Machine::new(), &mut Forward(progress), cancel, profile, caller_folders, Some(report)))
                .map_err(|error| crate::export::Unfinished::from(error.to_string()))
                .and_then(|thread| thread.join().map_err(|_| crate::export::Unfinished::from("The export stopped unexpectedly.")))
                .and_then(|done| done)
        })
        .map_err(|unfinished| if ctx.cancel.load(Ordering::Acquire) { cancelled() } else { export_failure(unfinished) })?;
        let bytes = std::fs::metadata(&finished.path).map_or(0, |meta| meta.len());
        let mut out = if render {
            let hour = request.str("hour").map(|hour| data::when(hour).unwrap_or_else(|_| hour.parse::<f64>().map_or(0, |h| h.floor() as i32))).unwrap_or(0);
            json!({ "path": finished.path, "bytes": bytes, "size": finished.size, "at": data::time(hour), "target": request.str("target") })
        } else {
            let format = out.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            json!({ "path": finished.path, "bytes": bytes, "format": format, "frames": finished.frames, "fps": finished.fps, "size": finished.size, "from": data::time(data::when(request.str("from").unwrap_or_default())?), "to": data::time(data::when(request.str("to").unwrap_or_default())?) })
        };
        if let Some(backend) = finished.backend {
            out["backend"] = json!(backend);
        }
        if !finished.left_out.is_empty() {
            out["leftOut"] = json!(finished.left_out);
        }
        let mut reply = Reply::ok(out);
        reply.warnings.extend(finished.warnings.into_iter().map(|warning| Warning::new("export.warning", warning)));
        Ok(reply)
    };
    let mut reply = run().unwrap_or_else(Reply::failed);
    reply.warnings.extend(data::refresh_warning(replaced.load(Ordering::Acquire)));
    reply
}

fn window_endpoint(data: Option<&Path>) -> Result<String, Failure> {
    let config = user_folders(data).config().map_err(|error| Failure::failed("window.folder", error.to_string()))?;
    crate::instance::control_name(&config).map_err(|why| Failure::failed("window.pipe", why))
}

pub(crate) fn window_open(data: Option<&Path>) -> bool {
    window_endpoint(data).ok().is_some_and(|name| app_agent::channel::connect(&name, Duration::ZERO).is_ok())
}

fn from_wire(reply: &Value, session: &str) -> Reply {
    let mut reply = Reply::from_envelope(reply).unwrap_or_else(|| Reply::failed(Failure::internal("the session answered with something that isn't an envelope")));
    reply.session = Some(session.to_owned());
    reply
}

pub const REPLY_GRACE: Duration = Duration::from_secs(120);
const OPEN_SECONDS: f64 = 60.0;

fn app_reply_within(own: f64) -> Duration {
    Duration::from_secs_f64(own) + WAIT + REPLY_GRACE
}

pub(crate) fn open_reply_within() -> Duration {
    app_reply_within(OPEN_SECONDS)
}

fn reply_within(request: &Request) -> Option<Duration> {
    let seconds = |default: f64| request.number("timeout").unwrap_or(default);
    let own = match request.command.name {
        "record status" => return Some(WAIT),
        "record start" => return Some(Duration::from_secs_f64(seconds(120.0)) + WAIT),
        "record stop" => return Some(Duration::from_secs_f64(seconds(60.0)) + WAIT),
        _ if request.command.runs != Runs::App => return None,
        "app open" => seconds(OPEN_SECONDS),
        "app wait" => seconds(30.0).max(request.number("seconds").unwrap_or(0.0)),
        _ => seconds(10.0) * 2.0,
    };
    Some(app_reply_within(own))
}

fn bounded(endpoint: &str, wire: Value, within: Duration, cancel: &Arc<AtomicBool>) -> Result<Value, std::io::Error> {
    if cancel.load(Ordering::Acquire) {
        return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "the caller cancelled the request"));
    }
    let (sent, answer) = std::sync::mpsc::channel();
    let (endpoint, exchange, dropped) = (endpoint.to_owned(), Arc::new(AtomicBool::new(false)), Arc::clone(cancel));
    let stop = Arc::clone(&exchange);
    std::thread::Builder::new().name("battleplan request".into()).spawn(move || {
        let _ = sent.send(app_agent::channel::ask_cancellable(&endpoint, &wire, WAIT, &|_| {}, &stop));
    })?;
    let deadline = Instant::now() + within;
    loop {
        match answer.recv_timeout(Duration::from_millis(50)) {
            Ok(reply) => return reply,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err(std::io::Error::other("the request stopped unexpectedly")),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        if dropped.load(Ordering::Acquire) && !exchange.swap(true, Ordering::AcqRel) {
            if let Ok(reply) = answer.recv_timeout(Duration::from_secs(1)) {
                return reply;
            }
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "the caller cancelled the request"));
        }
        if Instant::now() >= deadline {
            exchange.store(true, Ordering::Release);
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, format!("no answer within {} seconds", within.as_secs())));
        }
    }
}

fn ask(endpoint: &str, request: &Request, extra: Value, ctx: &Ctx<'_>) -> Result<Value, std::io::Error> {
    let mut wire = request.wire();
    if let (Some(wire), Some(extra)) = (wire.as_object_mut(), extra.as_object()) {
        wire.extend(extra.clone());
    }
    match reply_within(request) {
        Some(within) => bounded(endpoint, wire, within, ctx.cancel),
        None => app_agent::channel::ask_cancellable(endpoint, &wire, WAIT, ctx.progress, ctx.cancel),
    }
}

fn app_route(request: &Request, ctx: &Ctx<'_>) -> Reply {
    let data = request.data.as_deref();
    let id = match request.session() {
        Some(id) => id.to_owned(),
        None if window_open(data) => sessions::WINDOW.to_owned(),
        None => sessions::DEFAULT.to_owned(),
    };
    if id == sessions::WINDOW {
        return window(request, ctx);
    }
    remote(request, &id, ctx)
}

fn window(request: &Request, ctx: &Ctx<'_>) -> Reply {
    let data = request.data.as_deref();
    let endpoint = match window_endpoint(data) {
        Ok(endpoint) => endpoint,
        Err(failure) => return Reply::failed(failure),
    };
    let extra = json!({ "agent": sessions::agent_name() });
    match ask(&endpoint, request, extra.clone(), ctx) {
        Ok(reply) => from_wire(&reply, sessions::WINDOW),
        Err(error) if error.kind() == std::io::ErrorKind::TimedOut => Reply::failed(Failure::timeout(format!("The window didn't answer: {error}"))),
        Err(_) if ctx.cancel.load(Ordering::Acquire) => Reply::failed(cancelled()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && request.command.name == "app open" && request.flag("launch") => match launch_window(data, &endpoint, ctx.cancel) {
            Ok(()) => ask(&endpoint, request, extra, ctx).map_or_else(|error| Reply::failed(Failure::unavailable("window.notOpen", format!("The window started but didn't answer: {error}"))), |reply| from_wire(&reply, sessions::WINDOW)),
            Err(failure) => Reply::failed(failure),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Reply::failed(Failure::unavailable("window.notOpen", "No BattlePlan window is open on this data folder.").hint("Pass --session default for a headless session, or `app open FILE --session window --launch`."))
        }
        Err(error) => Reply::failed(Failure::unavailable("window.notOpen", format!("The BattlePlan window didn't answer: {error}"))),
    }
}

fn launch_window(data: Option<&Path>, endpoint: &str, cancel: &AtomicBool) -> Result<(), Failure> {
    let exe = std::env::current_exe().map_err(|error| Failure::failed("window.launch", error.to_string()))?;
    let app = exe.with_file_name(if cfg!(windows) { "battleplan.exe" } else { "battleplan" });
    let mut command = std::process::Command::new(&app);
    if let Some(data) = data {
        command.arg("--data").arg(data);
    }
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    crate::entry::leave_driver_shaders_to(&mut command);
    detach(&mut command);
    private_std_handles();
    command.spawn().map_err(|error| Failure::failed("window.launch", format!("{} couldn't be started: {error}", app.display())))?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if cancel.load(Ordering::Acquire) {
            return Err(cancelled());
        }
        if app_agent::channel::connect(endpoint, Duration::ZERO).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(Failure::timeout("The BattlePlan window didn't open its control pipe within 30 seconds."))
}

fn remote_session(id: &str, start: bool, ctx: &Ctx<'_>, warnings: &mut Vec<Warning>) -> Result<sessions::Record, Failure> {
    let agent = sessions::agent_dir()?;
    let _transition = session_transition(&agent, id)?;
    let folder = sessions::folder(&agent, id);
    let ended = matches!(sessions::standing(&folder), Standing::Gone(Some(_)));
    let live = match sessions::standing(&folder) {
        Standing::Live(record) => Some(record),
        Standing::Starting => Some(wait_ready(&folder, Duration::from_secs(60), None)?),
        Standing::Gone(_) => None,
    };
    if let Some(record) = live {
        if record.build == build_id() {
            return Ok(record);
        }
        if id != sessions::DEFAULT || !stop_if_idle(&folder, &record) {
            return Err(Failure::unavailable("session.stale", format!("Session {id} runs another BattlePlan build ({}).", record.build)).hint(format!("When its work finishes, run `{CLI_NAME} session stop {id}`, then start it again.")));
        }
        warnings.push(Warning::new("session.restarted", "The default session ran another BattlePlan build, so it was restarted."));
    } else if start && id == sessions::DEFAULT && ended {
        warnings.push(Warning::new("session.restarted", "The default session had stopped, so a fresh one was started; nothing is open in it yet."));
    } else if !start || id != sessions::DEFAULT {
        let running: Vec<String> = sessions::list(&agent).into_iter().filter(|(_, standing)| matches!(standing, Standing::Live(_))).map(|(id, _)| id).collect();
        return Err(Failure::unavailable("session.unknown", format!("No session {id} is running.")).hint(format!("Running: {}. `{CLI_NAME} session start {id}` starts it.", if running.is_empty() { "none".to_owned() } else { running.join(", ") })).details(json!({ "running": running })));
    }
    let request = Request::new(registry::find("session start").expect("registered"), Default::default());
    launch_session(&agent, id, &request, ctx.started, &[])
}

fn remote(request: &Request, id: &str, ctx: &Ctx<'_>) -> Reply {
    let mut warnings = Vec::new();
    let record = match remote_session(id, request.command.runs == Runs::App, ctx, &mut warnings) {
        Ok(record) => record,
        Err(failure) => return Reply::failed(failure),
    };
    let host = Host::watch(record.pid);
    match ask(&record.pipe, request, json!({ "agent": sessions::agent_name(), "wait": WAIT.as_secs() }), ctx) {
        Ok(reply) => {
            let mut reply = from_wire(&reply, id);
            reply.warnings.splice(0..0, warnings);
            reply
        }
        Err(_) if ctx.cancel.load(Ordering::Acquire) => Reply::failed(cancelled()),
        Err(error) if error.kind() == std::io::ErrorKind::TimedOut => Reply::failed(Failure::timeout(format!("Session {id} didn't answer: {error}.")).hint(format!("`{CLI_NAME} session stop {id}` ends a stuck session."))),
        Err(error) => Reply::failed(session_ended(id, &record, request, &host, &error)),
    }
}

struct Host {
    #[cfg(not(windows))]
    pid: u32,
    #[cfg(windows)]
    handle: Option<std::os::windows::io::OwnedHandle>,
}

impl Host {
    #[cfg(windows)]
    fn watch(pid: u32) -> Self {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE};
        // SAFETY: opening a process by id touches no memory; a null handle means it is already gone, and a real one is owned from here on.
        let handle = unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, pid);
            (!handle.is_null()).then(|| OwnedHandle::from_raw_handle(handle))
        };
        Host { handle }
    }

    #[cfg(not(windows))]
    fn watch(pid: u32) -> Self {
        Host { pid }
    }

    #[cfg(windows)]
    fn ended(&self, within: Duration) -> Option<Option<u32>> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
        let Some(handle) = &self.handle else { return Some(None) };
        let mut code = 0;
        // SAFETY: the handle is owned by `self` and open for waiting and querying; the call only writes `code`.
        unsafe {
            if WaitForSingleObject(handle.as_raw_handle(), u32::try_from(within.as_millis()).unwrap_or(u32::MAX)) != WAIT_OBJECT_0 {
                return None;
            }
            Some((GetExitCodeProcess(handle.as_raw_handle(), &raw mut code) != 0).then_some(code))
        }
    }

    #[cfg(not(windows))]
    fn ended(&self, within: Duration) -> Option<Option<u32>> {
        let deadline = Instant::now() + within;
        let pid = i32::try_from(self.pid).ok()?;
        loop {
            let mut status = 0;
            // SAFETY: `waitpid` only writes `status` and reaps a host this process started, which would otherwise linger as a zombie; signal 0 only asks whether another process's host exists.
            let (reaped, exists) = unsafe { (libc::waitpid(pid, &raw mut status, libc::WNOHANG) == pid, libc::kill(pid, 0) == 0) };
            if reaped {
                return Some(libc::WIFEXITED(status).then(|| libc::WEXITSTATUS(status) as u32));
            }
            if !exists {
                return Some(None);
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn session_ended(id: &str, record: &sessions::Record, request: &Request, host: &Host, error: &std::io::Error) -> Failure {
    let Some(exit) = host.ended(Duration::from_secs(3)) else {
        return Failure::unavailable("session.unknown", format!("Session {id} is running but didn't answer: {error}.")).hint(format!("`{CLI_NAME} session stop {id}` ends it."));
    };
    let how = match exit {
        Some(0) => "was stopped".to_owned(),
        Some(code) => format!("stopped unexpectedly (exit code {code:#x})"),
        None => "stopped unexpectedly".to_owned(),
    };
    let log = sessions::agent_dir().ok().map(|agent| sessions::run_folder(&sessions::folder(&agent, id), record.run).join(sessions::LOG));
    let last: Vec<String> = log.as_deref().and_then(|log| std::fs::read_to_string(log).ok()).map(|text| text.lines().rev().filter(|line| !line.trim().is_empty()).take(6).map(str::to_owned).collect::<Vec<_>>().into_iter().rev().collect()).unwrap_or_default();
    Failure::failed("session.ended", format!("Session {id} {how} while it ran `{}`.", request.command.name))
        .hint(format!("What it had open is gone. `{CLI_NAME} session stop {id}` clears it away, then open the recording again."))
        .details(json!({ "log": log, "lastLines": last, "exitCode": exit }))
}

fn failed_to_start(folder: &Path, exit: Option<std::process::ExitStatus>) -> Failure {
    let log = folder.join(sessions::LOG);
    let tail = std::fs::read_to_string(&log).unwrap_or_default().lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
    let code = if exit.and_then(|exit| exit.code()) == Some(i32::from(host::NO_GPU)) { "gpu.unavailable" } else { "session.failedToStart" };
    Failure::failed(code, format!("The session stopped before it was ready: {tail}")).details(json!({ "log": log }))
}

fn wait_ready(folder: &Path, within: Duration, mut child: Option<(&mut std::process::Child, &Path)>) -> Result<sessions::Record, Failure> {
    let deadline = Instant::now() + within;
    loop {
        if let Some(record) = sessions::read(folder)
            && app_agent::channel::connect(&record.pipe, Duration::ZERO).is_ok()
        {
            return Ok(record);
        }
        if let Some((child, run)) = &mut child {
            if let Some(exit) = child.try_wait().ok().flatten() {
                return Err(failed_to_start(run, Some(exit)));
            }
        } else if matches!(sessions::standing(folder), Standing::Gone(_)) {
            return Err(failed_to_start(folder, None));
        }
        if Instant::now() > deadline {
            return Err(Failure::timeout("The session didn't become ready in time."));
        }
        std::thread::sleep(POLL);
    }
}

fn session_transition(agent: &Path, id: &str) -> Result<std::fs::File, Failure> {
    let locks = agent.join("sessions");
    let failed = |error: std::io::Error| Failure::failed("agent.folder", format!("Couldn't lock session {id}: {error}"));
    std::fs::create_dir_all(&locks).map_err(failed)?;
    let lock = std::fs::File::options().read(true).write(true).create(true).truncate(false).open(locks.join(format!(".{id}.lock"))).map_err(failed)?;
    lock.lock().map_err(failed)?;
    Ok(lock)
}

fn launch_session(agent: &Path, id: &str, request: &Request, started: Option<&StartedSessions>, extra: &[OsString]) -> Result<sessions::Record, Failure> {
    let folder = sessions::folder(agent, id);
    let failed = |error: std::io::Error| Failure::failed("session.failedToStart", format!("{}: {error}", folder.display()));
    let Some(held) = sessions::hold(&folder).map_err(failed)? else {
        let exists = Failure::usage("session.exists", format!("Session {id} is already running."));
        return Err(match sessions::read(&folder) {
            Some(record) => exists.details(serde_json::to_value(record).unwrap_or_default()),
            None => exists,
        });
    };
    let exe = std::env::current_exe().map_err(|error| Failure::failed("session.failedToStart", error.to_string()))?;
    let mut command = std::process::Command::new(exe);
    command.arg(host::COMMAND).arg("--id").arg(id).arg("--agent-dir").arg(agent);
    if let Some(size) = request.str("size") {
        command.arg("--size").arg(size);
    }
    if let Some(scale) = request.number("scale") {
        command.arg("--scale").arg(scale.to_string());
    }
    if let Some(scheme) = request.str("scheme") {
        command.arg("--scheme").arg(scheme);
    }
    command.arg("--idle").arg(request.int("idle").unwrap_or(15).max(0).to_string());
    if request.flag("keep") {
        command.arg("--keep");
    }
    if request.flag("fromProfile") {
        let profile = user_folders(request.data.as_deref());
        let config = profile.config().map_err(failed)?;
        command.arg("--from-profile").arg(config);
        if let Some(user) = shared_folders(&profile).map_err(failed)?.user {
            command.arg("--profile-user").arg(user);
        }
    }
    command.args(extra);
    let run = held.prepare().map_err(failed)?;
    let current = sessions::run_folder(&folder, run);
    let log = std::fs::File::create_new(current.join(sessions::LOG)).map_err(failed)?;
    command.arg("--run").arg(run.to_string());
    command.stdin(std::process::Stdio::null()).stdout(log.try_clone().map_err(failed)?).stderr(log);
    detach(&mut command);
    private_std_handles();
    drop(held);
    let mut child = command.spawn().map_err(|error| Failure::failed("session.failedToStart", format!("The session process couldn't be started: {error}")))?;
    let record = wait_ready(&folder, STARTUP, Some((&mut child, &current)))?;
    if let Some(started) = started {
        started.lock().unwrap_or_else(PoisonError::into_inner).insert(id.to_owned(), record.clone());
    }
    Ok(record)
}

#[cfg(windows)]
fn private_std_handles() {
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation};
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: GetStdHandle only reads this process's standard handles, and clearing the inherit flag changes nothing but what a child receives.
        unsafe {
            let handle = GetStdHandle(which);
            if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

#[cfg(not(windows))]
fn private_std_handles() {}

#[cfg(windows)]
fn detach(command: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};
    let breakaway = job_allows_breakaway();
    command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | if breakaway { CREATE_BREAKAWAY_FROM_JOB } else { 0 });
}

#[cfg(windows)]
fn job_allows_breakaway() -> bool {
    use windows_sys::Win32::System::JobObjects::{IsProcessInJob, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, QueryInformationJobObject};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut inside = 0;
    // SAFETY: the pseudo handle of this process is always valid and the call only writes `inside`.
    if unsafe { IsProcessInJob(GetCurrentProcess(), std::ptr::null_mut(), &raw mut inside) } == 0 || inside == 0 {
        return false;
    }
    // SAFETY: a zeroed limit structure is a valid out buffer for the query.
    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a null job handle asks about the job holding this process; the buffer is the right size.
    let queried = unsafe { QueryInformationJobObject(std::ptr::null_mut(), JobObjectExtendedLimitInformation, (&raw mut info).cast(), size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32, std::ptr::null_mut()) };
    queried != 0 && info.BasicLimitInformation.LimitFlags & JOB_OBJECT_LIMIT_BREAKAWAY_OK != 0
}

#[cfg(not(windows))]
fn detach(command: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

fn session_start(request: &Request, ctx: &Ctx<'_>) -> Result<Value, Failure> {
    let id = request.str("id").unwrap_or(sessions::DEFAULT);
    if !sessions::valid_id(id) {
        return Err(Failure::usage("session.idInvalid", format!("{id:?} isn't a session id: use [a-z0-9-], up to 32, and not `window`.")));
    }
    let agent = sessions::agent_dir()?;
    let _transition = session_transition(&agent, id)?;
    let record = launch_session(&agent, id, request, ctx.started, &[])?;
    Ok(record_json(&agent, &record))
}

fn record_json(agent: &Path, record: &sessions::Record) -> Value {
    let folder = sessions::folder(agent, &record.id);
    let out = sessions::run_folder(&folder, record.run).join("out");
    json!({ "id": record.id, "pid": record.pid, "folder": folder, "out": out, "size": record.size, "scale": record.scale, "idleMinutes": record.idle_minutes, "gpu": record.gpu, "build": record.build, "started": record.started })
}

fn session_list(request: &Request) -> Result<Reply, Failure> {
    let agent = sessions::agent_dir()?;
    let only = request.str("id");
    let listed: Vec<Value> = sessions::list(&agent)
        .into_iter()
        .filter(|(id, _)| only.is_none_or(|only| only == id))
        .map(|(id, standing)| {
            let folder = sessions::folder(&agent, &id);
            match standing {
                Standing::Live(record) => {
                    let mut shown = json!({ "id": id, "pid": record.pid, "state": "running", "idleMinutes": record.idle_minutes, "build": record.build, "folder": folder, "started": record.started });
                    if let Some(busy) = bounded(&record.pipe, json!({ "control": "ping" }), Duration::from_secs(2), &Arc::default()).ok().and_then(|reply| reply["busy"].as_bool()) {
                        shown["busy"] = json!(busy);
                    }
                    shown
                }
                Standing::Starting => json!({ "id": id, "pid": 0, "state": "starting", "idleMinutes": 0, "build": "", "folder": folder }),
                Standing::Gone(record) => {
                    let log = sessions::run_folder(&folder, record.as_ref().map_or(0, |r| r.run)).join(sessions::LOG);
                    json!({ "id": id, "pid": record.as_ref().map_or(0, |r| r.pid), "state": "gone", "idleMinutes": record.as_ref().map_or(0, |r| r.idle_minutes), "build": record.as_ref().map_or(String::new(), |r| r.build.clone()), "folder": folder, "log": log })
                }
            }
        })
        .collect();
    let unknown = only.filter(|_| listed.is_empty()).map(|id| Warning::new("session.unknown", format!("No session {id} exists, running or crashed.")));
    let mut window = json!({ "open": window_open(request.data.as_deref()) });
    if window["open"] == true
        && let Some(leased) = window_leased(request.data.as_deref())
    {
        window["lease"] = json!(leased);
    }
    let mut reply = Reply::ok(json!({ "sessions": listed, "window": window }));
    reply.warnings.extend(unknown);
    Ok(reply)
}

fn window_leased(data: Option<&Path>) -> Option<bool> {
    let mut state = Request::new(registry::find("app state")?, Default::default());
    state.args.insert("fields".into(), json!(["agent"]));
    let reply = bounded(&window_endpoint(data).ok()?, state.wire(), Duration::from_secs(2), &Arc::default()).ok()?;
    reply["result"]["agent"]["lease"].as_bool()
}

fn stop_if_idle(folder: &Path, record: &sessions::Record) -> bool {
    use app_agent::channel;

    if !record.stop_if_idle {
        return false;
    }
    let within = Duration::from_secs(2);
    let Ok(mut stream) = channel::connect(&record.pipe, within) else { return false };
    if channel::write_frame(&mut stream, &json!({ "control": "stopIfIdle", "pid": record.pid })).is_err() {
        return false;
    }
    let (sent, answer) = std::sync::mpsc::channel();
    let reader = std::thread::Builder::new().name("battleplan idle stop".into()).spawn(move || {
        let accepted = matches!(channel::read_frame(&mut stream), Ok(Some(reply)) if reply["stopping"] == true);
        let _ = sent.send(accepted);
    });
    reader.is_ok() && answer.recv_timeout(within) == Ok(true) && wait_for_stop(folder)
}

fn wait_for_stop(folder: &Path) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if matches!(sessions::standing(folder), Standing::Gone(_)) {
            return true;
        }
        std::thread::sleep(POLL);
    }
    matches!(sessions::standing(folder), Standing::Gone(_))
}

fn stop_one(agent: &Path, id: &str, record: &sessions::Record, keep: bool) -> Result<(), Failure> {
    let folder = sessions::folder(agent, id);
    let mut stream = app_agent::channel::connect(&record.pipe, Duration::from_secs(2)).ok();
    if let Some(stream) = &mut stream {
        let _ = app_agent::channel::write_frame(stream, &json!({ "control": "stop", "keep": keep }));
    }
    if !wait_for_stop(&folder) {
        let timed_out = || Failure::timeout(format!("Session {id} didn't stop in time."));
        if sessions::read(&folder).as_ref() != Some(record) {
            return Err(timed_out());
        }
        end(record.pid);
        if !wait_for_stop(&folder) {
            return Err(timed_out());
        }
    }
    if !keep && !record.keep && sessions::read(&folder).as_ref() == Some(record) {
        let held = hold_for_cleanup(&folder)?;
        held.discard_run(record.run).map_err(cleanup_failed)?;
    }
    Ok(())
}

fn session_stop(request: &Request) -> Result<Value, Failure> {
    stop_sessions(&sessions::agent_dir()?, request, STARTUP)
}

fn cleanup_failed(error: std::io::Error) -> Failure {
    Failure::failed("agent.folder", format!("Couldn't clean up the session folder: {error}"))
}

fn hold_for_cleanup(folder: &Path) -> Result<sessions::Held, Failure> {
    sessions::hold(folder).map_err(cleanup_failed)?.ok_or_else(|| Failure::busy("session.busy", format!("{} is still in use.", folder.display())))
}

fn stop_sessions(agent: &Path, request: &Request, startup: Duration) -> Result<Value, Failure> {
    let all = sessions::list(agent);
    let wanted = request.list("id");
    let keep = request.flag("keep");
    let (mut stopped, mut kept, mut cleaned) = (Vec::new(), Vec::new(), Vec::new());
    for id in &wanted {
        if !all.iter().any(|(known, _)| known == id) {
            return Err(Failure::unavailable("session.unknown", format!("No session {id} exists.")));
        }
    }
    for (id, _) in all {
        if !request.flag("all") && !wanted.contains(&id) {
            continue;
        }
        let _transition = session_transition(agent, &id)?;
        let folder = sessions::folder(agent, &id);
        let record = match sessions::standing(&folder) {
            Standing::Live(record) => record,
            Standing::Starting => wait_ready(&folder, startup, None)?,
            Standing::Gone(_) => {
                if keep {
                    kept.push(folder.display().to_string());
                } else {
                    hold_for_cleanup(&folder)?.remove().map_err(cleanup_failed)?;
                    cleaned.push(id);
                }
                continue;
            }
        };
        stop_one(agent, &id, &record, keep)?;
        if keep || record.keep {
            kept.push(folder.display().to_string());
        }
        stopped.push(id);
    }
    Ok(json!({ "stopped": stopped, "kept": kept, "cleaned": cleaned }))
}

pub(crate) fn recorder_endpoint() -> Result<String, Failure> {
    app_agent::channel::endpoint("recorder", &[]).map_err(|why| Failure::failed("recorder.pipe", why))
}

fn record(request: &Request, cancel: &Arc<AtomicBool>) -> Reply {
    let endpoint = match recorder_endpoint() {
        Ok(endpoint) => endpoint,
        Err(failure) => return Reply::failed(failure),
    };
    let status = request.command.name == "record status";
    let mut wire = request.wire();
    if request.str("waiting").is_some() {
        wire["command"] = json!("record finish");
    }
    let asked = || {
        bounded(&endpoint, wire.clone(), reply_within(request).unwrap_or(WAIT), cancel).map(|reply| {
            let mut reply = from_wire(&reply, "recorder");
            reply.session = None;
            if reply.result.as_ref().is_err_and(|failure| failure.code == "command.unknown") {
                return Reply::failed(Failure::failed("recorder.refused", "The BattlePlan Recorder that is running is from an older build, which can't do this.").hint("Close it from the tray and start it again."));
            }
            reply
        })
    };
    let unanswered = |error: std::io::Error| match error.kind() {
        std::io::ErrorKind::Interrupted if status => Reply::failed(cancelled()),
        std::io::ErrorKind::Interrupted => Reply::failed(cancelled().hint("BattlePlan Recorder may still carry it out; `record status` says.")),
        std::io::ErrorKind::TimedOut if !status => Reply::failed(Failure::timeout(format!("BattlePlan Recorder gave {error}.")).hint("`record status` says what it is doing.")),
        _ => Reply::failed(Failure::unavailable("recorder.unreachable", format!("BattlePlan Recorder didn't answer: {error}."))),
    };
    match asked() {
        Ok(reply) => reply,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => match request.command.name {
            "record status" => Reply::ok(json!({ "recorder": "notRunning" })),
            "record settings" if request.get("set").or(request.get("campaign")).is_none() => Reply::failed(Failure::unavailable("recorder.notRunning", "BattlePlan Recorder isn't running, so its settings can't be read. A change starts it.")),
            "record stop" if request.str("waiting").is_none() => Reply::failed(Failure::unavailable("recorder.notRunning", "BattlePlan Recorder isn't running, so nothing is being recorded.")),
            _ => match start_recorder(cancel) {
                Ok(()) => asked().unwrap_or_else(unanswered),
                Err(failure) => Reply::failed(failure),
            },
        },
        Err(error) => unanswered(error),
    }
}

fn start_recorder(cancel: &AtomicBool) -> Result<(), Failure> {
    #[cfg(windows)]
    {
        let recorder = std::env::current_exe().map_err(|error| Failure::internal(error.to_string()))?.with_file_name(crate::recorder_launch::RECORDER);
        private_std_handles();
        crate::recorder_launch::launch(&mut crate::recorder_launch::command(&recorder)).map_err(|why| Failure::unavailable("recorder.unreachable", why))?;
        let endpoint = recorder_endpoint()?;
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if cancel.load(Ordering::Acquire) {
                return Err(cancelled());
            }
            if app_agent::channel::connect(&endpoint, Duration::ZERO).is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Err(Failure::timeout("BattlePlan Recorder didn't open its control pipe within 20 seconds."))
    }
    #[cfg(not(windows))]
    {
        let _ = cancel;
        Err(Failure::unavailable("recorder.unreachable", "Recording runs on Windows, where the game runs."))
    }
}

pub struct Executor {
    pub started: StartedSessions,
}

impl app_agent::mcp::Executor for Executor {
    fn stack_bytes(&self) -> usize {
        crate::window::FRAME_STACK
    }

    fn execute(&self, request: Request, progress: &(dyn Fn(Value) + Sync), cancel: &Arc<AtomicBool>) -> Reply {
        let mut ctx = Ctx { progress, cancel, local: None, started: Some(&self.started) };
        execute(&request, &mut ctx)
    }

    fn finish(&self) {
        let Ok(agent) = sessions::agent_dir() else { return };
        let started = std::mem::take(&mut *self.started.lock().unwrap_or_else(PoisonError::into_inner));
        for (id, record) in started {
            let Ok(_transition) = session_transition(&agent, &id) else { continue };
            let folder = sessions::folder(&agent, &id);
            if folder.is_dir()
                && let Standing::Live(current) = sessions::standing(&folder)
                && current == record
            {
                let _ = stop_one(&agent, &id, &record, false);
            }
        }
    }
}

fn print(value: &Value, pretty: bool) {
    let mut out = std::io::BufWriter::with_capacity(64 << 10, std::io::stdout().lock());
    let _ = if pretty { serde_json::to_writer_pretty(&mut out, value) } else { serde_json::to_writer(&mut out, value) };
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

fn print_reply(reply: Reply, command: &str, pretty: bool) {
    print(&reply.into_envelope(command), pretty);
}

pub(crate) fn cli(argv: Vec<OsString>) -> u8 {
    let cwd = std::env::current_dir().unwrap_or_default();
    if argv.first().is_some_and(|first| first == host::COMMAND) {
        return host::main(argv[1..].to_vec());
    }
    if argv.first().is_some_and(|first| std::path::Path::new(first).extension().is_some_and(|extension| extension == "battleplan")) {
        let reply = Reply::failed(Failure::usage("command.unknown", "battleplan-cli runs commands; it doesn't open a window.").hint("Open a window with battleplan.exe FILE, or drive the app with `battleplan-cli app open FILE`."));
        print(&reply.envelope("battleplan-cli"), false);
        return reply.exit();
    }
    if argv.first().is_some_and(|first| first == "export-video") {
        let reply = Reply::failed(Failure::usage("command.unknown", "`export-video` is now `export`; the extension of --out picks MP4, GIF or WebP.").hint(format!("{CLI_NAME} export --help")));
        print(&reply.envelope("export-video"), false);
        return reply.exit();
    }
    let asked = request::parse(argv, &cwd);
    let request = match asked {
        Ok(Asked::Version) => {
            print_text(&request::version(&build_id()));
            return 0;
        }
        Ok(Asked::Help { topic, json: false }) => {
            print_text(&match topic {
                Topic::All => request::overview(),
                Topic::Group(word) => request::group_help(word),
                Topic::Command(command) => request::help(command),
            });
            return 0;
        }
        Ok(Asked::Help { topic, json: true }) => {
            let document = match topic {
                Topic::All => request::document(&build_id(), &[]),
                Topic::Group(word) => request::group_document(&build_id(), word),
                Topic::Command(command) => request::document(&build_id(), &[command]),
            };
            print(&Reply::ok(document).envelope("schema"), false);
            return 0;
        }
        Ok(Asked::Run(request)) if request.command.args.iter().any(|arg| arg.kind == registry::Kind::Rest) => {
            let reply = Reply::failed(Failure::usage("command.unknown", "The recorder's developer tools run in battleplan-cli, not battleplan.").hint("battleplan-cli dev --help"));
            print(&reply.envelope(request.command.name), false);
            return reply.exit();
        }
        Ok(Asked::Run(request)) => request,
        Err((command, failure)) => {
            let reply = Reply::failed(failure);
            print(&reply.envelope(command.map_or("battleplan-cli", |command| command.name)), false);
            return reply.exit();
        }
    };
    let mut chosen = user_folders(request.data.as_deref());
    if matches!(request.command.name, "mcp" | "render" | "export" | "dev widgets") && let Ok(agent) = sessions::agent_dir() {
        let shared = sessions::shared_cache(&agent);
        crate::entry::keep_driver_shaders_in(&shared);
        if request.command.name == "dev widgets" {
            chosen = chosen.with_cache(&shared);
        }
    }
    if let Err(why) = crate::entry::enter(chosen) {
        let reply = Reply::failed(Failure::internal(why));
        print(&reply.envelope(request.command.name), request.pretty);
        return reply.exit();
    }
    if request.command.name == "mcp" {
        let executor = Arc::new(Executor { started: StartedSessions::default() });
        let served = app_agent::mcp::serve(request.list("groups"), executor, &build_id(), &cwd, request.data);
        content_reader_layers::disk_cache::flush_async_within(Duration::from_secs(crate::shell::FINISH_SECONDS));
        return match served {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{CLI_NAME} mcp: {error}");
                1
            }
        };
    }
    let ran = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("battleplan command".into())
            .stack_size(crate::window::FRAME_STACK)
            .spawn_scoped(scope, || run_command(&request))
            .map(|command| command.join())
    });
    content_reader_layers::disk_cache::flush_async_within(Duration::from_secs(crate::shell::FINISH_SECONDS));
    match ran {
        Ok(Ok(exit)) => exit,
        Ok(Err(panic)) => std::panic::resume_unwind(panic),
        Err(error) => {
            let reply = Reply::failed(Failure::internal(format!("the command could not start: {error}")));
            let exit = reply.exit();
            print_reply(reply, request.command.name, request.pretty);
            exit
        }
    }
}

fn run_command(request: &Request) -> u8 {
    let progress_on = request.progress;
    let progress = move |value: Value| {
        if progress_on {
            let mut err = std::io::stderr().lock();
            let _ = writeln!(err, "{value}");
        }
    };
    let cancel = Arc::default();
    let mut ctx = Ctx { progress: &progress, cancel: &cancel, local: None, started: None };
    if let Some(exit) = stream_cli_data_read(request, &ctx) {
        return exit;
    }
    let reply = execute(request, &mut ctx);
    let exit = reply.exit();
    print_reply(reply, request.command.name, request.pretty);
    exit
}

fn print_text(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

#[cfg(windows)]
fn end(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    // SAFETY: the handle is opened for this pid only, used once and closed; the session's lock is still held, so the pid is the session's.
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !handle.is_null() {
            TerminateProcess(handle, 1);
            CloseHandle(handle);
        }
    }
}

#[cfg(not(windows))]
fn end(pid: u32) {
    if let Ok(pid) = i32::try_from(pid) {
        // SAFETY: kill only signals the process; the session's lock is still held, so the pid is the session's.
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
}

pub fn tray_recording() -> Option<String> {
    let endpoint = recorder_endpoint().ok()?;
    let status = Request::new(registry::find("record status")?, Default::default());
    let reply = bounded(&endpoint, status.wire(), WAIT, &Arc::default()).ok()?;
    let result = &reply["result"];
    matches!(result["phase"].as_str()?, "connecting" | "recording" | "saving").then(|| result["recording"]["campaign"].as_str().unwrap_or("a campaign").to_owned())
}

fn dev_child(request: &Request, cancel: &AtomicBool) -> Reply {
    let Ok(exe) = std::env::current_exe() else { return Reply::failed(Failure::internal("this program's own path isn't known")) };
    let mut command = std::process::Command::new(exe.with_file_name(if cfg!(windows) { "battleplan-cli.exe" } else { "battleplan-cli" }));
    command.args(request.command.words()).args(request.list("args"));
    match output_until(command.stdin(std::process::Stdio::null()), cancel) {
        Ok(None) => Reply::failed(cancelled()),
        Ok(Some(output)) => {
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            let mut lines: Vec<&str> = text.lines().collect();
            let last = lines.last().and_then(|line| serde_json::from_str::<Value>(line).ok()).filter(|value| value.get("schemaVersion").is_some());
            if last.is_some() {
                lines.pop();
            }
            let outcome = last.and_then(|value| Reply::from_envelope(&value));
            let body = json!({ "output": lines.join("
"), "stderr": String::from_utf8_lossy(&output.stderr), "exitCode": output.status.code() });
            match outcome {
                Some(Reply { result: Err(failure), .. }) => Reply::failed(failure.details(body)),
                _ => Reply::ok(body),
            }
        }
        Err(error) => Reply::failed(Failure::failed("dev.failed", error.to_string())),
    }
}

fn output_until(command: &mut std::process::Command, cancel: &AtomicBool) -> std::io::Result<Option<std::process::Output>> {
    use std::io::Read;
    let mut child = command.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn()?;
    let (mut out, mut err) = (child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
    std::thread::scope(|scope| {
        let stdout = scope.spawn(move || {
            let mut bytes = Vec::new();
            out.read_to_end(&mut bytes).map(|_| bytes)
        });
        let stderr = scope.spawn(move || {
            let mut bytes = Vec::new();
            err.read_to_end(&mut bytes).map(|_| bytes)
        });
        let mut stopped = false;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if !stopped && cancel.load(Ordering::Acquire) {
                child.kill()?;
                stopped = true;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let read = |thread: std::thread::ScopedJoinHandle<'_, std::io::Result<Vec<u8>>>| thread.join().unwrap_or_else(|_| Err(std::io::Error::other("the tool's output could not be read")));
        let (stdout, stderr) = (read(stdout)?, read(stderr)?);
        Ok((!stopped).then_some(std::process::Output { status, stdout, stderr }))
    })
}
