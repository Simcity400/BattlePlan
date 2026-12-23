use crate::common;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Arc;

use app_shell::export::{Chosen, Control, Device, Drawing, Finished, Follow, Inputs, Recipe, Run, Setup, Stage, Stopped, Watch};
use app_shell::publish::{Overwrite, Protection, Published};
use app_state::export::{Crop, ExportConfig, Fps, Framed, Job, Output, Quality, Target, TOO_LARGE};
use app_state::layout::{Catalogue, Cell, Share, PageId, PagesDocument, PlacementId, TimeMode, ViewRef};
use app_state::map::Place;
use app_state::session::{Recording, Role};
use app_state::settings::Settings;
use scene_text::TextSystem;
use video_plan::frame_plan::ValidationProfile;
use video_export::{FrameKey, Work, WorkerCommand};

const ROLE: &str = "BATTLEPLAN_EXPORT_JOB_TEST_ROLE";
const PEAK: &str = "BATTLEPLAN_EXPORT_JOB_TEST_PEAK";
const GATE: &str = "BATTLEPLAN_EXPORT_JOB_TEST_GATE";
const REQUIRE: &str = "BATTLEPLAN_REQUIRE_ENCODERS";
const SIZE: [u32; 2] = [320, 180];
const ALPHA: &str = "alpha";
const BETA: &str = "beta";

#[test]
fn child_role_entry() {
    if std::env::var_os(ROLE).is_some_and(|role| role == "mf-worker") {
        let code = video_export::mf_worker::run_worker();
        if let Some(path) = std::env::var_os(PEAK) {
            std::fs::write(path, platform::meter::memory().peak_private.to_string()).unwrap();
        }
        std::process::exit(code);
    }
    if std::env::var_os(ROLE).is_some_and(|role| role == "mf-worker-that-fails-its-test") {
        std::process::exit(serve_all_but_the_test());
    }
}

fn serve_all_but_the_test() -> i32 {
    use std::io::Read;

    let mut input = std::io::stdin().lock();
    let mut open = vec![0; 5];
    input.read_exact(&mut open).unwrap();
    let length = u32::from_le_bytes(open[1..5].try_into().unwrap()) as usize;
    open.resize(5 + length, 0);
    input.read_exact(&mut open[5..]).unwrap();
    if String::from_utf8_lossy(&open).contains(".probe.mp4") {
        std::fs::File::open(std::env::var_os(GATE).unwrap()).unwrap().lock().unwrap();
        return 1;
    }
    i32::from(video_export::mf_worker::serve(std::io::Cursor::new(open).chain(input), std::io::stdout().lock()).is_err())
}

fn worker() -> WorkerCommand {
    WorkerCommand { program: std::env::current_exe().unwrap(), args: ["--exact", "export_job::child_role_entry", "--test-threads=1", "--quiet"].map(OsString::from).to_vec(), env: vec![(ROLE.into(), "mf-worker".into())] }
}

