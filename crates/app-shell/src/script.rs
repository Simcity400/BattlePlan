use std::path::PathBuf;

use app_state::app::{AppEvent, Location};
use app_state::export::Target;
use app_state::layout::PageId;
use app_state::leaving::Leave;
use app_state::pages::PagesEvent;
use app_state::playback::{PlaybackEvent, Speed, Step as Stride};
use app_state::session::{CampaignEvent, Role};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    Map,
    Analytics,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Move {
    HourBack,
    HourOn,
    DayBack,
    DayOn,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Press {
    Primary,
    Secondary,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Step {
    Load(PathBuf),
    Open { role: u16, path: PathBuf },
    Close { role: u16 },
    Show { role: u16 },
    Go(Place),
    Page(String),
    Seek(i32),
    Play,
    Pause,
    Toggle,
    Step(Move),
    Speed(usize),
    ScrubBegin(f64),
    ScrubMove(f64),
    ScrubEnd,
    Export,
    ExportStart,
    CheckUpdates,
    Leave,
    Click { x: f32, y: f32, button: Option<Press> },
    Key { name: String, ctrl: Option<bool>, shift: Option<bool> },
    Text(String),
    Press(String),
    SettingsPatch(serde_json::Value),
    Focus(bool),
    RetryMap,
    RetryWidget(usize),
    Frames { count: u32, dt: f64 },
    Settle,
    Hide,
    Unhide,
    DeviceLost,
    Shot(PathBuf),
    Snapshot(PathBuf),
}

pub enum Action {
    App(AppEvent),
    Press(String),
    SettingsPatch(serde_json::Value),
    Input(Vec<egui::Event>),
    RetryWidget(usize),
    Frames { count: u32, dt: f64 },
    Settle,
    Visible(bool),
    DeviceLost,
    Shot(PathBuf),
    Snapshot(PathBuf),
}

pub fn parse(text: &str) -> Result<Vec<Step>, String> {
    serde_json::from_str(text).map_err(|error| format!("The script isn’t a list of steps this BattlePlan reads: {error}"))
}

fn playback(event: PlaybackEvent) -> Action {
    Action::App(AppEvent::Playback(event))
}

pub fn action(step: Step) -> Result<Action, String> {
    Ok(match step {
        Step::Load(path) => Action::App(AppEvent::Load(path)),
        Step::Open { role, path } => Action::App(AppEvent::Campaign(Role(role), CampaignEvent::Open(path))),
        Step::Close { role } => Action::App(AppEvent::Campaign(Role(role), CampaignEvent::Close)),
        Step::Show { role } => Action::App(AppEvent::Show(Role(role))),
        Step::Go(Place::Map) => Action::App(AppEvent::Go(Location::Map)),
        Step::Go(Place::Analytics) => Action::App(AppEvent::Go(Location::Analytics)),
        Step::Page(id) => Action::App(AppEvent::Pages(PagesEvent::Show(PageId(id)))),
        Step::Seek(hour) => playback(PlaybackEvent::Seek(hour)),
        Step::Play => playback(PlaybackEvent::Play),
        Step::Pause => playback(PlaybackEvent::Pause),
        Step::Toggle => playback(PlaybackEvent::Toggle),
        Step::Step(by) => playback(PlaybackEvent::Step(match by {
            Move::HourBack => Stride::HourBack,
            Move::HourOn => Stride::HourOn,
            Move::DayBack => Stride::DayBack,
            Move::DayOn => Stride::DayOn,
        })),
        Step::Speed(index) => playback(PlaybackEvent::Speed(Speed::at(index).ok_or_else(|| format!("There is no speed {index}; the speeds are 0 to {}.", Speed::all().count() - 1))?)),
        Step::ScrubBegin(at) => playback(PlaybackEvent::ScrubBegin(at)),
        Step::ScrubMove(at) => playback(PlaybackEvent::ScrubMove(at)),
        Step::ScrubEnd => playback(PlaybackEvent::ScrubEnd),
        Step::Export => Action::App(AppEvent::ExportOf(Target::Map)),
        Step::ExportStart => Action::App(AppEvent::Export(app_state::export::ExportEvent::Start)),
        Step::CheckUpdates => Action::App(AppEvent::Update(app_state::update::UpdateEvent::Check)),
        Step::Leave => Action::App(AppEvent::Leave(Leave::Close)),
        Step::Click { x, y, button } => {
            let pos = egui::pos2(x, y);
            let button = match button.unwrap_or(Press::Primary) {
                Press::Primary => egui::PointerButton::Primary,
                Press::Secondary => egui::PointerButton::Secondary,
            };
            let press = |pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE };
            Action::Input(vec![egui::Event::PointerMoved(pos), press(true), press(false)])
        }
        Step::Key { name, ctrl, shift } => {
            let key = egui::Key::from_name(&name).ok_or_else(|| format!("“{name}” isn’t a key name."))?;
            let modifiers = egui::Modifiers { ctrl: ctrl.unwrap_or(false), command: ctrl.unwrap_or(false), shift: shift.unwrap_or(false), ..egui::Modifiers::NONE };
            let event = |pressed| egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers };
            Action::Input(vec![event(true), event(false)])
        }
        Step::Text(text) => Action::Input(vec![egui::Event::Text(text)]),
        Step::Press(label) => Action::Press(label),
        Step::SettingsPatch(patch) => Action::SettingsPatch(patch),
        Step::Focus(on) => Action::Input(vec![egui::Event::WindowFocused(on)]),
        Step::RetryMap => Action::App(AppEvent::Map(app_state::map::MapSurface::Page, app_state::map::MapEvent::Retry)),
        Step::RetryWidget(index) => Action::RetryWidget(index),
        Step::Frames { count, dt } => Action::Frames { count, dt },
        Step::Settle => Action::Settle,
        Step::Hide => Action::Visible(false),
        Step::Unhide => Action::Visible(true),
        Step::DeviceLost => Action::DeviceLost,
        Step::Shot(path) => Action::Shot(path),
        Step::Snapshot(path) => Action::Snapshot(path),
    })
}

pub fn click(at: egui::Pos2) -> Vec<egui::Event> {
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    vec![egui::Event::PointerMoved(at), press(true), press(false)]
}

fn merge(into: &mut serde_json::Value, patch: serde_json::Value) {
    match (into, patch) {
        (serde_json::Value::Object(into), serde_json::Value::Object(patch)) => {
            for (key, value) in patch {
                merge(into.entry(key).or_insert(serde_json::Value::Null), value);
            }
        }
        (into, patch) => *into = patch,
    }
}

pub fn patched(settings: &app_state::settings::Settings, patch: serde_json::Value) -> Result<AppEvent, String> {
    let mut value = serde_json::to_value(settings).map_err(|error| error.to_string())?;
    merge(&mut value, patch);
    serde_json::from_value(value).map(AppEvent::Settings).map_err(|error| format!("The settings patch doesn’t fit the settings: {error}"))
}
