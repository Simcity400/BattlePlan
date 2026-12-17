pub mod host;
pub mod ops;
pub mod widgets;
pub mod window;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use app_agent::registry::{self, Effect, Runs};
use app_agent::request::{self, Asked, Request};
use app_agent::sessions::{self, Standing};
use app_agent::{Failure, Reply, Warning};
use serde_json::{Value, json};

use crate::data;

pub const STARTUP: Duration = Duration::from_secs(120);
pub const WAIT: Duration = Duration::from_secs(30);
pub const CLI_NAME: &str = "battleplan-cli";

type StartedSessions = Mutex<BTreeMap<String, sessions::Record>>;

pub struct Ctx<'a> {
    pub progress: &'a (dyn Fn(Value) + Sync),
    pub cancel: &'a Arc<AtomicBool>,
    pub local: Option<&'a mut dyn ops::App>,
    pub started: Option<&'a StartedSessions>,
}

pub fn build_id() -> String {
    let stamp = std::env::current_exe().ok().and_then(|exe| std::fs::metadata(exe).ok()).and_then(|meta| meta.modified().ok()).and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |at| at.as_secs());
    format!("{}+{stamp}", app_update::current_version())
}

#[cfg(test)]
fn quiet() -> impl Fn(Value) + Sync {
    |_| {}
}

