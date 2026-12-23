
use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};

use app_shell::update_host::{CloseCoordinator, DraftStatus, PipeHost, SessionEnding, UpdateBackend, UpdateHost, initial_disabled};
use app_state::app::{App, AppEffect, AppEvent, Start};
use app_state::leaving::{Leave, Leaving, LeavingEvent, Unsaved};
use app_state::notice::Restored;
use app_state::settings::{Channel as SettingsChannel, PathSyntax, Theme, ThemeEvent};
use app_state::update::{Found, Offer, Updating};
use app_state::Token;
use replay_settings::exit::{Exit, What};
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, OPEN_EXISTING, ReadFile};
use windows_sys::Win32::System::Pipes::{CallNamedPipeW, NMPWAIT_WAIT_FOREVER, PIPE_READMODE_MESSAGE, SetNamedPipeHandleState, TransactNamedPipe, WaitNamedPipeW};

fn test_app(updates_off: Option<String>) -> App {
    let start = Start {
        catalogue: app_shell::catalogue::build(),
        pages: Restored::Missing,
        settings: Restored::Missing,
        session: app_state::settings::Folders::default(),
        set_aside: app_state::settings::Folders::default(),
        notes: Restored::Missing,
        simulator: Restored::Missing,
        updates_off,
        content_ready: true,
        launch: None,
        paths: PathSyntax::Windows,
        grid: app_state::layout::GridMetrics { row: 48.0, gap: 8.0, least: 300.0 },
    };
    let (app, _) = App::new(start);
    app
}

fn fresh_exit() -> &'static Exit {
    Box::leak(Box::new(Exit::new()))
}