fn encoder() -> bool {
    #[cfg(windows)]
    let media_foundation = video_export::mf::probe().map(drop);
    #[cfg(not(windows))]
    let media_foundation: Result<(), String> = Err("Windows Media Foundation is only available on Windows".to_owned());
    let ffmpeg = video_export::ffmpeg::probe(None).map(drop).map_err(|error| error.to_string());
    let required = std::env::var(REQUIRE).is_ok_and(|list| !list.trim().is_empty());
    match (media_foundation, ffmpeg) {
        (Ok(()), _) | (_, Ok(())) => true,
        (Err(mf), Err(ff)) => {
            assert!(!required, "an encoder is required on this runner: {mf}; {ff}");
            println!("not run: no system encoder on this machine: {mf}; {ff}");
            false
        }
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("bp-export-job-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn recording(&self) -> PathBuf {
        let path = self.0.join("campaign.battleplan");
        common::cached_fixture_recording(&path, dashboard_base::test_fixtures::CAMPAIGN, 48);
        path
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).filter(|name| name != "cache" && name != "data").collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn placed(catalogue: &Catalogue, kind: &str, view: &str, id: u32, at: u16) -> app_state::layout::Placement {
    catalogue.placement(&ViewRef { kind: kind.to_owned(), view: view.to_owned() }, PlacementId(id), Some(Cell { x: Share::new(u32::from(at), 2), y: 0, w: Share::new(1, 2), h: 8 })).unwrap()
}

fn document() -> PagesDocument {
    let catalogue = app_shell::catalogue::build();
    let mut document = Catalogue::default().document();
    let mut alpha = document.pages[0].clone();
    alpha.id = PageId(ALPHA.to_owned());
    alpha.label = Some("Alpha".to_owned());
    alpha.layouts.truncate(1);
    alpha.current = alpha.layouts[0].id;
    alpha.layouts[0].placements = vec![placed(&catalogue, "factories", "race", 1, 0), placed(&catalogue, "army-size", "race", 2, 1)];
    let mut beta = alpha.clone();
    beta.id = PageId(BETA.to_owned());
    beta.label = Some("Beta".to_owned());
    beta.layouts[0].placements = vec![placed(&catalogue, "army-size", "table", 1, 0)];
    document.pages = vec![alpha.clone(), beta];
    document.shown = alpha.id;
    document
}

fn device(gpu: &app_shell::shell::Gpu) -> Device {
    Device::of(gpu)
}

fn admit(path: &Path) -> (Recording, app_shell::io::Reader) {
    app_shell::io::open(path, &app_state::session::Joins::new()).expect("a recording of the current format is admitted")
}

fn video(from: i32, to: i32) -> ExportConfig {
    ExportConfig { from, to, hours_per_second: 30.0, fps: Fps::Thirty, skip_gaps: false, width: SIZE[0], height: SIZE[1], output: Output::Video, ..ExportConfig::new(playback_clock::Extent { first: 0, last: 47 }) }
}

fn picture(at: f64) -> ExportConfig {
    ExportConfig { output: Output::Picture, at, ..video(0, 47) }
}

fn job(recording: &Recording, target: Target, config: ExportConfig, destination: &Path) -> Job {
    let branch = app_state::session::default_branch(&recording.branches).unwrap();
    Job { recording: recording.id.clone(), branch: branch.id, extent: branch.extent, target, config, destination: Some(destination.to_owned()), framed: app_state::export::Framed::default() }
}

fn gui(job: &Job, document: &PagesDocument, recording: &Recording, reader: &app_shell::io::Reader) -> Result<Recipe, String> {
    let pages = app_state::pages::Pages::new(app_shell::catalogue::build(), Some(document.clone()));
    let settings = Settings::default();
    let chosen = Chosen {
        pages: &pages,
        notes: &Default::default(),
        settings: &settings,
        mode: scene_style::Mode::Dark,
        follow: Follow::Player,
        player: recording.branch(job.branch).and_then(|branch| branch.player_slot),
        role: Some(Role(0)),
        grid: app_shell::export::grid(),
        overwrite: Overwrite::Confirmed,
        profile: ValidationProfile::Gui,
        folders: settings.folders.clone(),
        map: app_shell::map_settings::resolve(&Default::default(), &settings.map.choices),
        backdrop: &[],
        data: None,
    };
    let mut job = job.clone();
    *job.framed.board = app_state::export::Board::opening(&job.target, &pages)?;
    app_shell::export::freeze(Inputs::of(&job, &chosen)?, reader)
}

fn published(recording: &Path) -> Published {
    let published = Published::default();
    published.set(Protection { open: vec![recording.to_owned()], ..Protection::default() });
    published
}

fn text() -> Arc<TextSystem> {
    Arc::new(TextSystem::bundled_only())
}

#[derive(Default)]
struct Hashes {
    raw: Vec<(FrameKey, [u8; 32])>,
}

impl Watch for Hashes {
    fn accepted(&mut self, key: &FrameKey, raw: &[u8]) {
        self.raw.push((*key, *blake3::hash(raw).as_bytes()));
    }
}

impl Hashes {
    fn hashes(&self) -> Vec<[u8; 32]> {
        self.raw.iter().map(|(_, hash)| *hash).collect()
    }

    fn hours(&self) -> Vec<Option<i32>> {
        self.raw.iter().map(|(key, _)| key.axis_hour).collect()
    }
}

struct Hold {
    stage: Stage,
    frame: u64,
    held: Sender<()>,
    release: Receiver<()>,
    then: Option<Box<dyn FnOnce() + Send>>,
    hashes: Hashes,
}

impl Watch for Hold {
    fn at(&mut self, stage: Stage, frame: u64) {
        if stage == self.stage && frame == self.frame {
            if let Some(then) = self.then.take() {
                then();
            }
            self.held.send(()).unwrap();
            self.release.recv().unwrap();
        }
    }

    fn accepted(&mut self, key: &FrameKey, raw: &[u8]) {
        self.hashes.accepted(key, raw);
    }
}

struct Lab {
    device: Option<Device>,
    worker: Option<WorkerCommand>,
    devices: u32,
    workers: u32,
}

impl Setup for Lab {
    fn device(&mut self) -> Result<Device, String> {
        self.devices += 1;
        self.device.take().ok_or_else(|| "no graphics device in this test".to_owned())
    }

    fn worker(&mut self) -> Option<WorkerCommand> {
        self.workers += 1;
        self.worker.clone()
    }

    fn text(&mut self) -> Arc<TextSystem> {
        text()
    }

    fn art(&mut self, _: &app_shell::io::Reader, _: &Settings, _: &Path) -> Option<Arc<dyn app_shell::art::Loader>> {
        None
    }
}

fn saved_profile(data: &Path, document: &PagesDocument) {
    let config = platform::Folders::under(data, data).config().unwrap();
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("pages.json"), serde_json::to_vec(&app_state::document::Stored(document.clone())).unwrap()).unwrap();
}

fn command(args: &[&str]) -> app_shell::args::Export {
    let name = args[0];
    app_shell::args::parse_export(name, args[1..].iter().map(OsString::from)).unwrap_or_else(|why| panic!("{why}"))
}

#[test]
fn an_export_never_says_when_counting_began() {
    let _serial = common::recording_readers();
    let dir = Scratch::new("counted");
    let path = dir.0.join("late.battleplan");
    let start = common::player_campaign(&path, dashboard_base::test_fixtures::CAMPAIGN, "1939.4.14", 801);
    let (recording, reader) = admit(&path);
    let mut document = document();
    let catalogue = app_shell::catalogue::build();
    document.pages[0].layouts[0].placements = vec![placed(&catalogue, "naval-losses", "race", 1, 0), placed(&catalogue, "casualties", "race", 2, 1)];
    let job = job(&recording, Target::Page(PageId(ALPHA.into())), picture(f64::from(start)), &dir.0.join("page.png"));
    let recipe = gui(&job, &document, &recording, &reader).unwrap();
    let Drawing::Page { content, .. } = recipe.drawing else { panic!("expected a page") };
    assert_eq!(reader.game_start(job.branch), dataset::definitions::game_start_hour("1936.1.1.1"));
    assert!(content.presentations[&PlacementId(1)].counted.is_none(), "a ledger counted from the first read says nothing about when counting began");
    assert!(content.presentations[&PlacementId(2)].counted.is_none());
}

#[test]
fn two_pages_with_the_same_placement_number_resolve_distinctly() {
    let _serial = common::recording_readers();
    let dir = Scratch::new("qualified");
    let path = dir.recording();
    let (recording, reader) = admit(&path);
    let document = document();
    let out = dir.0.join("widget.png");
    let alpha = gui(&job(&recording, Target::Widget(PageId(ALPHA.into()), PlacementId(1)), picture(20.0), &out), &document, &recording, &reader).expect("alpha's widget 1 resolves");
    let beta = gui(&job(&recording, Target::Widget(PageId(BETA.into()), PlacementId(1)), picture(20.0), &out), &document, &recording, &reader).expect("beta's widget 1 resolves");
    let page = |recipe: &Recipe| match &recipe.drawing {
        Drawing::Page { content, .. } => (content.page.clone(), content.placements.iter().map(|placement| (placement.id, placement.view.clone())).collect::<Vec<_>>()),
        Drawing::Map(_) => panic!("a widget target draws its page"),
    };
    let (alpha_page, alpha_views) = page(&alpha);
    let (beta_page, beta_views) = page(&beta);
    assert_eq!(alpha_views, [(PlacementId(1), ViewRef { kind: "factories".into(), view: "race".into() })]);
    assert_eq!(beta_views, [(PlacementId(1), ViewRef { kind: "army-size".into(), view: "table".into() })]);
    assert_eq!((&alpha_page, &beta_page), (&PageId(ALPHA.into()), &PageId(BETA.into())));
    let missing = gui(&job(&recording, Target::Widget(PageId(BETA.into()), PlacementId(2)), picture(20.0), &out), &document, &recording, &reader).err().expect("beta has no widget 2");
    assert!(missing.starts_with(app_shell::export::NO_PLACEMENT), "{missing}");
    assert_eq!(app_shell::args::target("widget:7").unwrap_err(), "a widget is named by its page as well as its number: widget:PAGE/N");
    assert_eq!(app_shell::args::target("widget:beta/1").unwrap(), Target::Widget(PageId(BETA.into()), PlacementId(1)));
    let map = gui(&job(&recording, Target::Map, picture(20.0), &out), &document, &recording, &reader).expect("the map target is frozen");
    assert!(matches!(map.drawing, Drawing::Map(None)) && map.inputs.placements.is_empty(), "the map target draws the map and no page");
}

fn still(at: f64) -> ExportConfig {
    ExportConfig { output: Output::Picture, at, width: SIZE[0], height: SIZE[1], ..ExportConfig::new(playback_clock::Extent { first: 0, last: 47 }) }
}

#[test]
fn the_gui_job_and_the_command_line_give_equal_frames_for_every_dialog_control_and_encode_30_samples_for_hours_10_to_39() {
    let _serial = common::recording_readers();
    let dir = Scratch::new("equal");
    let path = dir.recording();
    let mut document = document();
    document.pages[0].layouts[0].placements[1].time = TimeMode::Pin(2);
    let gpu = app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device");
    let (recording, reader) = admit(&path);
    let data = dir.0.join("data");
    saved_profile(&data, &document);
    let (data_text, path_text) = (data.to_string_lossy().into_owned(), path.to_string_lossy().into_owned());
    let alpha = || Target::Page(PageId(ALPHA.into()));
    let shared = published(&path);
    let gpu_device = device(&gpu);
    let mut works = 10;
    let mut both = |config: ExportConfig, flags: &[&str], name: &str| {
        let gui_out = dir.0.join(format!("{name}-gui.png"));
        let recipe = gui(&job(&recording, alpha(), config, &gui_out), &document, &recording, &reader).unwrap_or_else(|why| panic!("{name}: {why}"));
        let mut from_gui = Hashes::default();
        let control = Control::default();
        works += 1;
        let run = Run { recipe: &recipe, reader: &reader, device: &gpu_device, text: text(), art: None, published: &shared, worker: None, control: &control, work: Work { job: works, generation: 1 } };
        app_shell::export::run(&run, &mut from_gui).unwrap_or_else(|stopped| panic!("{name}: {}", stopped.why()));
        let out_text = dir.0.join(format!("{name}-cli.png")).to_string_lossy().into_owned();
        let mut args = vec!["render", "--recording", &path_text, "--target", "page:alpha", "--hour", "20", "--size", "320x180", "--data", &data_text, "--out", &out_text];
        args.extend_from_slice(flags);
        let mut lab = Lab { device: Some(device(&gpu)), worker: None, devices: 0, workers: 0 };
        let mut from_cli = Hashes::default();
        app_shell::export::command(&command(&args), &mut lab, &mut from_cli).unwrap_or_else(|why| panic!("{name}: {why}"));
        assert_eq!((from_gui.raw.len(), from_cli.raw.len()), (1, 1), "{name}: one picture each");
        assert_eq!(from_gui.hashes(), from_cli.hashes(), "{name}: the dialog's choice and the command line's flag give equal frames");
        from_gui.hashes()
    };
    let stamped = both(still(20.0), &[], "stamped");
    let plain = both(ExportConfig { date_stamp: false, ..still(20.0) }, &["--date-stamp", "off"], "plain");
    assert_ne!(stamped, plain, "the date stamp is drawn into the frame");
    both(ExportConfig { follow_pinned: true, ..still(20.0) }, &["--follow-pinned"], "following");
    let pinned_hour = |follow_pinned: bool| {
        let recipe = gui(&job(&recording, alpha(), ExportConfig { follow_pinned, ..still(20.0) }, &dir.0.join("plan.png")), &document, &recording, &reader).unwrap();
        let Drawing::Page { content, .. } = &recipe.drawing else { panic!("a page export") };
        let timed = content.placements.iter().find(|placement| placement.id == PlacementId(2)).unwrap();
        assert_eq!(timed.time, if follow_pinned { TimeMode::Follow } else { TimeMode::Pin(2) }, "the exported panel labels the time it actually reads");
        let plan = app_shell::export::plan(&recipe, &reader).unwrap();
        let frame = plan.still_cursor(Work { job: 30, generation: 1 }).unwrap().next().unwrap().unwrap();
        match &frame.participant(video_plan::frame_plan::PlacementKey(2)).expect("the pinned widget is in the frame").state {
            video_plan::frame_plan::ParticipantState::Ready(sample) => sample.source_hour,
            other => panic!("the pinned widget is read, not {other:?}"),
        }
    };
    assert_eq!((pinned_hour(false), pinned_hour(true)), (2, 20), "the pinned widget reads its pinned hour, and following time for this export reads the frame's hour");

    let refused_out = dir.0.join("refused.mp4");
    let refused_text = refused_out.to_string_lossy().into_owned();
    for (target, named, flag) in [(alpha(), app_shell::export::NO_AUDIO_SOURCE, "page:alpha"), (Target::Map, app_shell::export::NO_MAP_AUDIO, "map")] {
        let from_gui = gui(&job(&recording, target, ExportConfig { audio: true, ..video(10, 39) }, &refused_out), &document, &recording, &reader).err();
        assert_eq!(from_gui.as_deref(), Some(named), "{flag}: the dialog's audio is refused by name");
        let mut lab = Lab { device: None, worker: Some(worker()), devices: 0, workers: 0 };
        let args = command(&["export", "--recording", &path_text, "--target", flag, "--from-hour", "10", "--to-hour", "39", "--audio", "--data", &data_text, "--out", &refused_text]);
        assert_eq!(app_shell::export::command(&args, &mut lab, &mut Hashes::default()).err().as_deref(), Some(named), "{flag}: the command line's --audio is refused by the same name");
        assert_eq!((lab.devices, lab.workers), (0, 0), "{flag}: refused before any device or worker");
    }
    let crop = Crop { x: 0.25, y: 0.125, width: 0.5, height: 0.5 };
    let framed = Framed { hour: 0, place: Some(Place { x: 2048.0, z: 1024.0, height: 600.0 }), viewport: Some([1600, 900]), ..Framed::default() };
    let map_out = dir.0.join("map.png");
    let map_text = map_out.to_string_lossy().into_owned();
    let gui_map = gui(&Job { framed: framed.clone(), ..job(&recording, Target::Map, ExportConfig { crop, ..still(20.0) }, &map_out) }, &document, &recording, &reader).unwrap();
    let args = command(&["render", "--recording", &path_text, "--target", "map", "--hour", "20", "--size", "320x180", "--camera", "2048,1024,600", "--viewport", "1600x900", "--crop", "0.25,0.125,0.5,0.5", "--data", &data_text, "--out", &map_text]);
    let cli_map = app_shell::export::job_of(&args, &recording).unwrap();
    assert_eq!((cli_map.config, cli_map.framed), (gui_map.inputs.job.config, framed), "the map's crop, camera and view freeze into the same job from the dialog and the command line");
    let page_crop = gui(&job(&recording, alpha(), ExportConfig { crop, ..still(20.0) }, &map_out), &document, &recording, &reader).err();
    assert_eq!(page_crop.as_deref(), Some(app_shell::export::CROP_MAP_ONLY));
    let args = command(&["render", "--recording", &path_text, "--target", "page:alpha", "--hour", "20", "--crop", "0.25,0.125,0.5,0.5", "--data", &data_text, "--out", &map_text]);
    let mut lab = Lab { device: None, worker: None, devices: 0, workers: 0 };
    assert_eq!(app_shell::export::command(&args, &mut lab, &mut Hashes::default()).err().as_deref(), Some(app_shell::export::CROP_MAP_ONLY));

    if !encoder() {
        return;
    }
    let gui_out = dir.0.join("gui.mp4");
    let recipe = gui(&job(&recording, Target::Page(PageId(ALPHA.into())), video(10, 39), &gui_out), &document, &recording, &reader).unwrap();
    let mut from_gui = Hashes::default();
    let control = Control::default();
    let run = Run { recipe: &recipe, reader: &reader, device: &gpu_device, text: text(), art: None, published: &shared, worker: Some(worker()), control: &control, work: Work { job: 4, generation: 1 } };
    let gui_done = app_shell::export::run(&run, &mut from_gui).unwrap_or_else(|stopped| panic!("{}", stopped.why()));
    let cli_out = dir.0.join("cli.mp4");
    let out_text = cli_out.to_string_lossy().into_owned();
    let args = command(&["export", "--recording", &path_text, "--target", "page:alpha", "--from-hour", "10", "--to-hour", "39", "--fps", "30", "--speed", "30", "--linear", "--size", "320x180", "--data", &data_text, "--out", &out_text]);
    let mut lab = Lab { device: Some(device(&gpu)), worker: Some(worker()), devices: 0, workers: 0 };
    let mut from_cli = Hashes::default();
    let cli_done: Finished = app_shell::export::command(&args, &mut lab, &mut from_cli).unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(from_gui.raw.len(), 30, "the GUI's job accepts one frame per hour from 10 to 39");
    assert_eq!(from_cli.raw.len(), 30, "the command line accepts one frame per hour from 10 to 39");
    assert_eq!(from_gui.hours(), (10..=39).map(Some).collect::<Vec<_>>());
    assert_eq!(from_gui.hours(), from_cli.hours());
    assert_eq!(from_gui.hashes(), from_cli.hashes(), "the GUI and the command line give equal raw frames");
    assert_eq!((gui_done.frames, gui_done.samples), (30, Some(30)));
    assert_eq!((cli_done.frames, cli_done.samples), (30, Some(30)), "both encodings hold 30 verified samples");
    assert_eq!((gui_done.path, cli_done.path), (gui_out, cli_out));
    assert_eq!((lab.devices, lab.workers), (1, 1));

    for (fps, rate) in [(Fps::TwentyFour, "24"), (Fps::OneTwenty, "120")] {
        let per_second = f64::from(fps.per_second());
        let args = command(&["export", "--recording", &path_text, "--target", "page:alpha", "--from-hour", "10", "--to-hour", "14", "--fps", rate, "--speed", rate, "--linear", "--size", "320x180", "--data", &data_text, "--out", &out_text]);
        assert_eq!(app_shell::export::job_of(&args, &recording).map(|job| job.config.fps), Ok(fps), "--fps {rate} exports at {rate}, never another rate");
        for quality in [Quality::Standard, Quality::High, Quality::Max] {
            let out = dir.0.join(format!("rate-{rate}-{quality:?}.mp4"));
            let config = ExportConfig { fps, quality, hours_per_second: per_second, ..video(10, 14) };
            let recipe = gui(&job(&recording, alpha(), config, &out), &document, &recording, &reader).unwrap();
            let mut frames = Hashes::default();
            let control = Control::default();
            works += 1;
            let run = Run { recipe: &recipe, reader: &reader, device: &gpu_device, text: text(), art: None, published: &shared, worker: Some(worker()), control: &control, work: Work { job: works, generation: 1 } };
            let done = app_shell::export::run(&run, &mut frames).unwrap_or_else(|stopped| panic!("{rate} fps {quality:?}: {}", stopped.why()));
            assert_eq!(frames.hours(), (10..=14).map(Some).collect::<Vec<_>>(), "{rate} fps {quality:?}: one frame an hour, each dated with its own hour");
            assert_eq!((done.frames, done.samples), (5, Some(5)), "{rate} fps {quality:?}: the encoder takes the rate and the file holds 5 timed samples");
        }
    }
    let unlisted = ["--recording", &path_text, "--target", "page:alpha", "--from-hour", "10", "--to-hour", "39", "--fps", "25", "--out", &out_text];
    let refused = app_shell::args::parse_export("export", unlisted.iter().map(OsString::from)).err().unwrap_or_default();
    assert!(refused.contains(app_state::export::FPS_CHOICES), "an unlisted rate is refused by name: {refused}");
}

fn held_cancel(gpu: &app_shell::shell::Gpu, target: Target, stage: Stage, frame: u64, config: ExportConfig, name: &str) {
    let dir = Scratch::new(name);
    let path = dir.recording();
    let before = std::fs::read(&path).unwrap();
    let extension = config.output.extension();
    let out = dir.0.join(format!("clip.{extension}"));
    std::fs::write(&out, b"existing export bytes").unwrap();
    let document = document();
    let (recording, reader) = admit(&path);
    let recipe = gui(&job(&recording, target, config, &out), &document, &recording, &reader).unwrap();
    let control = Control::default();
    let shared = published(&path);
    let (held_tx, held_rx) = channel();
    let (release_tx, release_rx) = channel();
    let gpu_device = device(gpu);
    let stopped = std::thread::scope(|scope| {
        let job = scope.spawn(|| {
            let mut hold = Hold { stage, frame, held: held_tx, release: release_rx, then: None, hashes: Hashes::default() };
            let run = Run { recipe: &recipe, reader: &reader, device: &gpu_device, text: text(), art: None, published: &shared, worker: Some(worker()), control: &control, work: Work { job: 5, generation: 1 } };
            app_shell::export::run(&run, &mut hold)
        });
        if held_rx.recv().is_err() {
            let ended = job.join().unwrap();
            panic!("{stage:?}: the job ended before its held stage: {:?}", ended.map(|done| done.path).map_err(|stopped| stopped.why()));
        }
        assert_eq!(std::fs::read(&out).unwrap(), b"existing export bytes", "{stage:?}: while the job is held the existing file is untouched");
        control.cancel();
        release_tx.send(()).unwrap();
        job.join().unwrap()
    });
    assert!(matches!(stopped, Err(Stopped::Cancelled)), "{stage:?}: the job ends cancelled, not {:?}", stopped.as_ref().map(|done| done.path.clone()).map_err(Stopped::why));
    assert_eq!(std::fs::read(&out).unwrap(), b"existing export bytes", "{stage:?}: the existing file is untouched");
    assert_eq!(std::fs::read(&path).unwrap(), before, "{stage:?}: the recording's bytes are untouched");
    assert_eq!(dir.names(), ["campaign.battleplan".to_owned(), format!("clip.{extension}")], "{stage:?}: nothing is published and no stage is left");
}

#[test]
fn a_job_cancelled_during_a_held_read_capture_or_encode_publishes_nothing_and_touches_no_existing_bytes() {
    use std::sync::atomic::{AtomicBool, Ordering};

    struct CancelAtPublish(Arc<AtomicBool>);
    impl Watch for CancelAtPublish {
        fn progress(&mut self, progress: app_state::export::Progress) {
            if progress.phase == app_state::export::Phase::Finalising {
                self.0.store(true, Ordering::Release);
            }
        }
    }

    let _serial = common::recording_readers();
    let gpu = app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device");
    let dir = Scratch::new("request-cancel");
    let path = dir.recording();
    let data = dir.0.join("data");
    saved_profile(&data, &document());
    let out = dir.0.join("frame.png");
    std::fs::write(&out, b"previous picture").unwrap();
    let args = command(&["render", "--recording", path.to_str().unwrap(), "--target", "page:alpha", "--hour", "20", "--size", "320x180",
        "--data", data.to_str().unwrap(), "--out", out.to_str().unwrap(), "--overwrite"]);
    let mut lab = Lab { device: Some(device(&gpu)), worker: None, devices: 0, workers: 0 };
    let cancel = Arc::new(AtomicBool::new(false));
    let result = app_shell::export::command_with_cancel(&args, &mut lab, &mut CancelAtPublish(Arc::clone(&cancel)), cancel);
    assert_eq!(result.unwrap_err(), app_shell::export::CANCELLED);
    assert_eq!(std::fs::read(&out).unwrap(), b"previous picture");
    assert_eq!(dir.names(), ["campaign.battleplan", "frame.png"]);

    let alpha = || Target::Page(PageId(ALPHA.into()));
    held_cancel(&gpu, alpha(), Stage::Read, 0, picture(20.0), "held-read");
    held_cancel(&gpu, alpha(), Stage::Capture, 0, picture(20.0), "held-capture");
    held_cancel(&gpu, alpha(), Stage::Encode, 0, picture(20.0), "held-picture-encode");
    held_cancel(&gpu, Target::Map, Stage::Read, 0, picture(20.0), "held-map-read");
    if encoder() {
        held_cancel(&gpu, alpha(), Stage::Read, 3, video(10, 19), "held-video-read");
        held_cancel(&gpu, alpha(), Stage::Capture, 3, video(10, 19), "held-video-capture");
        held_cancel(&gpu, alpha(), Stage::Encode, 3, video(10, 19), "held-video-encode");
        held_cancel(&gpu, Target::Map, Stage::Read, 0, video(10, 19), "held-map-video-read");
    }
}

#[test]
fn a_saved_revision_appended_mid_job_leaves_the_frozen_run_unchanged_on_one_reader() {
    let _serial = common::recording_readers();
    let dir = Scratch::new("appended");
    let path = dir.recording();
    let document = document();
    let gpu = app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device");
    let opened_before = app_shell::native::readers_open();
    let (recording, reader) = admit(&path);
    assert_eq!(app_shell::native::readers_open(), opened_before + 1, "the job's recording is read by one reader");
    let frozen = reader.native().reader().revision();
    let config = picture(20.5);
    let first = dir.0.join("first.png");
    let shared = published(&path);
    let gpu_device = device(&gpu);
    let recipe = gui(&job(&recording, Target::Page(PageId(ALPHA.into())), config, &first), &document, &recording, &reader).unwrap();
    let mut plain = Hashes::default();
    let control = Control::default();
    let run = Run { recipe: &recipe, reader: &reader, device: &gpu_device, text: text(), art: None, published: &shared, worker: None, control: &control, work: Work { job: 6, generation: 1 } };
    app_shell::export::run(&run, &mut plain).unwrap_or_else(|stopped| panic!("{}", stopped.why()));
    let second = dir.0.join("second.png");
    let recipe = gui(&job(&recording, Target::Page(PageId(ALPHA.into())), config, &second), &document, &recording, &reader).unwrap();
    let (held_tx, held_rx) = channel();
    let (release_tx, release_rx) = channel();
    let appended = path.clone();
    let grown = std::thread::scope(|scope| {
        let job = scope.spawn(|| {
            let then: Box<dyn FnOnce() + Send> = Box::new(move || {
                replay_live::revise(&appended, None, None, true).expect("a later saved revision is appended to the file");
            });
            let mut hold = Hold { stage: Stage::Read, frame: 0, held: held_tx, release: release_rx, then: Some(then), hashes: Hashes::default() };
            let run = Run { recipe: &recipe, reader: &reader, device: &gpu_device, text: text(), art: None, published: &shared, worker: None, control: &control, work: Work { job: 7, generation: 1 } };
            let done = app_shell::export::run(&run, &mut hold);
            (done, hold.hashes)
        });
        held_rx.recv().unwrap();
        release_tx.send(()).unwrap();
        job.join().unwrap()
    });
    let (done, hashes) = grown;
    done.unwrap_or_else(|stopped| panic!("{}", stopped.why()));
    assert_eq!(hashes.hashes(), plain.hashes(), "the frozen run draws what it drew before the file grew");
    assert_eq!(reader.native().reader().revision(), frozen, "the job's reader keeps the saved revision it opened");
    assert_eq!(app_shell::native::readers_open(), opened_before + 1, "the job opened no second reader when the file grew");
    let newest = replay::campaign::file::newest(&path).unwrap().saved.expect("the file names its newest saved revision");
    assert!(newest.number > frozen.number, "the file holds a later saved revision ({} after {}) that the job did not follow", newest.number, frozen.number);
    assert_eq!(std::fs::read(&first).unwrap(), std::fs::read(&second).unwrap(), "both pictures are the same published bytes");
}

#[test]
fn an_old_format_recording_returns_its_named_refusal_before_any_gpu_or_worker_setup() {
    let _serial = common::recording_readers();
    let dir = Scratch::new("old");
    let path = dir.0.join("old.battleplan");
    std::fs::write(&path, [b"H4COLUMN".as_slice(), &19u32.to_le_bytes()].concat()).unwrap();
    let refused = app_shell::io::open(&path, &app_state::session::Joins::new()).err().expect("an old-format recording is refused");
    assert!(refused.contains(recording_format::refused::DEVELOPMENT_BUILD), "{refused}");
    let (data, out, path_text) = (dir.0.join("data").to_string_lossy().into_owned(), dir.0.join("old.mp4").to_string_lossy().into_owned(), path.to_string_lossy().into_owned());
    for args in [
        command(&["export", "--recording", &path_text, "--target", "page:alpha", "--from-hour", "1", "--to-hour", "9", "--data", &data, "--out", &out]),
        command(&["render", "--recording", &path_text, "--target", "page:alpha", "--hour", "4", "--data", &data, "--out", &out.replace(".mp4", ".png")]),
    ] {
        let mut lab = Lab { device: None, worker: Some(worker()), devices: 0, workers: 0 };
        let why = app_shell::export::command(&args, &mut lab, &mut Hashes::default()).err().expect("the command refuses an old-format recording");
        assert!(why.contains(recording_format::refused::DEVELOPMENT_BUILD), "{why}");
        assert_eq!((lab.devices, lab.workers), (0, 0), "no graphics device and no encoder worker were set up");
    }
    assert_eq!(dir.names(), ["old.battleplan"], "nothing was written beside the recording");
}

#[test]
fn a_size_past_2160p_is_refused_by_name_on_the_command_line_and_2160p_is_taken() {
    let refused = app_shell::args::parse_export("export", ["--recording", "a.battleplan", "--target", "page:alpha", "--from-hour", "1", "--to-hour", "9", "--out", "a.mp4", "--size", "4096x2160"].map(OsString::from)).unwrap_err();
    assert_eq!(refused, TOO_LARGE);
    let portrait = app_shell::args::parse_export("render", ["--size", "2160x4096"].map(OsString::from)).unwrap_err();
    assert_eq!(portrait, TOO_LARGE);
    let largest = app_shell::args::parse_export("render", ["--recording", "a.battleplan", "--target", "page:alpha", "--hour", "3.5", "--out", "a.png", "--size", "3840x2160"].map(OsString::from)).unwrap();
    assert_eq!((largest.size, largest.media), ([3840, 2160], app_shell::args::Media::Picture { hour: 3.5 }));
}

#[test]
fn a_2160p_video_over_the_memory_budget_is_refused_by_name_before_it_draws_or_starts_an_encoder() {
    let _serial = common::recording_readers();
    let dir = Scratch::new("over-budget");
    let path = dir.recording();
    let gpu = app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device");
    let (recording, reader) = admit(&path);
    let config = ExportConfig { width: 3840, height: 2160, ..video(10, 12) };
    let mut recipe = gui(&job(&recording, Target::Page(PageId(ALPHA.into())), config, &dir.0.join("clip.mp4")), &document(), &recording, &reader).unwrap();
    recipe.inputs.backend = video_export::BackendChoice::Ffmpeg;
    let (control, shared, gpu_device) = (Control::default(), published(&path), device(&gpu));
    let run = Run { recipe: &recipe, reader: &reader, device: &gpu_device, text: text(), art: None, published: &shared, worker: Some(worker()), control: &control, work: Work { job: 40, generation: 1 } };
    let mut stages = Stages::default();
    let why = match app_shell::export::run(&run, &mut stages) {
        Err(stopped) => stopped.why(),
        Ok(done) => panic!("a 2160p video through FFmpeg was exported to {}", done.path.display()),
    };
    assert!(why.starts_with("A 3840 × 2160 export through FFmpeg needs about ") && why.ends_with("2560 × 1440 fits"), "{why}");
    assert!(stages.reached.is_empty(), "nothing was read, drawn or encoded: {:?}", stages.reached);
    assert_eq!(dir.names(), ["campaign.battleplan"], "nothing was staged or published");

    let data = dir.0.join("data");
    saved_profile(&data, &document());
    let config = platform::Folders::under(&data, &data).config().unwrap();
    let settings = Settings { export_backend: app_state::settings::ExportBackend::Ffmpeg(None), ..Settings::default() };
    std::fs::write(config.join("settings.json"), serde_json::to_vec(&app_state::document::Stored(settings)).unwrap()).unwrap();
    let (data_text, path_text, out_text) = (data.to_string_lossy().into_owned(), path.to_string_lossy().into_owned(), dir.0.join("cli.mp4").to_string_lossy().into_owned());
    let args = command(&["export", "--recording", &path_text, "--target", "page:alpha", "--from-hour", "10", "--to-hour", "12", "--size", "3840x2160", "--data", &data_text, "--out", &out_text]);
    let mut lab = Lab { device: None, worker: Some(worker()), devices: 0, workers: 0 };
    let refused = app_shell::export::command(&args, &mut lab, &mut Hashes::default()).err().expect("the command line refuses a 2160p video through FFmpeg");
    assert!(refused.starts_with("A 3840 × 2160 export through FFmpeg needs about ") && refused.ends_with("2560 × 1440 fits"), "{refused}");
    assert_eq!((lab.devices, lab.workers), (0, 0), "refused before any graphics device or encoder worker");

    let settings = Settings { export_backend: app_state::settings::ExportBackend::MediaFoundation, ..Settings::default() };
    std::fs::write(config.join("settings.json"), serde_json::to_vec(&app_state::document::Stored(settings)).unwrap()).unwrap();
    for (size, workers) in [("3840x1868", 1), ("3840x1870", 0)] {
        let args = command(&["export", "--recording", &path_text, "--target", "map", "--from-hour", "10", "--to-hour", "12", "--size", size, "--data", &data_text, "--out", &out_text]);
        let mut lab = Lab { device: None, worker: Some(worker()), devices: 0, workers: 0 };
        let stopped = app_shell::export::command(&args, &mut lab, &mut Hashes::default()).err().expect("this test has no graphics device");
        assert_eq!((lab.workers, stopped.contains(" of memory, over ")), (workers, workers == 0), "the largest map through Media Foundation that fits one frame at a time is let in, the next is not: {size}: {stopped}");
    }
}

#[test]
fn a_2160p_page_video_through_media_foundation_peaks_within_what_its_admission_counts() {
    use app_capture::capture::{ExportMedia, estimate_export, query_allocator_commitment};

    struct Peaks {
        device: wgpu::Device,
        gpu: u64,
    }
    impl Watch for Peaks {
        fn at(&mut self, _: Stage, _: u64) {
            self.gpu = self.gpu.max(query_allocator_commitment(&self.device).map_or(0, |held| held.allocated_bytes));
        }
    }

    #[cfg(windows)]
    let media_foundation = video_export::mf::probe().map(drop);
    #[cfg(not(windows))]
    let media_foundation: Result<(), String> = Err("Windows Media Foundation is only available on Windows".to_owned());
    if let Err(why) = media_foundation {
        println!("not run: {why}");
        return;
    }
    let _serial = common::recording_readers();
    let dir = Scratch::new("uhd-job");
    let path = dir.recording();
    let gpu = app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device");
    let (recording, reader) = admit(&path);
    let out = dir.0.join("uhd.mp4");
    let config = ExportConfig { width: 3840, height: 2160, ..video(10, 19) };
    let mut recipe = gui(&job(&recording, Target::Page(PageId(ALPHA.into())), config, &out), &document(), &recording, &reader).unwrap();
    recipe.inputs.backend = video_export::BackendChoice::MediaFoundation;
    let peak = dir.0.join("encoder-peak");
    let mut worker = worker();
    worker.env.push((PEAK.into(), peak.clone().into_os_string()));
    let (control, shared, gpu_device) = (Control::default(), published(&path), device(&gpu));
    let before = query_allocator_commitment(&gpu_device.device).map(|held| held.allocated_bytes);
    let run = Run { recipe: &recipe, reader: &reader, device: &gpu_device, text: text(), art: None, published: &shared, worker: Some(worker), control: &control, work: Work { job: 41, generation: 1 } };
    let mut peaks = Peaks { device: gpu_device.device.clone(), gpu: 0 };
    let done = app_shell::export::run(&run, &mut peaks).unwrap_or_else(|stopped| panic!("{}", stopped.why()));
    assert_eq!((done.size, done.frames, done.samples), ([3840, 2160], 10, Some(10)), "the 2160p page encodes its 10 frames");
    let encoder: u64 = std::fs::read_to_string(&peak).unwrap().parse().unwrap();
    let counted = estimate_export([3840, 2160], ExportMedia::Video(video_export::Backend::MediaFoundation), 2, 0).phases[0];
    println!("4K_PAGE_JOB backend={:?} encoder_peak_private={encoder} gpu_allocated_before={before:?} gpu_allocated_peak={} counted={counted:?}", done.backend, peaks.gpu);
    assert!(encoder <= counted.children_private_bytes, "the encoder's peak of {encoder} bytes is over the {} admission counts", counted.children_private_bytes);
    if let Some(before) = before {
        let grown = peaks.gpu.saturating_sub(before);
        assert!(grown <= counted.gpu_bytes, "the job's GPU grew by {grown} bytes, over the {} admission counts", counted.gpu_bytes);
    }
}

#[derive(Default)]
struct Stages {
    reached: Vec<(Stage, u64)>,
    hashes: Hashes,
}

impl Watch for Stages {
    fn at(&mut self, stage: Stage, frame: u64) {
        self.reached.push((stage, frame));
    }

    fn accepted(&mut self, key: &FrameKey, raw: &[u8]) {
        self.hashes.accepted(key, raw);
    }
}

#[test]
fn a_map_target_and_a_page_target_of_the_same_hours_plan_the_same_frames_under_the_same_keys() {
    use app_state::export::{LoopFormat, Seam};
    let _serial = common::recording_readers();
    let dir = Scratch::new("map-plan");
    let path = dir.recording();
    let (recording, reader) = admit(&path);
    let document = document();
    let work = Work { job: 8, generation: 1 };
    let looped = ExportConfig { output: Output::Loop(LoopFormat::Gif), seam: Seam::PingPong, hours_per_second: 7.0, ..video(0, 42) };
    for config in [video(10, 39), picture(20.5), looped] {
        let keys = |target: Target| {
            let out = dir.0.join(format!("plan.{}", config.output.extension()));
            let recipe = gui(&job(&recording, target, config, &out), &document, &recording, &reader).unwrap();
            let plan = app_shell::export::plan(&recipe, &reader).unwrap();
            let cursor = if plan.is_still() { plan.still_cursor(work) } else { plan.video_cursor(work) };
            cursor.unwrap().map(|frame| frame.unwrap().key).collect::<Vec<FrameKey>>()
        };
        let (map, page) = (keys(Target::Map), keys(Target::Page(PageId(ALPHA.into()))));
        assert!(!map.is_empty());
        assert_eq!(map.len(), page.len(), "{:?}: the map and the page plan the same number of frames", config.output);
        assert_eq!(map, page, "{:?}: each frame of the map has the page's key", config.output);
        if config == looped {
            let export = job(&recording, Target::Map, config, &dir.0.join("plan.gif"));
            let summary = app_shell::export::summary(&export, &reader).unwrap();
            assert_eq!(map.len(), 46, "only the forward frames are rendered");
            assert_eq!((summary.total_frames, summary.output_seconds), (90, 6.0), "the dialog counts the encoded return trip without repeating either endpoint");
            assert_eq!(summary.cadence.suggested_hours_per_second, Some(7.5), "the suggested speed is in the dialog's units");
        }
    }
}

#[test]
fn a_preview_shows_the_exact_hour_asked_for_when_the_video_steps_over_it() {
    use video_plan::frame_plan::PreviewTarget;

    let _serial = common::recording_readers();
    let dir = Scratch::new("exact-hour");
    let path = dir.0.join("campaign.battleplan");
    dashboard_base::test_fixtures::fixture_loads(&path, dashboard_base::test_fixtures::CAMPAIGN, &[(0..13, 0), (15..30, 1)]);
    let (recording, reader) = admit(&path);
    let document = document();
    let gpu = app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device");
    let device = device(&gpu);
    let control = Control::default();
    let shared = published(&path);
    let work = Work { job: 9, generation: 1 };
    for skip_gaps in [false, true] {
        let config = ExportConfig { skip_gaps, hours_per_second: 300.0, ..video(0, 29) };
        let recipe = gui(&job(&recording, Target::Page(PageId(ALPHA.into())), config, &dir.0.join("exact.mp4")), &document, &recording, &reader).unwrap();
        let run = Run { recipe: &recipe, reader: &reader, device: &device, text: text(), art: None, published: &shared, worker: None, control: &control, work };
        for hour in [0, 1, 7, 12, 15, 16, 23, 29] {
            assert_eq!(app_shell::export::previewed(&run, PreviewTarget::AxisHour(hour)).unwrap().hour, hour, "skipping gaps: {skip_gaps}");
        }
    }
}

#[test]
fn a_recording_gap_draws_dated_cards_on_maps_and_pages_and_the_export_resumes() {
    use app_state::export::LoopFormat;
    use video_export::FrameKeyKind;
    use video_plan::frame_plan::PreviewTarget;

    let _serial = common::recording_readers();
    let dir = Scratch::new("gap");
    let path = dir.0.join("campaign.battleplan");
    dashboard_base::test_fixtures::fixture_loads(&path, dashboard_base::test_fixtures::CAMPAIGN, &[(0..13, 0), (15..30, 1)]);
    let (recording, reader) = admit(&path);
    let document = document();
    let gpu = app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device");
    let device = device(&gpu);
    let control = Control::default();
    let shared = published(&path);
    let page = Target::Page(PageId(ALPHA.into()));
    let work = Work { job: 8, generation: 1 };
    let preview = |target, hour, skip_gaps| {
        let config = ExportConfig { date_stamp: false, skip_gaps, ..video(12, 16) };
        let recipe = gui(&job(&recording, target, config, &dir.0.join("gap.mp4")), &document, &recording, &reader).unwrap();
        let run = Run { recipe: &recipe, reader: &reader, device: &device, text: text(), art: None, published: &shared, worker: None, control: &control, work };
        let shot = app_shell::export::preview(&run, PreviewTarget::AxisHour(hour)).unwrap();
        *blake3::hash(&shot.rgba).as_bytes()
    };
    let first = preview(page.clone(), 13, false);
    assert_ne!(first, preview(page.clone(), 14, false), "the card dates a missing hour even with the corner stamp off");

    for skip_gaps in [false, true] {
        let config = ExportConfig { output: Output::Loop(LoopFormat::Gif), date_stamp: false, skip_gaps, loop_fps: 15, hours_per_second: 15.0, ..video(12, 16) };
        let destination = dir.0.join(format!("skip-{skip_gaps}.gif"));
        let recipe = gui(&job(&recording, page.clone(), config, &destination), &document, &recording, &reader).unwrap();
        let mut hashes = Hashes::default();
        let run = Run { recipe: &recipe, reader: &reader, device: &device, text: text(), art: None, published: &shared, worker: None, control: &control, work };
        let finished = app_shell::export::run(&run, &mut hashes).unwrap_or_else(|stop| panic!("{}", stop.why()));
        let cards = if skip_gaps { 15 } else { 2 };
        assert_eq!(finished.frames, cards + 3);
        let kind = if skip_gaps { FrameKeyKind::SkipCutCard } else { FrameKeyKind::GapCard };
        assert!(hashes.raw[1..=cards as usize].iter().all(|(key, _)| key.kind == kind));
        assert_eq!(hashes.raw[1].1, preview(Target::Map, 13, skip_gaps), "the map preview and page export show the same dated card");
        assert_eq!(hashes.raw[1].1 == first, !skip_gaps, "the cut names the skip and the linear card matches the preview");
        assert_eq!(hashes.raw.last().unwrap().0.axis_hour, Some(16));
        assert_ne!(hashes.raw.last().unwrap().1, hashes.raw[1].1, "recorded figures return after the card");
    }

    if encoder() {
        let config = ExportConfig { skip_gaps: true, ..video(12, 16) };
        let recipe = gui(&job(&recording, page, config, &dir.0.join("gap.mp4")), &document, &recording, &reader).unwrap();
        let mut hashes = Hashes::default();
        let run = Run { recipe: &recipe, reader: &reader, device: &device, text: text(), art: None, published: &shared, worker: Some(worker()), control: &control, work };
        let finished = app_shell::export::run(&run, &mut hashes).unwrap_or_else(|stop| panic!("{}", stop.why()));
        assert_eq!(finished.samples, Some(33), "three recorded hours and the default one-second cut");
        assert!(hashes.raw[1..31].iter().all(|(key, pixels)| key.kind == FrameKeyKind::SkipCutCard && *pixels == hashes.raw[1].1));
        assert_eq!(hashes.raw[31].0.axis_hour, Some(15));
        assert_ne!(hashes.raw[31].1, hashes.raw[1].1);
    }
}

#[test]
fn a_map_export_without_the_game_s_folders_accepts_zero_frames_and_ends_with_the_map_s_named_refusal_from_the_job_and_the_command_line() {
    let _serial = common::recording_readers();
    let dir = Scratch::new("map-refused");
    let path = dir.recording();
    let mut document = document();
    document.pages[0].layouts[0].placements[1] = placed(&app_shell::catalogue::build(), "map", "default", 2, 1);
    let gpu = app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device");
    let (recording, reader) = admit(&path);
    let out = dir.0.join("map.png");
    let control = Control::default();
    let shared = published(&path);
    let gpu_device = device(&gpu);
    let data = dir.0.join("data");
    saved_profile(&data, &document);
    let (data_text, path_text, out_text) = (data.to_string_lossy().into_owned(), path.to_string_lossy().into_owned(), out.to_string_lossy().into_owned());
    for name in ["map", "page:alpha", "widget:alpha/2"] {
        let target = app_shell::args::target(name).unwrap();
        let recipe = gui(&job(&recording, target, picture(20.0), &out), &document, &recording, &reader).unwrap();
        let run = Run { recipe: &recipe, reader: &reader, device: &gpu_device, text: text(), art: None, published: &shared, worker: None, control: &control, work: Work { job: 9, generation: 1 } };
        let mut stages = Stages::default();
        let from_job = match app_shell::export::run(&run, &mut stages) {
            Err(Stopped::Failed { why, partial: None, .. }) => why,
            Err(stopped) => panic!("the job ends failed by name with nothing held, not {}", stopped.why()),
            Ok(done) => panic!("{name} published {} without the game's folders", done.path.display()),
        };
        assert!(from_job.contains("game folder"), "{name} should give the map's own refusal: {from_job}");
        assert_eq!(stages.reached, [(Stage::Read, 0)], "the job waited at its read and never reached a capture");
        assert!(stages.hashes.raw.is_empty(), "no frame is accepted while the map's picture is outstanding");

        let args = command(&["render", "--recording", &path_text, "--target", name, "--hour", "20", "--size", "320x180", "--data", &data_text, "--out", &out_text]);
        let mut lab = Lab { device: Some(device(&gpu)), worker: None, devices: 0, workers: 0 };
        let mut from_cli = Stages::default();
        let why = app_shell::export::command(&args, &mut lab, &mut from_cli).err().expect("the command line refuses the map by its own name");
        assert_eq!(why, from_job, "the command line ends with the job's refusal");
        assert_eq!((lab.devices, lab.workers), (1, 0), "the command reached the job's graphics device");
        assert!(from_cli.hashes.raw.is_empty());
        assert_eq!(dir.names(), ["campaign.battleplan"], "nothing was published and no stage is left");
    }
}

#[test]
fn a_video_whose_encoder_fails_its_test_while_frames_already_flow_or_at_the_last_one_ends_with_the_encoder_s_reason_and_leaves_nothing() {
    struct FailOnceFramesFlow(Option<std::fs::File>);
    impl Watch for FailOnceFramesFlow {
        fn at(&mut self, stage: Stage, frame: u64) {
            if (stage, frame) == (Stage::Encode, 1) {
                self.0.take().unwrap().unlock().unwrap();
            }
        }
    }

    #[cfg(windows)]
    let media_foundation = video_export::mf::probe().map(drop);
    #[cfg(not(windows))]
    let media_foundation: Result<(), String> = Err("Windows Media Foundation is only available on Windows".to_owned());
    if let Err(why) = media_foundation {
        println!("not run: {why}");
        return;
    }
    let _serial = common::recording_readers();
    for (name, film) in [("test-refused", ExportConfig { hours_per_second: 0.25, ..video(10, 39) }), ("test-refused-at-the-end", video(10, 11))] {
        let dir = Scratch::new(name);
        let path = dir.recording();
        let out = dir.0.join("clip.mp4");
        std::fs::write(&out, b"existing export bytes").unwrap();
        let gpu = app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device");
        let (recording, reader) = admit(&path);
        let mut recipe = gui(&job(&recording, Target::Page(PageId(ALPHA.into())), film, &out), &document(), &recording, &reader).unwrap();
        recipe.inputs.backend = video_export::BackendChoice::MediaFoundation;
        let gates = Scratch::new(&format!("{name}-gate"));
        let gate_path = gates.0.join("gate");
        let gate = std::fs::File::create(&gate_path).unwrap();
        gate.lock().unwrap();
        let mut worker = worker();
        worker.env = vec![(ROLE.into(), "mf-worker-that-fails-its-test".into()), (GATE.into(), gate_path.into_os_string())];
        let (control, shared, gpu_device) = (Control::default(), published(&path), device(&gpu));
        let run = Run { recipe: &recipe, reader: &reader, device: &gpu_device, text: text(), art: None, published: &shared, worker: Some(worker), control: &control, work: Work { job: 60, generation: 1 } };
        let mut watch = FailOnceFramesFlow(Some(gate));
        match app_shell::export::run(&run, &mut watch) {
            Err(Stopped::Failed { why, fault, partial }) => {
                assert!(why.contains("the encoder worker exited before it started"), "{why}");
                assert_eq!(fault, app_shell::export::Fault::Encoder);
                assert!(partial.is_none(), "an encoder that cannot finish a file offers no partial one");
            }
            Err(Stopped::Cancelled) => panic!("{name}: nobody cancelled the export"),
            Ok(done) => panic!("the export trusted an encoder that failed its test: {}", done.path.display()),
        }
        assert!(watch.0.is_none(), "{name}: the encoder already took frames when its test failed");
        assert_eq!(std::fs::read(&out).unwrap(), b"existing export bytes", "{name}: the file that was there stays");
        assert_eq!(dir.names(), ["campaign.battleplan", "clip.mp4"], "{name}: no staged file, test file or sidecar is left");
    }
}
