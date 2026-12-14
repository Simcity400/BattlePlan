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
    HoldPreviews,
    Scratch(PathBuf),
    OsClick(String),
    Rename([PathBuf; 2]),
    ReplaceOnOpen(PathBuf),
    FinishBudget(u64),
    AnswerWait(u64),
    Say(String),
    WaitInput,
    ReleasePool,
    FailWrites(u32),
    UnconfirmWrites(u32),
    ReleaseFiles,
    Resize([u32; 2]),
    Wheel { x: f32, y: f32, #[serde(default)] dx: f32, dy: f32, #[serde(default)] unit: Option<WheelUnit> },
    Until { label: String, frames: u32 },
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
    UntilPictured { name: String, seconds: f64 },
    Seeks { name: String, at: Vec<f64>, seconds: f64, #[serde(default)] release_caches: bool },
    Drag { name: String, sweeps: Vec<u32>, seconds: f64 },
    Play { name: String, speeds: Vec<u8>, from: f64, seconds: f64, #[serde(default)] hover: Vec<[f32; 2]> },
    StartupReport { name: String },
    ExportScrub { name: String, at: Vec<f64>, #[serde(default)] drag_steps: u32, seconds: f64, #[serde(default)] release_caches: bool },
    Interactions { name: String, seconds: f64 },
    MapInteractions { name: String, seconds: f64 },
    Catalogue(PathBuf),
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

pub enum Action {
    App(Box<AppEvent>),
    DownOn(String),
    MoveBy { dx: f32, dy: f32 },
    UpHere,
    Timeout(u32),
    FailJobs(u32),
    Scramble(u64),
    Until { label: String, frames: u32 },
    Input(Vec<egui::Event>),
    Press(String),
    A11yClick(String),
    RetryWidget(usize),
    Frames { count: u32, dt: f64 },
    Wait(u64),
    Settle,
    ReleaseCaches,
    Visible(bool),
    Scheme(Scheme),
    DeviceLost,
    PopOutLost,
    HoldFiles(bool),
    HoldPool(bool),
    HoldPreviews,
    Scratch(PathBuf),
    OsClick(String),
    Rename([PathBuf; 2]),
    ReplaceOnOpen(PathBuf),
    FinishBudget(u64),
    AnswerWait(u64),
    Say(String),
    WaitInput,
    FailWrites(u32),
    UnconfirmWrites(u32),
    Resize([u32; 2]),
    Shot(PathBuf),
    PopoutShot(PathBuf),
    Snapshot(PathBuf),
    Draw(bool),
    FullScreen(bool),
    Measure(Measure),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Measure {
    Start { name: String, beside: Option<PathBuf> },
    UntilPictured { name: String, seconds: f64 },
    Seeks { name: String, at: Vec<f64>, seconds: f64, release_caches: bool },
    Drag { name: String, sweeps: Vec<u32>, seconds: f64 },
    Play { name: String, speeds: Vec<u8>, from: f64, seconds: f64, hover: Vec<[f32; 2]> },
    StartupReport { name: String },
    ExportScrub { name: String, at: Vec<f64>, drag_steps: u32, seconds: f64, release_caches: bool },
    Interactions { name: String, seconds: f64 },
    MapInteractions { name: String, seconds: f64 },
    Catalogue(PathBuf),
}

pub const CONFINED: &str = "A script step only touches files under the data folder or the scratch folder its script names first";
pub const NEEDS_DATA: &str = "Fixture and fault script steps need an explicit --data folder outside the default profile";

impl Action {
    pub fn fixture_step(&self) -> Option<&'static str> {
        match self {
            Action::App(_) => Some("app"),
            Action::ReplaceOnOpen(_) => Some("replace-on-open"),
            Action::Rename(_) => Some("rename"),
            Action::HoldFiles(_) => Some("hold-files"),
            Action::HoldPool(_) => Some("hold-pool"),
            Action::HoldPreviews => Some("hold-previews"),
            Action::FailWrites(_) => Some("fail-writes"),
            Action::UnconfirmWrites(_) => Some("unconfirm-writes"),
            Action::FailJobs(_) => Some("fail-jobs"),
            Action::FinishBudget(_) => Some("finish-budget"),
            Action::AnswerWait(_) => Some("answer-wait"),
            Action::Scramble(_) => Some("scramble"),
            Action::DeviceLost => Some("device-lost"),
            Action::Timeout(_) => Some("timeout"),
            Action::Scratch(_) => Some("scratch"),
            Action::DownOn(_)
            | Action::MoveBy { .. }
            | Action::UpHere
            | Action::Until { .. }
            | Action::Input(_)
            | Action::Press(_)
            | Action::A11yClick(_)
            | Action::RetryWidget(_)
            | Action::Frames { .. }
            | Action::Wait(_)
            | Action::Settle
            | Action::ReleaseCaches
            | Action::Visible(_)
            | Action::Scheme(_)
            | Action::PopOutLost
            | Action::OsClick(_)
            | Action::Say(_)
            | Action::WaitInput
            | Action::Resize(_)
            | Action::Shot(_)
            | Action::PopoutShot(_)
            | Action::Snapshot(_)
            | Action::Draw(_)
            | Action::FullScreen(_)
            | Action::Measure(_) => None,
        }
    }
}

pub fn allow(action: &Action, explicit_data: bool) -> Result<(), String> {
    match action.fixture_step() {
        Some(name) if !explicit_data => Err(format!("{NEEDS_DATA}: “{name}” was refused.")),
        _ => Ok(()),
    }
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

pub fn action(step: Step) -> Result<Action, String> {
    Ok(match step {
        Step::App(event) => Action::App(event),
        Step::Frames { count, dt } => Action::Frames { count, dt },
        Step::Wait(millis) => Action::Wait(millis),
        Step::Settle => Action::Settle,
        Step::ReleaseCaches => Action::ReleaseCaches,
        Step::Shot(path) => Action::Shot(path),
        Step::PopoutShot(path) => Action::PopoutShot(path),
        Step::Snapshot(path) => Action::Snapshot(path),
        Step::Hide => Action::Visible(false),
        Step::Unhide => Action::Visible(true),
        Step::DeviceLost => Action::DeviceLost,
        Step::PopoutLost => Action::PopOutLost,
        Step::Click { x, y, button } => {
            let button = match button.unwrap_or(Press::Primary) {
                Press::Primary => egui::PointerButton::Primary,
                Press::Secondary => egui::PointerButton::Secondary,
            };
            Action::Input(click(egui::pos2(x, y), button))
        }
        Step::Key { name, ctrl, shift } => {
            let key = egui::Key::from_name(&name).ok_or_else(|| format!("“{name}” isn’t a key name."))?;
            let modifiers = egui::Modifiers { ctrl: ctrl.unwrap_or(false), command: ctrl.unwrap_or(false), shift: shift.unwrap_or(false), ..egui::Modifiers::NONE };
            let event = |pressed| egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers };
            Action::Input(vec![event(true), event(false)])
        }
        Step::Text(text) => Action::Input(vec![egui::Event::Text(text)]),
        Step::Press(label) => Action::Press(label),
        Step::A11yClick(label) => Action::A11yClick(label),
        Step::Focus(on) => Action::Input(vec![egui::Event::WindowFocused(on)]),
        Step::Scheme(scheme) => Action::Scheme(scheme),
        Step::RetryWidget(index) => Action::RetryWidget(index),
        Step::HoldFiles => Action::HoldFiles(true),
        Step::HoldPool => Action::HoldPool(true),
        Step::HoldPreviews => Action::HoldPreviews,
        Step::Scratch(folder) => Action::Scratch(folder),
        Step::OsClick(label) => Action::OsClick(label),
        Step::Rename(paths) => Action::Rename(paths),
        Step::ReplaceOnOpen(from) => Action::ReplaceOnOpen(from),
        Step::FinishBudget(millis) => Action::FinishBudget(millis),
        Step::AnswerWait(millis) => Action::AnswerWait(millis),
        Step::Say(text) => Action::Say(text),
        Step::WaitInput => Action::WaitInput,
        Step::ReleasePool => Action::HoldPool(false),
        Step::FailWrites(writes) => Action::FailWrites(writes),
        Step::UnconfirmWrites(writes) => Action::UnconfirmWrites(writes),
        Step::ReleaseFiles => Action::HoldFiles(false),
        Step::Resize(size) => Action::Resize(size),
        Step::Until { label, frames } => Action::Until { label, frames },
        Step::Down { x, y, button } => Action::Input(vec![egui::Event::PointerMoved(egui::pos2(x, y)), egui::Event::PointerButton { pos: egui::pos2(x, y), button: pointer_button(button), pressed: true, modifiers: egui::Modifiers::NONE }]),
        Step::Up { x, y, button } => Action::Input(vec![egui::Event::PointerMoved(egui::pos2(x, y)), egui::Event::PointerButton { pos: egui::pos2(x, y), button: pointer_button(button), pressed: false, modifiers: egui::Modifiers::NONE }]),
        Step::Leave => Action::Input(vec![egui::Event::PointerGone]),
        Step::Timeout(turns) => Action::Timeout(turns),
        Step::FailJobs(jobs) => Action::FailJobs(jobs),
        Step::Scramble(seed) => Action::Scramble(seed),
        Step::Move { x, y } => Action::Input(vec![egui::Event::PointerMoved(egui::pos2(x, y))]),
        Step::DownOn(label) => Action::DownOn(label),
        Step::MoveBy { dx, dy } => Action::MoveBy { dx, dy },
        Step::UpHere => Action::UpHere,
        Step::Draw(on) => Action::Draw(on),
        Step::FullScreen(on) => Action::FullScreen(on),
        Step::Measure { name, beside } => Action::Measure(Measure::Start { name, beside }),
        Step::UntilPictured { name, seconds } => Action::Measure(Measure::UntilPictured { name, seconds }),
        Step::Seeks { name, at, seconds, release_caches } => Action::Measure(Measure::Seeks { name, at, seconds, release_caches }),
        Step::Drag { name, sweeps, seconds } => Action::Measure(Measure::Drag { name, sweeps, seconds }),
        Step::Play { name, speeds, from, seconds, hover } => Action::Measure(Measure::Play { name, speeds, from, seconds, hover }),
        Step::StartupReport { name } => Action::Measure(Measure::StartupReport { name }),
        Step::ExportScrub { name, at, drag_steps, seconds, release_caches } => Action::Measure(Measure::ExportScrub { name, at, drag_steps, seconds, release_caches }),
        Step::Interactions { name, seconds } => Action::Measure(Measure::Interactions { name, seconds }),
        Step::MapInteractions { name, seconds } => Action::Measure(Measure::MapInteractions { name, seconds }),
        Step::Catalogue(path) => Action::Measure(Measure::Catalogue(path)),
        Step::Wheel { x, y, dx, dy, unit } => {
            let unit = match unit.unwrap_or(WheelUnit::Point) {
                WheelUnit::Point => egui::MouseWheelUnit::Point,
                WheelUnit::Line => egui::MouseWheelUnit::Line,
                WheelUnit::Page => egui::MouseWheelUnit::Page,
            };
            Action::Input(vec![
                egui::Event::PointerMoved(egui::pos2(x, y)),
                egui::Event::MouseWheel { unit, delta: egui::vec2(dx, dy), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE },
            ])
        }
    })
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

pub fn wait_input() -> Result<(), String> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).map(drop).map_err(|error| error.to_string())
}

fn pointer_button(button: Option<Press>) -> egui::PointerButton {
    match button {
        Some(Press::Secondary) => egui::PointerButton::Secondary,
        Some(Press::Primary) | None => egui::PointerButton::Primary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_step_reads_its_event_and_names_one_it_does_not_know() {
        let steps = parse(r#"[{"app": {"Tick": 0.5}}, {"app": "RetryArt"}, {"app": {"Room": [3, 4]}}, {"frames": {"count": 2, "dt": 0.25}}, "release-caches", {"interactions": {"name": "ui", "seconds": 10.0}}, {"map-interactions": {"name": "map", "seconds": 10.0}}]"#).unwrap();
        let events = [AppEvent::Tick(0.5), AppEvent::RetryArt, AppEvent::Room([3, 4])].map(|event| Step::App(Box::new(event)));
        assert_eq!(
            steps,
            [
                events.as_slice(),
                &[
                    Step::Frames { count: 2, dt: 0.25 },
                    Step::ReleaseCaches,
                    Step::Interactions { name: "ui".into(), seconds: 10.0 },
                    Step::MapInteractions { name: "map".into(), seconds: 10.0 },
                ],
            ]
            .concat()
        );
        let refused = parse(r#"[{"app": "NoSuchEvent"}]"#).unwrap_err();
        assert!(refused.contains("unknown variant `NoSuchEvent`"), "{refused}");
    }

    #[test]
    fn fixture_and_fault_steps_require_an_explicit_data_folder() {
        let fixtures = [
            Action::App(Box::new(AppEvent::Tick(0.0))),
            Action::ReplaceOnOpen(PathBuf::from("a")),
            Action::Rename([PathBuf::from("a"), PathBuf::from("b")]),
            Action::HoldFiles(true),
            Action::HoldPool(true),
            Action::HoldPreviews,
            Action::FailWrites(1),
            Action::UnconfirmWrites(1),
            Action::FailJobs(1),
            Action::FinishBudget(0),
            Action::AnswerWait(0),
            Action::Scramble(1),
            Action::DeviceLost,
            Action::Timeout(1),
            Action::Scratch(PathBuf::from("a")),
        ];
        for step in &fixtures {
            let name = step.fixture_step().expect("classified as fixture/fault");
            let refused = allow(step, false).expect_err("refused without --data");
            assert!(refused.contains(NEEDS_DATA) && refused.contains(name), "{refused}");
            assert!(allow(step, true).is_ok(), "{name} allowed with explicit --data");
        }
        let user_steps = [
            Action::Frames { count: 1, dt: 0.0 },
            Action::Settle,
            Action::Say("ready".into()),
            Action::WaitInput,
            Action::Press("Settings".into()),
            Action::Visible(false),
            Action::Scheme(Scheme::Light),
            Action::Snapshot(PathBuf::from("out.json")),
            Action::Shot(PathBuf::from("out.png")),
            Action::Draw(false),
        ];
        for step in &user_steps {
            assert!(allow(step, false).is_ok(), "user/record step allowed without --data");
        }
    }
}