fn pipe_name(test: &str) -> String {
    format!(r"\\.\pipe\BattlePlan.shutdown.{}.{test}", std::process::id())
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn raw_pipe_call(name: &str, request: u8) -> Option<Vec<u8>> {
    let name = wide(name);
    let mut reply = [0_u8; 1024];
    let mut read = 0_u32;
    // SAFETY: `name` is NUL-terminated UTF-16 and `reply` is valid writable memory.
    let ok = unsafe {
        CallNamedPipeW(
            name.as_ptr(),
            (&raw const request).cast(),
            1,
            reply.as_mut_ptr().cast(),
            reply.len() as u32,
            &raw mut read,
            NMPWAIT_WAIT_FOREVER,
        )
    } != 0;
    ok.then(|| reply[..read as usize].to_vec())
}

fn setup_close_call(name: &str) -> (u8, Option<String>) {
    let name = wide(name);
    // SAFETY: standard Win32 message-mode named-pipe transaction against this test's pipe.
    unsafe {
        WaitNamedPipeW(name.as_ptr(), NMPWAIT_WAIT_FOREVER);
        let pipe = CreateFileW(
            name.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        assert_ne!(pipe, INVALID_HANDLE_VALUE, "setup connects to dashboard pipe");
        let mode = PIPE_READMODE_MESSAGE;
        SetNamedPipeHandleState(pipe, &raw const mode, std::ptr::null(), std::ptr::null());
        let request = app_update::control::CLOSE;
        let mut status = [0_u8; 4];
        let mut read = 0_u32;
        let answered = TransactNamedPipe(
            pipe,
            (&raw const request).cast::<c_void>(),
            1,
            status.as_mut_ptr().cast(),
            4,
            &raw mut read,
            std::ptr::null_mut(),
        ) != 0;
        assert!(answered && read == 1);
        let mut reason = [0_u16; 1023];
        let mut rread = 0_u32;
        let explained = status[0] == app_update::control::REFUSED
            && ReadFile(pipe, reason.as_mut_ptr().cast(), 2046, &raw mut rread, std::ptr::null_mut()) != 0;
        CloseHandle(pipe);
        let text = explained.then(|| {
            let units = &reason[..rread as usize / 2];
            assert_ne!(units.last().copied(), Some(0));
            String::from_utf16_lossy(units)
        });
        (status[0], text)
    }
}

struct WakeGate {
    state: Mutex<(bool, bool)>,
    changed: Condvar,
}

impl WakeGate {
    fn new() -> Arc<Self> {
        Arc::new(Self { state: Mutex::new((false, false)), changed: Condvar::new() })
    }

    fn wake(&self) {
        self.state.lock().unwrap().0 = true;
        self.changed.notify_all();
    }

    fn stop(&self) {
        self.state.lock().unwrap().1 = true;
        self.changed.notify_all();
    }

    fn wait(&self) -> bool {
        let mut guard = self.state.lock().unwrap();
        while !guard.0 && !guard.1 {
            guard = self.changed.wait(guard).unwrap();
        }
        guard.0 = false;
        !guard.1
    }
}

fn begin_dirty_theme() -> AppEvent {
    let draft = Theme { id: "draft-1".into(), name: "Custom Draft".into(), ..app_state::look::built_in_theme(app_state::look::reference()) };
    AppEvent::Theme(ThemeEvent::Begin { base: None, draft, half: app_state::settings::Half::Dark })
}

#[test]
fn dirty_state_prompt_queued_event_and_uncommitted_write_never_produce_y_on_control_pipe() {
    app_shell::install();
    let exit = fresh_exit();
    let coordinator = Arc::new(CloseCoordinator::with_exit(exit, false));
    let gate = WakeGate::new();
    let wake_gate = Arc::clone(&gate);
    coordinator.set_wake(Arc::new(move || wake_gate.wake()));

    let pipe = pipe_name("dirty");
    let server = app_update::control::serve_pipe(&pipe, Arc::new(PipeHost(Arc::clone(&coordinator)))).unwrap();
    coordinator.set_custom_server(server);

    let pending_events: Arc<Mutex<VecDeque<AppEvent>>> = Arc::new(Mutex::new(VecDeque::new()));
    let hold_frame = Arc::new((Mutex::new(false), Condvar::new()));
    let frame_events = Arc::clone(&pending_events);
    let frame_gate = Arc::clone(&gate);
    let frame_coord = Arc::clone(&coordinator);
    let frame_hold = Arc::clone(&hold_frame);

    let frame = std::thread::spawn(move || {
        let mut app = test_app(initial_disabled());
        let mut shell_exit = false;
        while frame_gate.wait() {
            {
                let mut held = frame_hold.0.lock().unwrap();
                while *held {
                    held = frame_hold.1.wait(held).unwrap();
                }
            }
            loop {
                let next = frame_events.lock().unwrap().pop_front();
                let Some(event) = next else { break };
                let _ = app.step(event);
            }
            assert!(frame_coord.poll(&mut app, &mut shell_exit).is_empty());
            if shell_exit {
                break;
            }
        }
        (app, shell_exit)
    });

    pending_events.lock().unwrap().push_back(begin_dirty_theme());
    gate.wake();
    let q_bytes = raw_pipe_call(&pipe, app_update::control::QUERY).unwrap();
    assert_eq!(q_bytes[0], app_update::control::BUSY);
    assert_ne!(q_bytes.last().copied(), Some(0));
    let q_text = String::from_utf8(q_bytes[1..].to_vec()).unwrap();
    assert!(q_text.contains("Custom Draft"), "{q_text}");

    let (status, reason) = setup_close_call(&pipe);
    assert_eq!(status, app_update::control::REFUSED);
    assert!(reason.as_deref().is_some_and(|r| r.contains("Custom Draft")), "{reason:?}");
    assert!(!exit.sealed(), "refused close does not seal exit");

    pending_events.lock().unwrap().push_back(AppEvent::Leave(Leave::Close));
    gate.wake();
    let (status, reason) = setup_close_call(&pipe);
    assert_eq!(status, app_update::control::REFUSED, "an open leaving prompt cannot produce Y");
    assert!(reason.as_deref().is_some_and(|r| r.contains("Custom Draft")), "{reason:?}");

    pending_events.lock().unwrap().push_back(AppEvent::Leaving(LeavingEvent::Stay));
    pending_events.lock().unwrap().push_back(AppEvent::Theme(ThemeEvent::Cancel));
    gate.wake();

    let receipt = exit.admit(What::Change).unwrap();
    let q_bytes = raw_pipe_call(&pipe, app_update::control::QUERY).unwrap();
    assert_eq!(q_bytes[0], app_update::control::BUSY);
    let (status, reason) = setup_close_call(&pipe);
    assert_eq!(status, app_update::control::REFUSED, "an uncommitted write receipt cannot produce Y");
    assert!(reason.is_some());
    drop(receipt);

    *hold_frame.0.lock().unwrap() = true;
    pending_events.lock().unwrap().push_back(begin_dirty_theme());
    let pipe_for_race = pipe;
    let race = std::thread::spawn(move || setup_close_call(&pipe_for_race));
    while !coordinator.has_pending() {
        std::thread::yield_now();
    }
    *hold_frame.0.lock().unwrap() = false;
    hold_frame.1.notify_all();
    gate.wake();
    let (status, reason) = race.join().unwrap();
    assert_eq!(status, app_update::control::REFUSED, "a queued edit event drained before C cannot produce Y");
    assert!(reason.as_deref().is_some_and(|r| r.contains("Custom Draft")), "{reason:?}");

    gate.stop();
    let (_, shell_exit) = frame.join().unwrap();
    assert!(!shell_exit);
    coordinator.finish_shutdown();
}

#[test]
fn a_timed_out_setup_close_leaves_the_app_running_when_the_frame_resumes() {
    app_shell::install();
    let exit = fresh_exit();
    let coordinator = CloseCoordinator::with_exit(exit, false);
    let mut app = test_app(initial_disabled());
    let mut shell_exit = false;

    assert!(coordinator.close_for_update_within(std::time::Duration::ZERO).is_err());
    assert!(coordinator.poll(&mut app, &mut shell_exit).is_empty());
    assert!(!shell_exit && !coordinator.committed() && !exit.sealed());
    assert_eq!(app.leaving(), &Leaving::Staying);
    coordinator.finish_shutdown();
}

#[test]
fn setup_close_saves_the_playhead_and_can_be_retried_when_it_is_saved() {
    use app_state::document::{SaveEffect, SaveEvent};
    use app_state::playback::PlaybackEvent;
    use app_state::session::{Branch, CampaignEffect, CampaignEvent, Recording, RecordingId};
    use playback_clock::Extent;

    app_shell::install();
    let exit = fresh_exit();
    let coordinator = CloseCoordinator::with_exit(exit, false);
    let gate = WakeGate::new();
    let wake = Arc::clone(&gate);
    coordinator.set_wake(Arc::new(move || wake.wake()));
    let mut app = test_app(initial_disabled());
    let mut shell_exit = false;
    let path = std::env::temp_dir().join("campaign.battleplan");
    let opened = app.step(AppEvent::Open(path.clone())).effects();
    let (role, token) = opened.iter().find_map(|effect| match effect {
        AppEffect::Campaign(role, CampaignEffect::Open { token, .. }) => Some((*role, *token)),
        _ => None,
    }).unwrap();
    let id = RecordingId("campaign".into());
    let recording = Recording {
        id: id.clone(),
        origin: "capture".into(),
        revision: "first".into(),
        path,
        name: "Campaign".into(),
        branches: vec![Branch { id: 1, player_slot: None, extent: Extent { first: 0, last: 100 }, main: true, fork: None, gaps: vec![], joins: vec![] }],
        notices: vec![],
        map_levels: Default::default(),
    };
    assert!(app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording })).applied());
    assert!(app.step(AppEvent::Playback(PlaybackEvent::Seek(42))).applied());
    assert!(app.unsaved().is_empty());

    let close = |app: &mut App, shell_exit: &mut bool| std::thread::scope(|scope| {
        let request = scope.spawn(|| coordinator.close_for_update());
        gate.wait();
        for effect in coordinator.poll(app, shell_exit) {
            if let AppEffect::Notes(SaveEffect::Write { token, .. }) = effect {
                assert!(app.step(AppEvent::NotesWrite(SaveEvent::Written(token))).applied());
            }
        }
        request.join().unwrap()
    });
    let refused = close(&mut app, &mut shell_exit).unwrap_err();
    assert!(refused.contains("campaign notes"), "{refused}");
    assert!(!shell_exit && !exit.sealed());
    assert_eq!(app.leaving(), &Leaving::Staying);
    assert!(app.unsaved().is_empty(), "the frame must receive and complete the save requested by close");
    assert_eq!(app.notes().disk().of(&id).unwrap().place.as_ref().unwrap().hour, 42);
    close(&mut app, &mut shell_exit).unwrap();
    assert!(shell_exit && exit.sealed());
    coordinator.finish_shutdown();
}

