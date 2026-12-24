use std::path::PathBuf;

use app_state::app::AppEvent;
use app_state::settings::Scheme;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Press {
    Primary,
    Secondary,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum WheelUnit {
    Point,
    Line,
    Page,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum MapWork {
    Trains,
    Layers,
    Buildings,
}

impl MapWork {
    fn gate(self) -> &'static viewer::embed::Gate {
        match self {
            Self::Trains => &viewer::embed::TRAINS,
            Self::Layers => &viewer::embed::LAYERS,
            Self::Buildings => &viewer::embed::BUILDINGS,
        }
    }

    pub fn has(self, seen: Seen) -> bool {
        let now = self.gate().seen();
        match seen {
            Seen::Reached => now.reached,
            Seen::Stopped => now.stopped,
            Seen::Awaited => now.awaited,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Seen {
    Reached,
    Stopped,
    Awaited,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Step {
    App(#[serde(deserialize_with = "app_event")] Box<AppEvent>),
    Frames { count: u32, dt: f64 },
    Wait(u64),
    Settle,
    ReleaseCaches,
    Shot(PathBuf),
    PopoutShot(PathBuf),
    Snapshot(PathBuf),
    Hide,
    Unhide,
    DeviceLost,
    PopoutLost,
    Click { x: f32, y: f32, button: Option<Press> },
    Key { name: String, ctrl: Option<bool>, shift: Option<bool> },
    Text(String),
    Press(String),
    A11yClick(String),
    Focus(bool),
    Scheme(Scheme),
    RetryWidget(usize),
    HoldFiles,
    HoldPool,
    HoldSaves,
    HoldPreviews,
    HoldMap(MapWork),
    ReleaseMap(MapWork),
    UntilMap { held: MapWork, seen: Seen, seconds: f64 },
    SlowMapReads(u64),
    Scratch(PathBuf),
    OsClick(String),
    Rename([PathBuf; 2]),
    ReplaceOnOpen(PathBuf),
    FinishBudget(u64),
    AnswerWait(u64),
    Say(String),
    WaitInput,
    ReleasePool,
    ReleaseSaves,
    FailWrites(u32),
    UnconfirmWrites(u32),
    ReleaseFiles,
    Resize([u32; 2]),
    Wheel { x: f32, y: f32, #[serde(default)] dx: f32, dy: f32, #[serde(default)] unit: Option<WheelUnit>, #[serde(default)] ctrl: bool },
    Until { label: String, frames: u32 },
    RestUntil { label: String, seconds: f64 },
    UntilSnapshot { at: String, is: serde_json::Value, seconds: f64 },
    Down { x: f32, y: f32, button: Option<Press> },
    Up { x: f32, y: f32, button: Option<Press> },
    Leave,
    Timeout(u32),
    FailJobs(u32),
    Scramble(u64),
    Move { x: f32, y: f32 },
    DownOn(String),
    MoveBy { dx: f32, dy: f32 },
    UpHere,
    Draw(bool),
    FullScreen(bool),
    Measure { name: String, #[serde(default)] beside: Option<PathBuf> },
    Lap { name: String },
    UntilPictured { name: String, seconds: f64 },
    Seeks { name: String, at: Vec<f64>, seconds: f64, #[serde(default)] release_caches: bool },
    Drag { name: String, sweeps: Vec<u32>, seconds: f64 },
    Play { name: String, speeds: Vec<u8>, from: f64, seconds: f64, #[serde(default)] hover: Vec<[f32; 2]> },
    StartupReport { name: String },
    ExportScrub { name: String, at: Vec<f64>, #[serde(default)] drag_steps: u32, seconds: f64, #[serde(default)] release_caches: bool },
    Interactions { name: String, seconds: f64 },
    MapInteractions { name: String, seconds: f64 },
    Storm { name: String, seed: u64, transitions: u32, #[serde(default)] pages: Vec<String>, mix: crate::measure::Mix, seconds: f64 },
    Catalogue(PathBuf),
    #[serde(skip_deserializing)]
    Input(Vec<egui::Event>),
    Surfaced { name: String, seconds: f64 },
}

fn app_event<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Box<AppEvent>, D::Error> {
    AppEvent::from_json(serde_json::Value::deserialize(deserializer)?).map(Box::new).map_err(serde::de::Error::custom)
}

pub fn down(at: egui::Pos2) -> Vec<egui::Event> {
    vec![egui::Event::PointerMoved(at), egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]
}

pub fn up(at: egui::Pos2) -> Vec<egui::Event> {
    vec![egui::Event::PointerMoved(at), egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]
}

pub const CONFINED: &str = "A script step only touches files under the data folder or the scratch folder its script names first";
pub const NEEDS_DATA: &str = "Fixture and fault script steps need an explicit --data folder outside the default profile";

fn allow(step: &Step, explicit_data: bool) -> Result<(), String> {
    let name = match step {
        Step::App(_) => "app",
        Step::ReplaceOnOpen(_) => "replace-on-open",
        Step::Rename(_) => "rename",
        Step::HoldFiles | Step::ReleaseFiles => "hold-files",
        Step::HoldPool | Step::ReleasePool => "hold-pool",
        Step::HoldSaves | Step::ReleaseSaves => "hold-saves",
        Step::HoldPreviews => "hold-previews",
        Step::HoldMap(_) | Step::ReleaseMap(_) => "hold-map",
        Step::SlowMapReads(_) => "slow-map-reads",
        Step::FailWrites(_) => "fail-writes",
        Step::UnconfirmWrites(_) => "unconfirm-writes",
        Step::FailJobs(_) => "fail-jobs",
        Step::FinishBudget(_) => "finish-budget",
        Step::AnswerWait(_) => "answer-wait",
        Step::Scramble(_) => "scramble",
        Step::DeviceLost => "device-lost",
        Step::Timeout(_) => "timeout",
        Step::Scratch(_) => "scratch",
        _ => return Ok(()),
    };
    if explicit_data { Ok(()) } else { Err(format!("{NEEDS_DATA}: “{name}” was refused.")) }
}

pub fn parse(text: &str) -> Result<Vec<Step>, String> {
    let steps: Vec<Step> = serde_json::from_str(text).map_err(|error| format!("The script isn’t a list of steps this BattlePlan reads: {error}"))?;
    if steps.iter().skip(1).any(|step| matches!(step, Step::Scratch(_))) {
        return Err("A script names its scratch folder once, in its first step.".into());
    }
    Ok(steps)
}

pub fn click(at: egui::Pos2, button: egui::PointerButton) -> Vec<egui::Event> {
    let press = |pressed| egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE };
    vec![egui::Event::PointerMoved(at), press(true), press(false)]
}

pub fn input(step: Step) -> Result<Step, String> {
    Ok(Step::Input(match step {
        Step::Click { x, y, button } => {
            let button = match button.unwrap_or(Press::Primary) {
                Press::Primary => egui::PointerButton::Primary,
                Press::Secondary => egui::PointerButton::Secondary,
            };
            click(egui::pos2(x, y), button)
        }
        Step::Key { name, ctrl, shift } => {
            let key = egui::Key::from_name(&name).ok_or_else(|| format!("“{name}” isn’t a key name."))?;
            let modifiers = egui::Modifiers { ctrl: ctrl.unwrap_or(false), command: ctrl.unwrap_or(false), shift: shift.unwrap_or(false), ..egui::Modifiers::NONE };
            let event = |pressed| egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers };
            vec![event(true), event(false)]
        }
        Step::Text(text) => vec![egui::Event::Text(text)],
        Step::Focus(on) => vec![egui::Event::WindowFocused(on)],
        Step::Down { x, y, button } => vec![egui::Event::PointerMoved(egui::pos2(x, y)), egui::Event::PointerButton { pos: egui::pos2(x, y), button: pointer_button(button), pressed: true, modifiers: egui::Modifiers::NONE }],
        Step::Up { x, y, button } => vec![egui::Event::PointerMoved(egui::pos2(x, y)), egui::Event::PointerButton { pos: egui::pos2(x, y), button: pointer_button(button), pressed: false, modifiers: egui::Modifiers::NONE }],
        Step::Leave => vec![egui::Event::PointerGone],
        Step::Move { x, y } => vec![egui::Event::PointerMoved(egui::pos2(x, y))],
        Step::Wheel { x, y, dx, dy, unit, ctrl } => {
            let unit = match unit.unwrap_or(WheelUnit::Point) {
                WheelUnit::Point => egui::MouseWheelUnit::Point,
                WheelUnit::Line => egui::MouseWheelUnit::Line,
                WheelUnit::Page => egui::MouseWheelUnit::Page,
            };
            vec![
                egui::Event::PointerMoved(egui::pos2(x, y)),
                egui::Event::MouseWheel { unit, delta: egui::vec2(dx, dy), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers { ctrl, command: ctrl, ..egui::Modifiers::NONE } },
            ]
        }
        other => return Ok(other),
    }))
}

pub fn shared(step: Step, shell: &mut crate::shell::Shell, app: &mut Vec<AppEvent>, events: &mut Vec<egui::Event>, pointer: &mut egui::Pos2) -> Result<Option<Step>, String> {
    allow(&step, shell.explicit_data())?;
    match step {
        Step::Input(more) => events.extend(more),
        Step::App(event) => app.push(*event),
        Step::DownOn(label) => {
            let at = shell.pressable(&label, shell.find(&label))?;
            *pointer = at;
            events.extend(down(at));
        }
        Step::MoveBy { dx, dy } => {
            *pointer += egui::vec2(dx, dy);
            events.push(egui::Event::PointerMoved(*pointer));
        }
        Step::UpHere => events.extend(up(*pointer)),
        Step::HoldFiles => shell.hold_files(true),
        Step::ReleaseFiles => shell.hold_files(false),
        Step::HoldPool => shell.hold_pool(true),
        Step::ReleasePool => shell.hold_pool(false),
        Step::HoldSaves => shell.hold_saves(true),
        Step::ReleaseSaves => shell.hold_saves(false),
        Step::HoldPreviews => shell.hold_previews(),
        Step::HoldMap(work) => work.gate().hold(true),
        Step::ReleaseMap(work) => work.gate().hold(false),
        Step::SlowMapReads(milliseconds) => viewer::embed::slow_reads(milliseconds),
        Step::Rename([from, to]) => shell.rename(&from, &to)?,
        Step::ReplaceOnOpen(from) => shell.replace_on_open(from)?,
        Step::Scratch(folder) => shell.set_scratch(folder),
        Step::FinishBudget(millis) => shell.finish_within(std::time::Duration::from_millis(millis)),
        Step::AnswerWait(millis) => shell.answer_within(std::time::Duration::from_millis(millis)),
        Step::Say(text) => say(&text)?,
        Step::WaitInput => wait_input()?,
        Step::FailWrites(writes) => shell.fail_writes(writes),
        Step::UnconfirmWrites(writes) => shell.unconfirm_writes(writes),
        Step::FailJobs(jobs) => shell.fail_jobs(jobs),
        Step::Scramble(seed) => shell.scramble(seed),
        Step::RetryWidget(index) => {
            shell.retry_widget(index);
        }
        Step::ReleaseCaches => shell.release_all_caches(),
        Step::Scheme(scheme) => app.push(self::scheme(shell, scheme)),
        Step::DeviceLost => shell.mark_device_lost("the script reported the device lost"),
        Step::Snapshot(path) => crate::headless::write_snapshot(shell, &path)?,
        other => return Ok(Some(other)),
    }
    Ok(None)
}

pub fn scheme(shell: &crate::shell::Shell, scheme: Scheme) -> AppEvent {
    let mut chosen = shell.app.settings().value().clone();
    chosen.appearance.scheme = scheme;
    AppEvent::Settings(chosen)
}

pub fn say(text: &str) -> Result<(), String> {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    writeln!(out, "{text}").and_then(|()| out.flush()).map_err(|error| error.to_string())
}

pub(crate) fn wait_input() -> Result<(), String> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).map(drop).map_err(|error| error.to_string())
}

fn pointer_button(button: Option<Press>) -> egui::PointerButton {
    match button {
        Some(Press::Secondary) => egui::PointerButton::Secondary,
        Some(Press::Primary) | None => egui::PointerButton::Primary,
    }
}