pub fn user_folders(data: Option<&Path>) -> platform::Folders {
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
    if command.runs == Runs::App {
        for key in ["timeout", "seconds"] {
            if request.number(key).is_some_and(|seconds| !(0.0..=3600.0).contains(&seconds)) {
                return Reply::failed(Failure::usage("args.invalid", format!("--{key} takes a duration from 0 to 3600 seconds.")));
            }
        }
    }
    let window = matches!(request.session(), Some(sessions::WINDOW));
    if command.runs != Runs::App && command.needs_confirm(window, &request.args) && !request.flag("confirm") {
        return Reply::failed(confirm_refusal(command, request));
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

fn resolved_install_dirs(data: Option<&Path>) -> (PathBuf, PathBuf) {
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

fn execute_here(request: &Request, ctx: &mut Ctx<'_>, snapshot: SessionSnapshot) -> Reply {
    let command = request.command;
    if ctx.local.is_none()
        && matches!(
            command.name,
            "recording info" | "recording branches" | "data read" | "data export" | "dev widgets"
        )
    {
        let (game, user) = resolved_install_dirs(request.data.as_deref());
        return content_reader_layers::with_install_dirs(game, user, || {
            dispatch_here(request, ctx, snapshot)
        });
    }
    dispatch_here(request, ctx, snapshot)
}

fn dispatch_here(request: &Request, ctx: &mut Ctx<'_>, snapshot: SessionSnapshot) -> Reply {
    let command = request.command;
    let result = match command.name {
        "schema" => schema(request),
        "library list" => library_list(request),
        "recording info" | "recording branches" => return recording_details(request).unwrap_or_else(Reply::failed),
        "data datasets" => Ok(data::datasets(request.str("match"), request.str("kind"))),
        "data describe" => data::describe(request.str("dataset").unwrap_or_default()),
        "data read" | "data export" => return data_run(request, ctx, app_agent::channel::LONGEST_FRAME, snapshot.data),
        "render" | "export" => return export_command(request, ctx, snapshot.media),
        "session start" => session_start(request, ctx),
        "session list" => session_list(request),
        "session stop" => session_stop(request),
        "record status" | "record start" | "record stop" => return record(request),
        "dev widgets" => return widgets::run(request, ctx),
        name if name.starts_with("dev ") && command.runs != Runs::App => return dev_child(request),
        name if name.starts_with("app ") || command.runs == Runs::App => match ctx.local.as_deref_mut() {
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

pub fn confirm_refusal(command: &registry::Command, request: &Request) -> Failure {
    let what = match command.effect {
        Effect::WritesFile => format!("This writes {}.", request.str("out").unwrap_or("a file")),
        Effect::Records => "This starts or stops recording the game.".to_owned(),
        Effect::DrivesApp => "This changes the user's visible BattlePlan window.".to_owned(),
        Effect::Read | Effect::Sessions => "This changes something the user owns.".to_owned(),
    };
    let hint = if command.effect == Effect::DrivesApp { "Ask the user, then add --confirm; or pass --session default to drive a headless session instead." } else { "Ask the user, then add --confirm." };
    Failure::refused("confirm.required", format!("{what} Ask the user, then add --confirm.")).hint(hint).details(json!({ "effect": command.effect.name() }))
}

fn schema(request: &Request) -> Result<Value, Failure> {
    let names = request.list("command");
    let only = request::resolve_schema_names(&names)?;
    Ok(request::document(&build_id(), &only))
}

fn modified(path: &Path) -> Option<String> {
    std::fs::metadata(path).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|at| sessions::iso(at.as_secs()))
}

fn shared_folders(folders: &platform::Folders) -> std::io::Result<replay_settings::shared_folders::SharedFolders> {
    replay_settings::shared_folders::Store::in_folders(folders)?.peek()
}

pub(crate) fn settings_of(folders: &platform::Folders) -> Result<app_state::settings::Settings, String> {
    let config = folders.config().map_err(|error| error.to_string())?;
    let mut settings = crate::io::read::<app_state::settings::Settings>(&crate::io::Documents::under(&config).settings)?.unwrap_or_default();
    let shared = shared_folders(folders).map_err(|error| error.to_string())?;
    settings.folders.user = shared.user;
    settings.folders.recordings = shared.recordings;
    Ok(settings)
}

fn library_folder(request: &Request) -> Result<PathBuf, Failure> {
    if let Some(folder) = request.path("folder") {
        return Ok(folder);
    }
    let shared = shared_folders(&user_folders(request.data.as_deref())).map_err(|error| Failure::failed("library.unreadable", error.to_string()))?;
    if let Some(folder) = shared.recordings {
        return Ok(folder);
    }
    dashboard_core::config::Config::recording_library().map_err(|error| Failure::unavailable("library.noFolder", format!("No library folder is set and none was given: {error}")).hint("Pass --folder."))
}

fn limit(request: &Request, default: usize) -> usize {
    request.int("limit").map_or(default, |limit| usize::try_from(limit.max(0)).unwrap_or(default))
}

fn library_list(request: &Request) -> Result<Value, Failure> {
    let folder = library_folder(request)?;
    let entries = crate::io::list(&folder).map_err(|why| Failure::failed("library.unreadable", why))?;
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
    use replay::campaign::recorded::{Recorded, Threads};
    let path = recording_of(request)?;
    let cache_root = cache_root_for(request);
    let recorded = Recorded::open_path_immediate_in(&path, Threads::Global, cache_root.as_deref()).map_err(|error| data::open_failure(&path, &error.to_string(), data::Unopened::of(&error)))?;
    let result = if request.command.name == "recording info" {
        recording_info(request, &path, &recorded)
    } else {
        recording_branches(request, &path, &recorded)
    };
    let mut reply = result.map_or_else(Reply::failed, Reply::ok);
    reply.warnings.extend(data::reader::damage_warning(&recorded));
    Ok(reply)
}

fn recording_info(request: &Request, path: &Path, recorded: &replay::campaign::recorded::Recorded) -> Result<Value, Failure> {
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
        "analytics": analytics(&recorded.views),
    });
    let fields = request.list("fields");
    if !fields.is_empty()
        && let Some(object) = out.as_object_mut()
    {
        object.retain(|key, _| fields.iter().any(|field| field == key));
    }
    Ok(out)
}

fn analytics(views: &replay::campaign::recorded::Views) -> Value {
    use app_details::native::{ANALYTICS_NOT_UPDATED, ANALYTICS_STALE, ANALYTICS_STILL_RECORDING, ANALYTICS_THIS_SESSION, ANALYTICS_UPDATING};
    use replay::campaign::recorded::Views;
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

fn refresh_guard(request: &Request, session: Option<&crate::publish::Protection>) -> replay::campaign::recorded::CanWriteIn {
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
        _ => return Err(Failure::usage("args.missing", "Give either --hour, or both --from and --to.").hint(format!("Example: {CLI_NAME} {}", request.command.example))),
    };
    let export = request.command.name == "data export";
    let out = if export { Some(check_out(request, &["json", "csv"], Some(&path))?) } else { None };
    let page = data::PageAsk {
        limit: if request.str("format") == Some("csv") { request.int("limit").map_or(0, |l| usize::try_from(l.max(0)).unwrap_or(0)) } else { limit(request, 200) },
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
        !opened.needs_refresh(&instance) && replay::campaign::file::newest(path).is_ok_and(|current| current.saved == Some(opened.revision) && current.damaged_roots == 0)
    }) {
        Some(opened) => opened,
        None => {
            let replaced = Arc::default();
            let control = replay::campaign::recorded::OpenControl {
                cancel: Some(Arc::clone(ctx.cancel)),
                can_write_in: Some(refresh_guard(request, session)),
                replaced_in_place: Some(Arc::clone(&replaced)),
                cache_root,
                ..Default::default()
            };
            let opened = data::reader::open_for(path, branch, &key.joins, key.show_hidden, Some((&instance, [from, to])), &control, &|| {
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
    let every = request.int("every").map(|hours| u32::try_from(hours.max(1)).unwrap_or(u32::MAX));
    let ask = data::Ask { from, to, every, columns: request.list("columns"), keys: request.list("keys"), sort: request.str("sort").map(str::to_owned), desc: request.flag("desc") };
    let head = data::Header { recording: path.display().to_string(), branch: opened.branch, warnings: warnings.clone() };
    opened.reading.cancel = Some(Arc::clone(ctx.cancel));
    Ok(PreparedData { instance, ask, page, head, key, opened, out })
}

fn return_reader(key: ReaderKey, mut opened: data::reader::Opened) {
    if opened.damage.is_some() {
        return;
    }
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
    let mut reply = Reply::ok(json!({ "path": out, "bytes": bytes, "readings": summary.readings, "rows": summary.rows, "format": if csv { "csv" } else { "json" } }));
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
            prepared.stream(true, page, &mut escaped, ctx).and_then(|_| frame.write_all(b"\"").map_err(|e| Failure::internal(e.to_string())))
        } else {
            prepared.stream(false, page, &mut frame, ctx).map(|_| ())
        };
        if frame.exceeded() {
            return Err(app_agent::channel::reply_too_large());
        }
        result?;
        let value: Value = serde_json::from_slice(frame.bytes()).map_err(|e| Failure::internal(e.to_string()))?;
        if csv {
            return Ok(Reply::ok(json!({ "format": "csv", "csv": value })));
        }
        return Ok(Reply::ok(value));
    }
    if csv {
        let mut text = Vec::new();
        prepared.stream(true, page, &mut text, ctx)?;
        return Ok(Reply::ok(json!({ "format": "csv", "csv": String::from_utf8_lossy(&text) })));
    }
    let progress = |done: usize, of: usize| (ctx.progress)(json!({ "done": done, "of": of, "what": "hours" }));
    data::read_paged(&mut prepared.opened.reading, &prepared.instance, &prepared.ask, &prepared.head, page, &progress).map(Reply::ok)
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
    let (game, user) = resolved_install_dirs(request.data.as_deref());
    content_reader_layers::with_install_dirs(game, user, || stream_cli_data_read_scoped(request, ctx))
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
            Ok(_) => {
                if let Err(error) = out.write_all(b"\"}}\n").and_then(|()| out.flush()) {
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
            failure.class.exit()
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
    let extension = out.extension().map(|extension| extension.to_string_lossy().to_lowercase()).unwrap_or_default();
    if crate::publish::is_recording_name(&out) {
        return Err(refuse("path.isRecording", format!("{} is a recording name; BattlePlan never writes into a recording.", out.display())));
    }
    if !extensions.contains(&extension.as_str()) {
        return Err(refuse("path.extension", format!("--out must end in .{}, not {}.", extensions.join(" or ."), out.display())));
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
    for key in ["size", "date-stamp", "preset", "interface-scale", "camera", "viewport", "crop", "quality", "seam", "follow", "country"] {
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
    for framing in request.list("framing") {
        push("--framing", framing);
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
        let name = if render { crate::args::RENDER } else { crate::args::EXPORT_VIDEO };
        let mut parsed = crate::args::parse_export(name, argv).map_err(|why| Failure::usage("options.invalid", why.lines().next().unwrap_or_default().to_owned()))?;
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

pub fn window_open(data: Option<&Path>) -> bool {
    window_endpoint(data).ok().is_some_and(|name| app_agent::channel::connect(&name, Duration::ZERO).is_ok())
}

fn from_wire(reply: &Value, session: &str) -> Reply {
    let mut reply = Reply::from_envelope(reply).unwrap_or_else(|| Reply::failed(Failure::internal("the session answered with something that isn't an envelope")));
    reply.session = Some(session.to_owned());
    reply
}

pub const REPLY_GRACE: Duration = Duration::from_secs(120);

fn reply_within(request: &Request) -> Option<Duration> {
    if request.command.runs != Runs::App {
        return None;
    }
    let own = match request.command.name {
        "app open" => request.number("timeout").unwrap_or(60.0),
        "app wait" => request.number("timeout").unwrap_or(30.0).max(request.number("seconds").unwrap_or(0.0)),
        _ => request.number("timeout").unwrap_or(10.0),
    };
    Some(Duration::from_secs_f64(own.clamp(0.0, 3600.0)) + WAIT + REPLY_GRACE)
}

fn ask(endpoint: &str, request: &Request, extra: Value, ctx: Option<&Ctx<'_>>) -> Result<Value, std::io::Error> {
    let mut wire = request.wire();
    if let (Some(wire), Some(extra)) = (wire.as_object_mut(), extra.as_object()) {
        wire.extend(extra.clone());
    }
    if let Some(ctx) = ctx && request.command.runs == Runs::SessionOptional {
        return app_agent::channel::ask_cancellable(endpoint, &wire, WAIT, ctx.progress, ctx.cancel);
    }
    let Some(within) = reply_within(request) else { return app_agent::channel::ask(endpoint, &wire, WAIT) };
    let (sent, answer) = std::sync::mpsc::channel();
    let endpoint = endpoint.to_owned();
    let cancel = ctx.map(|ctx| Arc::clone(ctx.cancel)).unwrap_or_default();
    let exchange = Arc::clone(&cancel);
    std::thread::Builder::new().name("battleplan app command".into()).spawn(move || {
        let reply = app_agent::channel::ask_cancellable(&endpoint, &wire, WAIT, &|_| {}, &exchange);
        let _ = sent.send(reply);
    })?;
    answer.recv_timeout(within).unwrap_or_else(|_| {
        cancel.store(true, Ordering::Release);
        Err(std::io::Error::new(std::io::ErrorKind::TimedOut, format!("no answer within {} seconds; the session may be stuck (`session stop` ends it)", within.as_secs())))
    })
}

fn app_route(request: &Request, ctx: &Ctx<'_>) -> Reply {
    let data = request.data.as_deref();
    let id = match request.session() {
        Some(id) => id.to_owned(),
        None if window_open(data) => sessions::WINDOW.to_owned(),
        None => sessions::DEFAULT.to_owned(),
    };
    if id == sessions::WINDOW {
        if request.command.needs_confirm(true, &request.args) && !request.flag("confirm") {
            return Reply::failed(confirm_refusal(request.command, request));
        }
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
    match ask(&endpoint, request, extra.clone(), Some(ctx)) {
        Ok(reply) => from_wire(&reply, sessions::WINDOW),
        Err(error) if error.kind() == std::io::ErrorKind::TimedOut => Reply::failed(Failure::timeout(format!("The window didn't answer: {error}"))),
        Err(_) if ctx.cancel.load(Ordering::Acquire) => Reply::failed(cancelled()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && request.command.name == "app open" && request.flag("launch") => match launch_window(data, &endpoint, ctx.cancel) {
            Ok(()) => ask(&endpoint, request, extra, Some(ctx)).map_or_else(|error| Reply::failed(Failure::unavailable("window.notOpen", format!("The window started but didn't answer: {error}"))), |reply| from_wire(&reply, sessions::WINDOW)),
            Err(failure) => Reply::failed(failure),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Reply::failed(Failure::unavailable("window.notOpen", "No BattlePlan window is open on this data folder.").hint("Pass --session default for a headless session, or `app open FILE --session window --launch --confirm`."))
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
    match ask(&record.pipe, request, json!({ "agent": sessions::agent_name(), "wait": WAIT.as_secs() }), Some(ctx)) {
        Ok(reply) => {
            let mut reply = from_wire(&reply, id);
            reply.warnings.splice(0..0, warnings);
            reply
        }
        Err(error) if error.kind() == std::io::ErrorKind::TimedOut => Reply::failed(Failure::timeout(format!("Session {id} didn't answer: {error}")).hint(format!("`{CLI_NAME} session stop {id}` ends a stuck session."))),
        Err(error) => Reply::failed(Failure::unavailable("session.unknown", format!("Session {id} didn't answer: {error}"))),
    }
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
        std::thread::sleep(Duration::from_millis(100));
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

fn session_list(request: &Request) -> Result<Value, Failure> {
    let agent = sessions::agent_dir()?;
    let only = request.str("id");
    let listed: Vec<Value> = sessions::list(&agent)
        .into_iter()
        .filter(|(id, _)| only.is_none_or(|only| only == id))
        .map(|(id, standing)| {
            let folder = sessions::folder(&agent, &id);
            match standing {
                Standing::Live(record) => json!({ "id": id, "pid": record.pid, "state": "running", "idleMinutes": record.idle_minutes, "build": record.build, "folder": folder, "started": record.started }),
                Standing::Starting => json!({ "id": id, "pid": 0, "state": "starting", "idleMinutes": 0, "build": "", "folder": folder }),
                Standing::Gone(record) => {
                    let log = sessions::run_folder(&folder, record.as_ref().map_or(0, |r| r.run)).join(sessions::LOG);
                    json!({ "id": id, "pid": record.as_ref().map_or(0, |r| r.pid), "state": "gone", "idleMinutes": record.as_ref().map_or(0, |r| r.idle_minutes), "build": record.as_ref().map_or(String::new(), |r| r.build.clone()), "folder": folder, "log": log })
                }
            }
        })
        .collect();
    let open = window_open(request.data.as_deref());
    Ok(json!({ "sessions": listed, "window": { "open": open } }))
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
        std::thread::sleep(Duration::from_millis(100));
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
        std::thread::sleep(Duration::from_millis(300));
        if !matches!(sessions::standing(&folder), Standing::Gone(_)) {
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
    if wanted.is_empty() && !request.flag("all") {
        return Err(Failure::usage("args.missing", "Name the sessions to stop, or pass --all."));
    }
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

pub fn recorder_endpoint() -> Result<String, Failure> {
    app_agent::channel::endpoint("recorder", &[]).map_err(|why| Failure::failed("recorder.pipe", why))
}

fn record(request: &Request) -> Reply {
    let endpoint = match recorder_endpoint() {
        Ok(endpoint) => endpoint,
        Err(failure) => return Reply::failed(failure),
    };
    let asked = |request: &Request| ask(&endpoint, request, json!({}), None).map(|reply| from_wire(&reply, "recorder")).map(|mut reply| {
        reply.session = None;
        reply
    });
    match asked(request) {
        Ok(reply) => reply,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => match request.command.name {
            "record status" => Reply::ok(json!({ "recorder": "notRunning" })),
            "record stop" => Reply::failed(Failure::unavailable("recorder.notRunning", "BattlePlan Recorder isn't running, so nothing is being recorded.")),
            _ => match start_recorder() {
                Ok(()) => asked(request).unwrap_or_else(|error| Reply::failed(Failure::unavailable("recorder.unreachable", format!("BattlePlan Recorder started but didn't answer: {error}")))),
                Err(failure) => Reply::failed(failure),
            },
        },
        Err(error) => Reply::failed(Failure::unavailable("recorder.unreachable", format!("BattlePlan Recorder didn't answer: {error}"))),
    }
}

fn start_recorder() -> Result<(), Failure> {
    #[cfg(windows)]
    {
        let recorder = std::env::current_exe().map_err(|error| Failure::internal(error.to_string()))?.with_file_name(crate::recorder_launch::RECORDER);
        private_std_handles();
        crate::recorder_launch::launch(&mut crate::recorder_launch::command(&recorder)).map_err(|why| Failure::unavailable("recorder.unreachable", why))?;
        let endpoint = recorder_endpoint()?;
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if app_agent::channel::connect(&endpoint, Duration::ZERO).is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Err(Failure::timeout("BattlePlan Recorder didn't open its control pipe within 20 seconds."))
    }
    #[cfg(not(windows))]
    Err(Failure::unavailable("recorder.unreachable", "Recording runs on Windows, where the game runs."))
}

pub struct Executor {
    pub started: StartedSessions,
}

impl app_agent::mcp::Executor for Executor {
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

pub fn cli(argv: Vec<OsString>) -> u8 {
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
        Ok(Asked::Help { command: None, json: false }) => {
            print_text(&request::overview());
            return 0;
        }
        Ok(Asked::Help { command: None, json: true }) => {
            print(&Reply::ok(request::document(&build_id(), &[])).envelope("schema"), false);
            return 0;
        }
        Ok(Asked::Help { command: Some(command), json: false }) => {
            print_text(&request::help(command));
            return 0;
        }
        Ok(Asked::Help { command: Some(command), json: true }) => {
            print(&Reply::ok(request::document(&build_id(), &[command])).envelope("schema"), false);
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
    if request.command.name == "mcp" {
        let executor = Arc::new(Executor { started: StartedSessions::default() });
        return match app_agent::mcp::serve(request.list("groups"), executor, &build_id(), cwd) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{CLI_NAME} mcp: {error}");
                1
            }
        };
    }
    let progress_on = request.progress;
    let progress = move |value: Value| {
        if progress_on {
            let mut err = std::io::stderr().lock();
            let _ = writeln!(err, "{value}");
        }
    };
    let cancel = Arc::default();
    let mut ctx = Ctx { progress: &progress, cancel: &cancel, local: None, started: None };
    if let Some(exit) = stream_cli_data_read(&request, &ctx) {
        return exit;
    }
    let reply = execute(&request, &mut ctx);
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
    let status = registry::find("record status")?;
    let reply = ask(&endpoint, &Request::new(status, Default::default()), json!({}), None).ok()?;
    let state = reply["result"]["recording"]["state"].as_str()?;
    matches!(state, "recording" | "attaching" | "saving").then(|| reply["result"]["recording"]["campaign"].as_str().unwrap_or("a campaign").to_owned())
}

fn dev_child(request: &Request) -> Reply {
    let Ok(exe) = std::env::current_exe() else { return Reply::failed(Failure::internal("this program's own path isn't known")) };
    let mut command = std::process::Command::new(exe.with_file_name(if cfg!(windows) { "battleplan-cli.exe" } else { "battleplan-cli" }));
    command.args(request.command.words()).args(request.list("args"));
    if request.flag("confirm") {
        command.arg("--confirm");
    }
    match command.stdin(std::process::Stdio::null()).output() {
        Ok(output) => {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn request(words: &[&str]) -> Request {
        match request::parse(words.iter().map(OsString::from), Path::new(if cfg!(windows) { r"C:\" } else { "/" })) {
            Ok(Asked::Run(request)) => request,
            _ => panic!("{words:?} parses"),
        }
    }

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn stop_never_claims_a_starting_session_has_already_exited() {
        let agent = Scratch(std::env::temp_dir().join(format!("battleplan-stop-starting-{}", std::process::id())));
        let folder = sessions::folder(&agent.0, "loading");
        let _host = sessions::hold(&folder).unwrap().unwrap();
        let stop = request(&["session", "stop", "--all", "--keep"]);
        assert!(stop_sessions(&agent.0, &stop, Duration::ZERO).is_err());
        assert_eq!(sessions::standing(&folder), Standing::Starting);
    }

    #[test]
    fn a_second_start_leaves_the_starting_sessions_files_alone() {
        let agent = Scratch(std::env::temp_dir().join(format!("battleplan-starting-{}", std::process::id())));
        let folder = sessions::folder(&agent.0, "loading");
        let _host = sessions::hold(&folder).unwrap().unwrap();
        let log = folder.join(sessions::LOG);
        std::fs::write(&log, "preparing").unwrap();
        let failed = launch_session(&agent.0, "loading", &request(&["session", "start", "loading"]), None, &[]).unwrap_err();
        assert_eq!(failed.code, "session.exists");
        assert_eq!(std::fs::read_to_string(log).unwrap(), "preparing");
    }

    #[test]
    fn overflowing_app_timeouts_are_refused_before_selecting_a_session() {
        let req = request(&["app", "open", "not-opened.battleplan", "--session", "window", "--timeout", "1e30"]);
        let reply = execute(&req, &mut Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None });
        assert_eq!(reply.result.unwrap_err().code, "args.invalid");
    }

    #[test]
    fn a_session_refuses_abandoned_or_expired_changes_before_execution() {
        let mut wire = request(&["app", "show", "settings", "--confirm"]).wire();
        let cancel = AtomicBool::new(false);
        wire["wait"] = json!(2);
        assert!(session_request(&wire, Duration::from_secs(1), &cancel).is_ok());
        let refused = |waited| session_request(&wire, waited, &cancel).err().expect("a stale change must not reach the window").code;
        assert_eq!(refused(Duration::from_secs(3)), "session.busy");
        cancel.store(true, Ordering::Release);
        assert_eq!(refused(Duration::ZERO), "request.cancelled");
        let local = request(&["session", "stop", "--all"]).wire();
        assert!(session_request(&local, Duration::ZERO, &AtomicBool::new(false)).is_err());
    }

    #[test]
    fn an_app_command_uses_the_cancellable_session_exchange() {
        use app_agent::channel;
        let name = channel::endpoint("test", &[format!("wait-{}", std::process::id()).as_bytes()]).unwrap();
        let mut listener = channel::Listener::bind(&name).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        std::thread::scope(|scope| {
            let server = scope.spawn(|| {
                let mut stream = listener.accept().unwrap();
                let wire = channel::read_frame(&mut stream).unwrap().unwrap();
                cancel.store(true, Ordering::Release);
                channel::relay(&mut stream, wire, |call| call.finish(json!({"executed":true})), || unreachable!()).unwrap();
            });
            let req = request(&["app", "wait", "--shown", "missing", "--timeout", "30"]);
            let ctx = Ctx { progress: &quiet(), cancel: &cancel, local: None, started: Some(&StartedSessions::default()) };
            let answer = ask(&name, &req, json!({}), Some(&ctx)).unwrap();
            server.join().unwrap();
            assert_eq!(answer["error"]["code"], "request.cancelled", "{answer}");
        });
    }

    #[test]
    fn recording_info_says_how_the_stored_analytics_stand_and_why_they_were_not_brought_up_to_date() {
        use replay::campaign::recorded::Views;
        assert_eq!(analytics(&Views::Current), json!({ "state": "current" }));
        assert_eq!(analytics(&Views::Updating), json!({ "state": "updating", "reason": app_details::native::ANALYTICS_UPDATING }));
        assert_eq!(
            analytics(&Views::Stale { stale_groups: 5, total_groups: 211 }),
            json!({ "state": "stale", "staleGroups": 5, "totalGroups": 211, "reason": app_details::native::ANALYTICS_STALE })
        );
        assert_eq!(analytics(&Views::ThisSession), json!({ "state": "thisSessionOnly", "reason": app_details::native::ANALYTICS_THIS_SESSION }));
        assert_eq!(analytics(&Views::StillRecording), json!({ "state": "stillRecording", "reason": app_details::native::ANALYTICS_STILL_RECORDING }));
        assert_eq!(
            analytics(&Views::NotUpdated("the disk is full".to_owned())),
            json!({ "state": "notUpdated", "reason": app_details::native::ANALYTICS_NOT_UPDATED, "error": "the disk is full" })
        );
    }

    #[test]
    fn cli_and_mcp_hidden_content_switches_reach_the_recording_reader() {
        let root = Scratch(std::env::temp_dir().join(format!("battleplan-hidden-{}", std::process::id())));
        std::fs::create_dir_all(&root.0).unwrap();
        let path = root.0.join("campaign.battleplan");
        dashboard_base::test_fixtures::fixture_recording(&path, b"hidden", 4);
        let cli = request(&["data", "read", path.to_str().unwrap(), "world.factories", "--hour", "0", "--show-hidden"]);
        let args = json!({ "recording": path, "dataset": "world.factories", "hour": 0, "showHidden": true, "out": root.0.join("hidden.csv"), "confirm": true });
        let mcp = request::from_json(registry::find("data export").unwrap(), args.as_object().unwrap(), &root.0).unwrap();
        let ctx = Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None };
        for req in [cli, mcp] {
            let asked = Request::from_wire(&req.wire()).unwrap();
            assert!(prepare_data(&asked, &ctx, None, &mut Vec::new()).unwrap().key.show_hidden, "{}", req.command.name);
        }
    }

    #[test]
    fn a_sampling_interval_wider_than_the_hour_domain_reads_only_the_endpoints() {
        let root = Scratch(std::env::temp_dir().join(format!("battleplan-sampling-{}", std::process::id())));
        std::fs::create_dir_all(&root.0).unwrap();
        let path = root.0.join("campaign.battleplan");
        dashboard_base::test_fixtures::fixture_recording(&path, b"sparse", 8);
        let ctx = Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None };
        for every in ["4294967295", "4294967296", "9223372036854775807"] {
            let req = request(&["data", "read", path.to_str().unwrap(), "world.factories", "--from", "1", "--to", "7", "--every", every]);
            assert_eq!(prepare_data(&req, &ctx, None, &mut Vec::new()).unwrap().ask.hours(), [1, 7], "{every}");
        }
    }

    #[test]
    fn a_warm_read_follows_the_saved_revision_when_a_replacement_keeps_the_timestamp() {
        let root = Scratch(std::env::temp_dir().join(format!("battleplan-warm-revision-{}", std::process::id())));
        std::fs::create_dir_all(&root.0).unwrap();
        let path = root.0.join("campaign.battleplan");
        let replacement = root.0.join("replacement.battleplan");
        dashboard_base::test_fixtures::fixture_recording(&path, b"warm", 4);
        let modified = path.metadata().unwrap().modified().unwrap();
        let read = |hour: &str| {
            let req = request(&["data", "read", path.to_str().unwrap(), "world.factories", "--hour", hour]);
            execute(&req, &mut Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None })
        };
        read("0").result.unwrap();
        dashboard_base::test_fixtures::fixture_recording(&replacement, b"warm", 8);
        std::fs::File::options().write(true).open(&replacement).unwrap().set_modified(modified).unwrap();
        std::fs::rename(&replacement, &path).unwrap();
        assert_eq!(path.metadata().unwrap().modified().unwrap(), modified);
        read("7").result.expect("the longer recording now at this path has an eighth hour");

        std::fs::copy(&path, &replacement).unwrap();
        let mut out = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        let offset = out.metadata().unwrap().len();
        let footer = recording_format::envelope::footer(offset, 4, &recording_format::envelope::root_digest(b"root"));
        out.write_all(b"ruin").unwrap();
        out.write_all(&footer).unwrap();
        drop(out);
        let name = path.to_str().unwrap();
        for req in [
            request(&["recording", "info", name]),
            request(&["recording", "branches", name]),
            request(&["data", "read", name, "world.factories", "--hour", "7"]),
        ] {
            let reply = execute(&req, &mut Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None });
            reply.result.unwrap();
            assert!(reply.warnings.iter().any(|warning| warning.code == "recording.damaged"), "{}", req.command.name);
        }
        let outside = read("8");
        assert_eq!(outside.result.unwrap_err().code, "hour.outside");
        assert!(outside.warnings.iter().any(|warning| warning.code == "recording.damaged"));
        std::fs::rename(replacement, &path).unwrap();
        let healthy = read("7");
        healthy.result.unwrap();
        assert!(healthy.warnings.is_empty(), "replacing a damaged recording with its intact prefix clears the warning");
    }

    #[test]
    fn cli_recording_info_and_branches_open_immediately_without_rewriting_and_data_read_refreshes_or_refuses() {
        use std::io::Write;
        let root = Scratch(std::env::temp_dir().join(format!("battleplan-agent-stale-{}", std::process::id())));
        std::fs::create_dir_all(&root.0).unwrap();
        let data_dir = root.0.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let path = root.0.join("stale.battleplan");
        let campaign = format!("agent-stale-{}", std::process::id());
        dashboard_base::test_fixtures::fixture_recording(&path, campaign.as_bytes(), 4);
        let stale_bytes = std::fs::read(&path).unwrap();

        let info_req = request(&["recording", "info", path.to_str().unwrap(), "--data", data_dir.to_str().unwrap()]);
        let info = execute(&info_req, &mut Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None });
        let info_val = info.result.expect("recording info succeeds");
        assert_eq!(info_val["analytics"]["state"], "stale", "recording info reports stale without rewriting: {info_val}");
        let stale_before = info_val["analytics"]["staleGroups"].as_u64().unwrap_or(0);
        assert!(stale_before >= 1);
        assert_eq!(std::fs::read(&path).unwrap(), stale_bytes, "recording info must not rewrite the file");

        let br_req = request(&["recording", "branches", path.to_str().unwrap(), "--data", data_dir.to_str().unwrap()]);
        let br = execute(&br_req, &mut Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None });
        assert!(br.result.is_ok(), "recording branches succeeds immediately");
        assert_eq!(std::fs::read(&path).unwrap(), stale_bytes, "recording branches must not rewrite the file");

        let ds_name = recorder_forms::cache::expected_groups()
            .into_iter()
            .flat_map(|group| group.mandatory)
            .filter_map(|form_name| {
                let ds = form_name.split('?').next()?.split('#').next()?.to_owned();
                crate::details::reading::registered(&ds).map(|_| ds)
            })
            .next()
            .expect("registered derived dataset");
        let read_req = request(&["data", "read", path.to_str().unwrap(), &ds_name, "--hour", "0", "--data", data_dir.to_str().unwrap()]);
        let read = || execute(&read_req, &mut Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None });
        let refreshed = read();
        assert!(refreshed.result.is_ok(), "data read brings stale form up to date before answering: {:?}", refreshed.result);
        assert_eq!(std::fs::read(&path).unwrap(), stale_bytes, "local form cache never rewrites the recording");
        let after_info = execute(&info_req, &mut Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None }).result.unwrap();
        let stale_after = after_info["analytics"]["staleGroups"].as_u64().unwrap_or(0);
        assert!(stale_after < stale_before, "data read cached at least one group: before={stale_before} after={stale_after}");
        assert!(refreshed.warnings.is_empty(), "local form cache did not replace the recording: {:?}", refreshed.warnings);
        assert!(read().warnings.is_empty(), "a warm read did not replace the recording");

        let open_path = root.0.join("still-recording.battleplan");
        let open_campaign = format!("agent-open-{}", std::process::id());
        dashboard_base::test_fixtures::fixture_recording(&open_path, open_campaign.as_bytes(), 4);
        let cache_root = dashboard_core::config::Config::content_cache_dir_in(&user_folders(Some(&data_dir))).unwrap().join("form-cache");
        let src = replay::campaign::recorded::Recorded::open_path_immediate_in(&open_path, replay::campaign::recorded::Threads::Global, Some(&cache_root)).unwrap();
        let file = src.reader().file().unwrap();
        let mut root_dir = file.root().clone();
        root_dir.open = file.runs().to_vec();
        root_dir.finished = None;
        root_dir.revision += 1;
        drop(src);
        let encoded = root_dir.encode();
        let mut out = std::fs::OpenOptions::new().append(true).open(&open_path).unwrap();
        let offset = out.metadata().unwrap().len();
        let foot = recording_format::envelope::footer(offset, encoded.len() as u64, &recording_format::envelope::root_digest(&encoded));
        out.write_all(&encoded).unwrap();
        out.write_all(&foot).unwrap();
        drop(out);

        let open_info = execute(&request(&["recording", "info", open_path.to_str().unwrap(), "--data", data_dir.to_str().unwrap()]), &mut Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None }).result.unwrap();
        assert_eq!(open_info["analytics"]["state"], "stillRecording");
        let refused = execute(&request(&["data", "read", open_path.to_str().unwrap(), &ds_name, "--hour", "0", "--data", data_dir.to_str().unwrap()]), &mut Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None });
        assert_eq!(refused.result.unwrap_err().code, "data.notUpToDate", "still-recording stale form refuses by name, never prints stale data");
    }

    #[test]
    fn cli_recording_info_reports_updating_and_data_read_waits_while_background_refresh_runs() {
        use std::sync::mpsc;
        let root = Scratch(std::env::temp_dir().join(format!("battleplan-agent-updating-{}", std::process::id())));
        std::fs::create_dir_all(&root.0).unwrap();
        let data_dir = root.0.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let cache_root = dashboard_core::config::Config::content_cache_dir_in(&user_folders(Some(&data_dir))).unwrap().join("form-cache");
        let path = root.0.join("updating.battleplan");
        let campaign = format!("agent-updating-{}", std::process::id());
        dashboard_base::test_fixtures::fixture_recording(&path, campaign.as_bytes(), 4);

        let ds_name = recorder_forms::cache::expected_groups()
            .into_iter()
            .flat_map(|group| group.mandatory)
            .filter_map(|form_name| {
                let ds = form_name.split('?').next()?.split('#').next()?.to_owned();
                crate::details::reading::registered(&ds).map(|_| ds)
            })
            .next()
            .expect("registered derived dataset");

        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let entered_tx = Mutex::new(Some(entered_tx));
        let release_rx = Mutex::new(Some(release_rx));
        let bg_path = path.clone();
        let bg_cache = cache_root;
        let bg = std::thread::spawn(move || {
            let control = replay::campaign::recorded::OpenControl {
                cancel: None,
                progress: Some(Arc::new(move |_| {
                    if let Some(tx) = entered_tx.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                    if let Some(rx) = release_rx.lock().unwrap().take() {
                        let _ = rx.recv();
                    }
                })),
                cache_root: Some(bg_cache),
                ..Default::default()
            };
            replay::campaign::recorded::Recorded::refresh_in_background(&bg_path, replay::campaign::recorded::Threads::Global, &control, || {})
        });

        entered_rx.recv().expect("background refresh entered rebuild");
        let info_req = request(&["recording", "info", path.to_str().unwrap(), "--data", data_dir.to_str().unwrap()]);
        let info = execute(&info_req, &mut Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None }).result.unwrap();
        assert_eq!(info["analytics"]["state"], "updating", "recording info reports updating while background refresh holds the lock: {info}");

        assert!(crate::details::reading::registered(&ds_name).is_some(), "the fixture's derived form {ds_name} is a dataset data read answers");
        let cli_path = path;
        let cli_data = data_dir;
        let (waiting_tx, waiting_rx) = mpsc::channel();
        let reader_thread = std::thread::spawn(move || {
            let req = request(&["data", "read", cli_path.to_str().unwrap(), &ds_name, "--hour", "0", "--data", cli_data.to_str().unwrap()]);
            let progress = move |value: Value| {
                if value["what"] == "waiting" {
                    let _ = waiting_tx.send(value);
                }
            };
            execute(&req, &mut Ctx { progress: &progress, cancel: &Arc::default(), local: None, started: None })
        });
        let waiting = waiting_rx.recv().expect("data read reports that it waits for the running update");
        assert_eq!(waiting["reason"], app_details::native::ANALYTICS_UPDATING);
        let _ = release_tx.send(());

        bg.join().expect("bg join").expect("bg refresh succeeds");
        let reply = reader_thread.join().expect("reader join");
        assert!(reply.result.is_ok(), "data read waited for the running update and answered with current data: {:?}", reply.result);
        assert!(reply.warnings.is_empty(), "the background task cached the analytics, not this read");
    }

    #[test]
    fn a_data_export_respects_a_competing_destination_until_overwrite_is_confirmed() {
        let root = Scratch(std::env::temp_dir().join(format!("battleplan-export-race-{}", std::process::id())));
        std::fs::create_dir_all(&root.0).unwrap();
        let path = root.0.join("campaign.battleplan");
        dashboard_base::test_fixtures::fixture_recording(&path, b"race", 4);
        let out = root.0.join("facts.csv");
        let mut args = vec!["data", "export", path.to_str().unwrap(), "world.factories", "--from", "0", "--to", "3", "--out", out.to_str().unwrap(), "--confirm"];
        let competing = |step: Value| {
            if step["done"] == 0 {
                std::fs::write(&out, b"other export").unwrap();
            }
        };
        let result = execute(&request(&args), &mut Ctx { progress: &competing, cancel: &Arc::default(), local: None, started: None });
        assert_eq!(std::fs::read(&out).unwrap(), b"other export");
        assert_eq!(result.result.unwrap_err().code, "path.exists");
        args.push("--overwrite");
        execute(&request(&args), &mut Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None }).result.unwrap();
        assert!(std::fs::read(&out).unwrap().starts_with(b"hour,date,"));
        assert_eq!(std::fs::read_dir(&root.0).unwrap().count(), 2);
    }

    #[test]
    fn cancelling_a_data_export_at_progress_keeps_the_previous_file_and_stops_reading() {
        let root = Scratch(std::env::temp_dir().join(format!("battleplan-export-cancel-{}", std::process::id())));
        std::fs::create_dir_all(&root.0).unwrap();
        let path = root.0.join("campaign.battleplan");
        dashboard_base::test_fixtures::fixture_recording(&path, b"cancel", 8);
        for name in ["facts.json", "facts.csv"] {
            let out = root.0.join(name);
            std::fs::write(&out, b"previous").unwrap();
            let req = request(&["data", "export", path.to_str().unwrap(), "world.factories", "--from", "0", "--to", "7", "--out", out.to_str().unwrap(), "--confirm", "--overwrite"]);
            let cancel = Arc::new(AtomicBool::new(false));
            let progress = |step: Value| {
                if step["done"] == 1 {
                    cancel.store(true, Ordering::Release);
                }
                assert_ne!(step["done"], 2, "read another hour after cancellation");
            };
            let result = execute(&req, &mut Ctx { progress: &progress, cancel: &cancel, local: None, started: None });
            assert_eq!(result.result.unwrap_err().code, "request.cancelled");
            assert_eq!(std::fs::read(out).unwrap(), b"previous");
        }
        assert_eq!(std::fs::read_dir(&root.0).unwrap().count(), 3);
    }

    #[test]
    fn a_cli_export_through_the_window_relays_progress_and_cancellation() {
        use app_agent::channel;
        let root = Scratch(std::env::temp_dir().join(format!("bp-progress-{}", std::process::id())));
        let endpoint = window_endpoint(Some(&root.0)).unwrap();
        let mut listener = channel::Listener::bind(&endpoint).unwrap();
        let path = root.0.join("campaign.battleplan");
        dashboard_base::test_fixtures::fixture_recording(&path, b"window-progress", 4);
        let out = root.0.join("facts.csv");
        std::fs::write(&out, b"previous").unwrap();
        let req = request(&[
            "data", "export", path.to_str().unwrap(), "world.factories", "--from", "0", "--to", "3", "--out", out.to_str().unwrap(),
            "--session", "window", "--data", root.0.to_str().unwrap(), "--confirm", "--overwrite", "--progress",
        ]);
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = |step: Value| {
            if step["done"] == 1 {
                cancel.store(true, Ordering::Release);
            }
        };
        let reply = std::thread::scope(|scope| {
            let (sent, calls) = std::sync::mpsc::channel();
            scope.spawn(move || {
                let mut stream = listener.accept().unwrap();
                let wire = channel::read_frame(&mut stream).unwrap().unwrap();
                channel::relay(&mut stream, wire, |call| sent.send(call).unwrap(), || unreachable!()).unwrap();
            });
            let client = scope.spawn(|| execute(&req, &mut Ctx { progress: &progress, cancel: &cancel, local: None, started: None }));
            let call = calls.recv_timeout(WAIT).unwrap();
            let asked = session_request(&call.request, call.at.elapsed(), &call.cancel).unwrap();
            let mut ctx = Ctx { progress: &|step| call.progress(step), cancel: &call.cancel, local: None, started: None };
            let reply = execute_here(&asked, &mut ctx, SessionSnapshot::default());
            call.finish(reply.into_envelope(asked.command.name));
            client.join().unwrap()
        });
        assert!(cancel.load(Ordering::Acquire), "the CLI did not receive session progress");
        assert_eq!(reply.result.unwrap_err().code, "request.cancelled");
        assert!(std::fs::read(out).unwrap() == b"previous", "the cancelled export replaced its destination");
    }

    #[test]
    fn a_session_read_that_would_exceed_the_frame_limit_points_to_paging_or_export() {
        let root = Scratch(std::env::temp_dir().join(format!("battleplan-agent-reply-{}", std::process::id())));
        std::fs::create_dir_all(&root.0).unwrap();
        let path = root.0.join("campaign.battleplan");
        dashboard_base::test_fixtures::fixture_recording(&path, b"bound", 4);
        let ctx = Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None };
        for kind in ["json", "csv"] {
            let req = request(&["data", "read", path.to_str().unwrap(), "world.factories", "--from", "0", "--to", "3", "--session", "warm", "--format", kind, "--limit", "0"]);
            let mut reply = data_run(&req, &ctx, app_agent::channel::LONGEST_FRAME, None);
            reply.session = Some("warm".into());
            let bytes = serde_json::to_vec(&reply.envelope("data read")).unwrap().len();
            let error = data_run(&req, &ctx, bytes - 1, None).result.unwrap_err();
            assert_eq!(error.code, "session.replyTooLarge");
            assert!(error.hint.unwrap().contains("data export"));
            assert_eq!(data_run(&req, &ctx, bytes, None).result.unwrap(), reply.result.unwrap());
        }
    }

    #[test]
    fn a_write_needs_confirm_an_existing_file_needs_overwrite_and_the_extension_must_fit() {
        let root = Scratch(std::env::temp_dir().join(format!("battleplan-agent-out-{}", std::process::id())));
        std::fs::create_dir_all(&root.0).unwrap();
        let out = root.0.join("picture.png");
        let words = |extra: &[&str]| {
            let mut all = vec!["render", "a.battleplan", "--target", "map", "--hour", "1", "--out", out.to_str().unwrap()];
            all.extend_from_slice(extra);
            request(&all)
        };
        let unconfirmed = execute(&words(&[]), &mut Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None });
        assert_eq!(unconfirmed.result.as_ref().unwrap_err().code, "confirm.required", "nothing runs before --confirm");
        assert_eq!(unconfirmed.exit(), 3);
        assert!(check_out(&words(&["--confirm"]), &["png"], None).is_ok());
        std::fs::write(&out, b"kept").unwrap();
        assert_eq!(check_out(&words(&["--confirm"]), &["png"], None).unwrap_err().code, "path.exists");
        assert!(check_out(&words(&["--confirm", "--overwrite"]), &["png"], None).is_ok());
        let wrong = root.0.join("picture.docx");
        let docx = request(&["render", "a.battleplan", "--target", "map", "--hour", "1", "--out", wrong.to_str().unwrap(), "--confirm"]);
        assert_eq!(check_out(&docx, &["png"], None).unwrap_err().code, "path.extension");
        let recording = root.0.join("x.battleplan");
        let into = request(&["data", "export", "a.battleplan", "w", "--hour", "1", "--out", recording.to_str().unwrap(), "--confirm"]);
        assert_eq!(check_out(&into, &["json", "csv"], None).unwrap_err().code, "path.isRecording");
        let user = platform::Folders::from_env().data().unwrap().join("x.png");
        let inside = request(&["render", "a.battleplan", "--target", "map", "--hour", "1", "--out", user.to_str().unwrap(), "--confirm"]);
        if user.parent().is_some_and(Path::is_dir) {
            assert_eq!(check_out(&inside, &["png"], None).unwrap_err().code, "path.protected", "the user's BattlePlan data is never an export target");
        }
    }

    #[test]
    fn the_export_options_reach_the_existing_validated_parser() {
        let out = std::env::temp_dir().join("loop.gif");
        let looped = request(&["export", "a.battleplan", "--target", "map", "--from", "10", "--to", "90", "--out", out.to_str().unwrap(), "--confirm", "--seam", "pingpong", "--join", "4:3", "--fps", "15"]);
        let argv = export_argv(&looped, &out).unwrap();
        let parsed = crate::args::parse_export(crate::args::EXPORT_VIDEO, argv).unwrap();
        assert!(matches!(parsed.media, crate::args::Media::Video { from: 10, to: 90, fps: 15, looped: Some((app_state::export::LoopFormat::Gif, app_state::export::Seam::PingPong)), .. }), "{:?}", parsed.media);
        assert_eq!(parsed.joins.get("4").map(String::as_str), Some("3"), "--join CHILD:PARENT reaches the export as the app names histories");
        let widget = request(&["export", "a.battleplan", "--target", "widget:7", "--from", "10", "--to", "90", "--out", out.to_str().unwrap(), "--confirm"]);
        let refused = export_argv(&widget, &out).unwrap_err();
        assert_eq!((refused.code.as_str(), refused.message.as_str()), ("target.invalid", "a widget is named by its page as well as its number: widget:PAGE/N"), "a target is refused as the target, though its words never name --target");
        let root = Scratch(std::env::temp_dir().join(format!("battleplan-agent-export-options-{}", std::process::id())));
        std::fs::create_dir_all(&root.0).unwrap();
        let recording = root.0.join("a.battleplan");
        std::fs::write(&recording, b"never opened").unwrap();
        let out = root.0.join("followed.mp4");
        let followed = request(&["export", recording.to_str().unwrap(), "--target", "map", "--from", "10", "--to", "90", "--out", out.to_str().unwrap(), "--confirm", "--follow", "front"]);
        let reply = export_command(&followed, &Ctx { progress: &quiet(), cancel: &Arc::default(), local: None, started: None }, None);
        let refused = reply.result.unwrap_err();
        assert_eq!((refused.code.as_str(), refused.message.as_str()), ("options.invalid", "battleplan export-video needs --country with --follow"), "an option is refused as an option, though the usage after it names --target");
    }

    #[test]
    fn a_session_that_stops_before_it_is_ready_is_a_graphics_failure_only_by_its_exit_code() {
        #[cfg(windows)]
        fn exited(code: u8) -> std::process::ExitStatus {
            std::os::windows::process::ExitStatusExt::from_raw(u32::from(code))
        }
        #[cfg(unix)]
        fn exited(code: u8) -> std::process::ExitStatus {
            std::os::unix::process::ExitStatusExt::from_raw(i32::from(code) << 8)
        }
        let run = Scratch(std::env::temp_dir().join(format!("battleplan-agent-unstarted-{}", std::process::id())));
        std::fs::create_dir_all(&run.0).unwrap();
        std::fs::write(run.0.join(sessions::LOG), "battleplan-cli session-host: NDefines.NGraphics.CAMERA_ZOOM_SPEED is not three numbers\n").unwrap();
        let mod_define = failed_to_start(&run.0, Some(exited(1)));
        assert_eq!(mod_define.code, "session.failedToStart", "a log naming graphics is not a graphics failure: {}", mod_define.message);
        assert!(mod_define.message.ends_with("NDefines.NGraphics.CAMERA_ZOOM_SPEED is not three numbers"), "{}", mod_define.message);
        assert_eq!(failed_to_start(&run.0, Some(exited(host::NO_GPU))).code, "gpu.unavailable");
    }
}