#[test]
fn clean_state_returns_idle_then_commits_exit_on_close_and_acknowledges_repeat_close() {
    app_shell::install();
    let exit = fresh_exit();
    let coordinator = Arc::new(CloseCoordinator::with_exit(exit, false));
    let gate = WakeGate::new();
    let wake_gate = Arc::clone(&gate);
    coordinator.set_wake(Arc::new(move || wake_gate.wake()));

    let pipe = pipe_name("clean");
    let server = app_update::control::serve_pipe(&pipe, Arc::new(PipeHost(Arc::clone(&coordinator)))).unwrap();
    coordinator.set_custom_server(server);

    let frame_gate = Arc::clone(&gate);
    let frame_coord = Arc::clone(&coordinator);
    let frame = std::thread::spawn(move || {
        let mut app = test_app(initial_disabled());
        let mut shell_exit = false;
        while frame_gate.wait() {
            let _ = frame_coord.poll(&mut app, &mut shell_exit);
            if shell_exit {
                break;
            }
        }
        (app, shell_exit)
    });

    assert_eq!(raw_pipe_call(&pipe, app_update::control::QUERY), Some(vec![app_update::control::FREE]));
    assert_eq!(setup_close_call(&pipe), (app_update::control::CLOSING, None));
    assert!(coordinator.committed());
    assert!(exit.sealed());
    assert_eq!(setup_close_call(&pipe), (app_update::control::CLOSING, None), "repeat close acknowledges Y while closing");

    let (app, shell_exit) = frame.join().unwrap();
    assert!(shell_exit);
    assert!(matches!(app.leaving(), Leaving::Going { kind: Leave::Close, .. }));

    coordinator.finish_shutdown();
    assert!(coordinator.is_done());
    assert_eq!(raw_pipe_call(&pipe, app_update::control::QUERY), None, "pipe stops during shutdown");
}

struct ScriptedBackend {
    coordinator: Arc<CloseCoordinator>,
    install_attempts: AtomicUsize,
    fail_first_install: AtomicBool,
    check_calls: AtomicUsize,
    channel_saved: Mutex<Vec<SettingsChannel>>,
}

impl UpdateBackend for ScriptedBackend {
    fn disabled(&self) -> Option<String> {
        None
    }

    fn save_channel(&self, channel: SettingsChannel) -> Result<Option<String>, String> {
        self.channel_saved.lock().unwrap().push(channel);
        Ok(None)
    }

    fn check(&self) -> Result<Found, String> {
        self.check_calls.fetch_add(1, Ordering::SeqCst);
        Ok(Found::Available { version: "0.2.0".into(), offer: Offer::Update })
    }

    fn download(&self, progress: Box<dyn Fn(u8) + Send + Sync>) -> Result<Option<String>, String> {
        progress(25);
        progress(100);
        Ok(None)
    }

    fn install(&self) -> Result<(), String> {
        let attempt = self.install_attempts.fetch_add(1, Ordering::SeqCst);
        self.coordinator.install(|| {
            if attempt == 0 && self.fail_first_install.load(Ordering::Acquire) {
                Err("setup launch failed before commit".into())
            } else {
                Ok(())
            }
        })
    }
}

#[test]
fn update_host_runs_off_thread_delivers_token_matched_progress_and_rolls_back_on_failed_restart() {
    app_shell::install();
    let exit = fresh_exit();
    let coordinator = Arc::new(CloseCoordinator::with_exit(exit, false));
    let gate = WakeGate::new();
    let wake_gate = Arc::clone(&gate);
    let backend = Arc::new(ScriptedBackend {
        coordinator: Arc::clone(&coordinator),
        install_attempts: AtomicUsize::new(0),
        fail_first_install: AtomicBool::new(true),
        check_calls: AtomicUsize::new(0),
        channel_saved: Mutex::new(Vec::new()),
    });
    let dir = std::env::temp_dir().join(format!("battleplan-update-host-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut host = UpdateHost::with_backend(
        dir.clone(),
        Arc::new(move || wake_gate.wake()),
        Arc::clone(&coordinator),
        Arc::clone(&backend) as Arc<dyn UpdateBackend>,
    );

    let mut app = test_app(None);
    let mut shell_exit = false;
    let drive = |app: &mut App, host: &mut UpdateHost, gate: &WakeGate, shell_exit: &mut bool, start: AppEvent| {
        let mut queue = VecDeque::from([start]);
        while let Some(event) = queue.pop_front() {
            let outcome = app.step(event);
            for effect in outcome.effects() {
                match effect {
                    AppEffect::Update(u) => host.handle(u, app.settings()),
                    AppEffect::Exit => *shell_exit = true,
                    _ => {}
                }
            }
        }
        while !host.has_pending() {
            gate.wait();
        }
        for event in host.take_events() {
            let _ = app.step(AppEvent::Update(event));
        }
        assert!(host.poll_close_requests(app, shell_exit).is_empty());
    };

    drive(&mut app, &mut host, &gate, &mut shell_exit, AppEvent::Update(app_state::update::UpdateEvent::Check));
    assert!(matches!(app.update().state(), Updating::Available { version, offer: Offer::Update } if version == "0.2.0"));

    let outcome = app.step(AppEvent::Update(app_state::update::UpdateEvent::Download));
    for effect in outcome.effects() {
        if let AppEffect::Update(u) = effect {
            host.handle(u, app.settings());
        }
    }
    let mut saw_progress = Vec::new();
    while !matches!(app.update().state(), Updating::Downloaded { .. }) {
        if !host.has_pending() {
            gate.wait();
        }
        for event in host.take_events() {
            if let app_state::update::UpdateEvent::Progress { percent, .. } = event {
                saw_progress.push(percent);
            }
            let _ = app.step(AppEvent::Update(event));
        }
    }
    assert_eq!(saw_progress, vec![25, 100]);

    assert!(app.step(AppEvent::Leave(Leave::Restart)).effects().is_empty(), "the restart asks first");
    drive(&mut app, &mut host, &gate, &mut shell_exit, AppEvent::Leaving(LeavingEvent::Discard));
    assert!(!shell_exit, "failed launch does not exit");
    assert!(!exit.sealed(), "failed launch leaves exit unsealed");
    assert_eq!(*app.leaving(), Leaving::Staying, "Leaving returns to Staying after RestartFailed");
    assert!(matches!(app.update().state(), Updating::InstallFailed { why, .. } if why.contains("setup launch failed")));
    assert!(coordinator.write_preference(&dir.join("probe.json"), b"{}").is_ok(), "writes still admitted after failed restart");

    assert!(app.step(AppEvent::Leave(Leave::Restart)).effects().is_empty(), "the restart asks first");
    drive(&mut app, &mut host, &gate, &mut shell_exit, AppEvent::Leaving(LeavingEvent::Discard));
    assert!(shell_exit, "successful launch commits exit");
    assert!(exit.sealed());
    assert!(coordinator.committed());
    assert_eq!(backend.install_attempts.load(Ordering::SeqCst), 2);

    host.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dirty_restart_prompts_user_and_only_installs_after_explicit_discard() {
    app_shell::install();
    let exit = fresh_exit();
    let coordinator = Arc::new(CloseCoordinator::with_exit(exit, false));
    let gate = WakeGate::new();
    let wake_gate = Arc::clone(&gate);
    let backend = Arc::new(ScriptedBackend {
        coordinator: Arc::clone(&coordinator),
        install_attempts: AtomicUsize::new(0),
        fail_first_install: AtomicBool::new(false),
        check_calls: AtomicUsize::new(0),
        channel_saved: Mutex::new(Vec::new()),
    });
    let dir = std::env::temp_dir().join(format!("battleplan-dirty-restart-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut host = UpdateHost::with_backend(
        dir.clone(),
        Arc::new(move || wake_gate.wake()),
        Arc::clone(&coordinator),
        Arc::clone(&backend) as Arc<dyn UpdateBackend>,
    );

    let mut app = test_app(None);
    let mut shell_exit = false;
    for event in [app_state::update::UpdateEvent::Check, app_state::update::UpdateEvent::Download] {
        let outcome = app.step(AppEvent::Update(event));
        for effect in outcome.effects() {
            if let AppEffect::Update(u) = effect {
                host.handle(u, app.settings());
            }
        }
        loop {
            if !host.has_pending() {
                gate.wait();
            }
            for ev in host.take_events() {
                let _ = app.step(AppEvent::Update(ev));
            }
            if matches!(app.update().state(), Updating::Available { .. } | Updating::Downloaded { .. }) {
                break;
            }
        }
    }

    let _ = app.step(begin_dirty_theme());
    let outcome = app.step(AppEvent::Leave(Leave::Restart));
    assert!(outcome.effects().is_empty(), "dirty restart prompts instead of launching install");
    assert!(matches!(app.leaving(), Leaving::Asking { kind: Leave::Restart, .. }));
    assert_eq!(backend.install_attempts.load(Ordering::SeqCst), 0);

    let outcome = app.step(AppEvent::Leaving(LeavingEvent::Discard));
    for effect in outcome.effects() {
        if let AppEffect::Update(u) = effect {
            host.handle(u, app.settings());
        }
    }
    while !coordinator.has_pending() {
        gate.wait();
    }
    assert!(host.poll_close_requests(&mut app, &mut shell_exit).is_empty());
    assert!(shell_exit);
    assert_eq!(backend.install_attempts.load(Ordering::SeqCst), 1);

    host.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

fn ready_to_restart() -> App {
    use app_state::update::{UpdateEffect, UpdateEvent};
    let mut app = test_app(None);
    let check = match app.step(AppEvent::Update(UpdateEvent::Check)).effects().as_slice() {
        [AppEffect::Update(UpdateEffect::Check { token })] => *token,
        other => panic!("{other:?}"),
    };
    app.step(AppEvent::Update(UpdateEvent::Checked { token: check, found: Found::Available { version: "0.2.0".into(), offer: Offer::Update } })).effects();
    let download = match app.step(AppEvent::Update(UpdateEvent::Download)).effects().as_slice() {
        [AppEffect::Update(UpdateEffect::Download { token })] => *token,
        other => panic!("{other:?}"),
    };
    app.step(AppEvent::Update(UpdateEvent::Downloaded { token: download, blocked: None })).effects();
    app
}

fn choose_a_folder(app: &mut App) -> (Token, PathBuf) {
    let folder = PathBuf::from(r"D:\Hearts of Iron IV");
    let mut chosen = app.settings().value().clone();
    chosen.folders.game = Some(folder.clone());
    match app.step(AppEvent::Settings(chosen)).effects().as_slice() {
        [AppEffect::CheckFolders { token, .. }] => (*token, folder),
        other => panic!("{other:?}"),
    }
}

fn change_a_flag(app: &mut App) -> Token {
    use app_state::library::{EditsEffect, EditsEvent, Job};
    let flag = Job::Flag { recording: app_state::session::RecordingId("campaign".into()), tag: Some("GER".into()) };
    match app.step(AppEvent::Edits(EditsEvent::Do(flag))).effects().as_slice() {
        [AppEffect::Edits(EditsEffect::Run { token, .. })] => *token,
        other => panic!("{other:?}"),
    }
}

fn installs(effects: &[AppEffect]) -> bool {
    effects.iter().any(|effect| matches!(effect, AppEffect::Update(app_state::update::UpdateEffect::Install { .. })))
}

fn restart(app: &mut App) {
    assert!(!installs(&app.step(AppEvent::Leave(Leave::Restart)).effects()), "a restart asks first");
    assert_eq!(app.prompt(), Some(Unsaved::NONE.prompt(Leave::Restart)), "work that is running is no reason for another question");
    assert!(matches!(app.leaving(), Leaving::Asking { kind: Leave::Restart, .. }), "{:?}", app.leaving());
    assert!(!installs(&app.step(AppEvent::Leaving(LeavingEvent::Discard)).effects()), "the update waits for what is running");
    assert!(matches!(app.leaving(), Leaving::Finishing { kind: Leave::Restart, .. }), "{:?}", app.leaving());
}

#[test]
fn a_restart_to_update_asks_first_and_then_waits_until_a_chosen_folder_is_saved_and_a_campaign_flag_is_changed() {
    use app_state::document::{SaveEffect, SaveEvent};
    use app_state::library::{EditsEvent, Finished};

    app_shell::install();
    let mut app = ready_to_restart();
    let (check, folder) = choose_a_folder(&mut app);
    let edit = change_a_flag(&mut app);
    restart(&mut app);
    let effects = app.step(AppEvent::FolderChecked { token: check, folder: Some(folder.clone()), found: app_state::app::FolderFound::Taken }).effects();
    assert!(!installs(&effects), "the folder is still being saved");
    let write = effects.iter().find_map(|effect| if let AppEffect::Settings(SaveEffect::Write { token, .. }) = effect { Some(*token) } else { None }).unwrap();
    assert!(!installs(&app.step(AppEvent::SettingsWrite(SaveEvent::Written(write))).effects()), "the campaign flag is still being changed");
    assert!(installs(&app.step(AppEvent::Edits(EditsEvent::Done { token: edit, result: Ok(Finished { warning: None, flags: None, renamed: None }) })).effects()), "{:?}", app.leaving());
    assert_eq!(app.settings().value().folders.game, Some(folder), "the update starts with the folder saved");
}

#[test]
fn a_restart_to_update_goes_back_to_the_app_when_something_fails_or_takes_too_long() {
    use app_state::library::EditsEvent;
    use app_state::notice::About;

    app_shell::install();
    let mut app = ready_to_restart();
    let edit = change_a_flag(&mut app);
    restart(&mut app);
    assert!(!installs(&app.step(AppEvent::Edits(EditsEvent::Done { token: edit, result: Err("the disk is full".into()) })).effects()));
    let asked = app.prompt().unwrap();
    assert!(asked.loses && asked.detail.contains("The campaign flag failed."), "a change that failed is named before anything is given up: {asked:?}");
    app.step(AppEvent::Leaving(LeavingEvent::Stay)).effects();
    app.step(AppEvent::Edits(EditsEvent::Dismiss)).effects();

    choose_a_folder(&mut app);
    restart(&mut app);
    assert!(!installs(&app.step(AppEvent::Tick(app_state::leaving::FINISH_SECONDS)).effects()), "an update never starts while a folder is still being checked");
    assert_eq!(*app.leaving(), Leaving::Staying);
    let said = app.notices().about(&About::Refusal("leaving".into())).map(|notice| notice.text.clone()).unwrap();
    assert!(said.starts_with(app_state::leaving::NOT_RESTARTED) && said.contains("the save of the settings"), "{said}");
}

#[test]
fn shared_channel_preference_writes_through_admitted_exit_and_refuses_after_seal() {
    app_shell::install();
    let exit = fresh_exit();
    let coordinator = CloseCoordinator::with_exit(exit, false);
    let profile: PathBuf = std::env::temp_dir().join(format!("battleplan-shared-channel-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&profile);
    std::fs::create_dir_all(&profile).unwrap();

    assert_eq!(app_shell::update_host::initial_channel(&profile, app_update::Build::Nightly), SettingsChannel::Nightly);

    app_update::save_in(&profile, app_update::Channel::Nightly, |path, bytes| {
        coordinator.write_preference(path, bytes)
    })
    .unwrap();
    assert_eq!(app_update::load_in(&profile).unwrap(), Some(app_update::Channel::Nightly));
    assert_eq!(app_shell::update_host::initial_channel(&profile, app_update::Build::Stable), SettingsChannel::Nightly);

    exit.seal();
    let refused = app_update::save_in(&profile, app_update::Channel::Stable, |path, bytes| {
        coordinator.write_preference(path, bytes)
    })
    .unwrap_err();
    assert!(refused.contains("closing"), "{refused}");
    assert_eq!(app_update::load_in(&profile).unwrap(), Some(app_update::Channel::Nightly));

    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn windows_session_end_reports_unsaved_drafts_and_commits_cleanly_on_endsession() {
    app_shell::install();
    use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyWindow, ENDSESSION_LOGOFF, SendMessageW, WM_ENDSESSION};

    let exit = fresh_exit();
    let coordinator = Arc::new(CloseCoordinator::with_exit(exit, false));
    let gate = WakeGate::new();
    let wake_gate = Arc::clone(&gate);
    coordinator.set_wake(Arc::new(move || wake_gate.wake()));

    let mut app = test_app(initial_disabled());
    let mut shell_exit = false;
    let _ = app.step(begin_dirty_theme());
    let (dirty_tx, dirty_rx) = mpsc::channel();
    coordinator.request_draft_check(Box::new(move |status| {
        let _ = dirty_tx.send(status);
    }));
    assert!(coordinator.poll(&mut app, &mut shell_exit).is_empty());
    assert_eq!(dirty_rx.recv().unwrap(), DraftStatus::Unsaved);

    let _ = app.step(AppEvent::Theme(ThemeEvent::Cancel));
    let (clean_tx, clean_rx) = mpsc::channel();
    coordinator.request_draft_check(Box::new(move |status| {
        let _ = clean_tx.send(status);
    }));
    assert!(coordinator.poll(&mut app, &mut shell_exit).is_empty());
    assert_eq!(clean_rx.recv().unwrap(), DraftStatus::Clean);

    let hwnd = app_update::session::watch(Arc::new(SessionEnding(Arc::clone(&coordinator))), "BattlePlan (test)").unwrap();
    let worker_coord = Arc::clone(&coordinator);
    let worker_gate = Arc::clone(&gate);
    std::thread::scope(|scope| {
        let worker = scope.spawn(move || {
            while !worker_coord.committed() {
                worker_gate.wait();
            }
            assert!(worker_coord.poll(&mut app, &mut shell_exit).is_empty());
            assert!(shell_exit);
            worker_coord.finish_shutdown();
        });
        // SAFETY: `hwnd` was created on this thread by `session::watch` above.
        unsafe {
            SendMessageW(hwnd as _, WM_ENDSESSION, 1, ENDSESSION_LOGOFF as isize);
            DestroyWindow(hwnd as _);
        }
        worker.join().unwrap();
    });
    assert!(coordinator.committed());
    assert!(coordinator.is_done());
}

#[test]
fn development_builds_explain_disabled_updates_by_name() {
    app_shell::install();
    let dev = app_update::Build::Development.disabled().unwrap();
    assert!(dev.contains("release pipeline"), "{dev}");
    assert_eq!(app_update::Build::Stable.disabled(), None);
    assert_eq!(app_update::Build::Nightly.disabled(), None);
    assert_eq!(initial_disabled().as_deref(), Some(dev));
}
