pub mod input;
pub mod layout;
pub mod line;
pub mod motion;
pub mod paint;

use std::path::PathBuf;
use std::sync::Arc;

use app_state::app::Location;
use app_state::layout::PageId;
use app_state::session::Role;
use scene_marks::Rect;
use widget_core::art::Art;
use widget_core::icons::Icon;

pub use layout::{Kind, Laid, Placed, lay_out};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Ctl {
    Campaign,
    Map,
    Analytics,
    AddPage,
    Page(usize),
    Archive,
    AddRecording,
    Search,
    Line(usize),
    Upgrade(usize),
    Pin(usize),
    Close(usize),
    Settings,
    Recorder,
    Update,
    Rail,
    Scrim,
    Collapse,
    Country,
    Play,
    Steps,
    Speed,
    History,
    Edit,
    ExportPage,
    AddWidget,
    ResetLayout,
    Discard,
    Done,
    DoneMenu,
    Aircraft,
    Exporting,
    Agent,
    Notices,
    More,
    ZoomOut,
    ZoomIn,
    Timeline,
    Date,
    Tool(Tool),
    Minimise,
    Maximise,
    CloseWindow,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tool {
    Settings,
    Restart,
    PopOut,
    FullScreen,
    Camera(usize),
    Overlays,
    Export,
    Mute,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToolGroup {
    Window,
    Camera,
    Output,
}

impl Tool {
    pub fn group(self) -> ToolGroup {
        match self {
            Tool::Settings | Tool::Restart | Tool::PopOut | Tool::FullScreen => ToolGroup::Window,
            Tool::Camera(_) | Tool::Overlays => ToolGroup::Camera,
            Tool::Export | Tool::Mute => ToolGroup::Output,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lead {
    Flag(Art),
    Icon(Icon),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Enter {
    Show(Role),
    Open(PathBuf),
    Retry,
    PickFolder,
    Refresh,
    Setup,
    EditsRetry,
    EditsDismiss,
    Recover(Role, crate::library_controls::Failure),
    Detail(Box<crate::chrome::FailureDetail>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub lead: Lead,
    pub title: String,
    pub upgrade: Option<app_base::ui_types::SaveUpgrade>,
    pub spoken: String,
    pub hover: Option<String>,
    pub current: bool,
    pub enter: Enter,
    pub close: Option<(Role, String)>,
    pub edit: Option<crate::library_controls::Row>,
    pub renaming: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LibLine {
    Row(Box<Row>),
    Note(String, Option<String>),
    Action(String, Enter),
}

fn percentage(progress: f32) -> String {
    widget_core::format::format_whole_percent(f64::from(progress))
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageRow {
    pub id: PageId,
    pub icon: crate::icon_style::Drawn,
    pub label: String,
    pub count: usize,
    pub unsaved: bool,
    pub current: bool,
    pub renaming: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CampaignChip {
    pub title: String,
    pub mods: Option<String>,
    pub flag: Option<Art>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Side {
    pub width: f32,
    pub range: (f32, f32),
    pub shown: f32,
    pub float: Float,
    pub campaign: Option<CampaignChip>,
    pub tint_at: Option<f32>,
    pub map_current: bool,
    pub analytics_open: bool,
    pub pages: Vec<PageRow>,
    pub archive: bool,
    pub library: Arc<[LibLine]>,
    pub sole: Option<app_state::library::Sole>,
    pub settings_current: bool,
    pub icons: SideIcons,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SideIcons {
    pub map: crate::icon_style::Drawn,
    pub analytics: crate::icon_style::Drawn,
    pub library: crate::icon_style::Drawn,
}

impl Default for SideIcons {
    fn default() -> Self {
        let plain = |icon| crate::icon_style::Drawn::Glyph(icon, None);
        Self { map: plain(Icon::Map), analytics: plain(Icon::Grid), library: plain(Icon::Folder) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Float {
    Docked,
    Peek,
    Over,
}

impl Side {
    pub fn floating(&self) -> bool {
        self.float != Float::Docked
    }

    pub fn same_layout(&self, other: &Self) -> bool {
        self.width == other.width
            && self.range == other.range
            && self.shown == other.shown
            && self.float == other.float
            && self.campaign == other.campaign
            && self.tint_at.is_some() == other.tint_at.is_some()
            && self.map_current == other.map_current
            && self.analytics_open == other.analytics_open
            && self.pages == other.pages
            && self.archive == other.archive
            && self.library == other.library
            && self.settings_current == other.settings_current
            && self.icons == other.icons
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CountryChip {
    pub title: String,
    pub note: Option<String>,
    pub flag: Option<Art>,
    pub spoken: String,
    pub open: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transport {
    pub playing: bool,
    pub can_play: bool,
    pub open: bool,
    pub speed: String,
    pub speed_name: &'static str,
    pub speed_open: bool,
    pub paused_by: f32,
    pub speed_was: Option<(String, f32)>,
    pub steps: Steps,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Steps {
    pub level: Option<u8>,
    pub filled: f32,
    pub hovers: [String; app_state::speeds::LEVELS],
    pub missing: Option<String>,
    pub spoken: String,
}

pub const STEPS: u8 = app_state::speeds::LEVELS as u8;

pub fn speed_parts(label: &str) -> (&str, &str) {
    label.split_once(' ').unwrap_or((label, ""))
}

pub use app_base::chrome_host::{AircraftChip, Dot, PageNote};

#[derive(Clone, Debug, PartialEq)]
pub struct ExportChip {
    pub title: String,
    pub spoken: String,
    pub progress: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub sidebar_shown: bool,
    pub breadcrumb: Option<(String, String)>,
    pub country: Option<CountryChip>,
    pub transport: Option<Transport>,
    pub history: Option<String>,
    pub page_actions: PageActions,
    pub aircraft: Option<AircraftChip>,
    pub note: Option<PageNote>,
    pub exporting: Option<ExportChip>,
    pub agent: Option<String>,
    pub tools: Option<Tools>,
    pub notices: Option<(crate::components::Severity, usize)>,
    pub actions_shown: f32,
    pub actions_was: Option<PageActions>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageActions {
    None,
    View,
    Arranging { reset: bool, dirty: bool },
}

impl PageActions {
    pub fn arranging(self) -> bool {
        matches!(self, PageActions::Arranging { .. })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    pub extent: line::Extent,
    pub position: f64,
    pub drawn: f64,
    pub gaps: Vec<(f64, f64)>,
    pub loads: Vec<(f64, String)>,
    pub enabled: bool,
    pub playing: bool,
    pub dim: f32,
    pub key: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tools {
    pub restart: bool,
    pub popout: Option<bool>,
    pub full_screen: bool,
    pub camera: Option<(usize, bool)>,
    pub overlays: bool,
    pub export: bool,
    pub muted: Option<bool>,
    pub pane_cut: Option<String>,
}

pub(super) fn cue<'a>(model: &'a Model, laid: &layout::Laid, ctl: Ctl) -> Option<&'a str> {
    let cued = match ctl {
        Ctl::Tool(Tool::FullScreen) => true,
        Ctl::More => laid.folded.contains(&Tool::FullScreen),
        _ => false,
    };
    model.bar.tools.as_ref().and_then(|tools| tools.pane_cut.as_deref()).filter(|_| cued)
}

impl Tools {
    pub fn list(&self) -> Vec<Tool> {
        let mut list = vec![Tool::Settings];
        if self.restart {
            list.push(Tool::Restart);
        }
        if self.popout.is_some() {
            list.push(Tool::PopOut);
        }
        if self.full_screen {
            list.push(Tool::FullScreen);
        }
        if let Some((_, overlays)) = self.camera {
            list.extend((0..crate::map_controls::MODES.len()).map(Tool::Camera));
            if overlays {
                list.push(Tool::Overlays);
            }
        }
        if self.export {
            list.push(Tool::Export);
        }
        if self.muted.is_some() {
            list.push(Tool::Mute);
        }
        list
    }

    pub fn selected(&self, tool: Tool) -> bool {
        match tool {
            Tool::PopOut => self.popout == Some(true),
            Tool::Camera(at) => self.camera.is_some_and(|(mode, _)| mode == at),
            Tool::Overlays => self.overlays,
            Tool::Mute => self.muted == Some(true),
            _ => false,
        }
    }
}

pub fn action_word(bar: &Bar, ctl: Ctl) -> &'static str {
    let tools = bar.tools.as_ref();
    match ctl {
        Ctl::Edit => crate::arrange::EDIT,
        Ctl::ExportPage => input::EXPORT_PAGE,
        Ctl::AddWidget => crate::arrange::ADD_WIDGET,
        Ctl::ResetLayout => crate::arrange::CONFIRM_RESET,
        Ctl::Tool(Tool::Mute) if tools.is_some_and(|tools| tools.muted == Some(true)) => crate::chrome::UNMUTE,
        Ctl::Tool(Tool::PopOut) if tools.is_some_and(|tools| tools.popout == Some(true)) => crate::map::BRING_BACK,
        Ctl::Tool(tool) => input::tool_name(tool),
        _ => "",
    }
}

pub fn tool_icon(tool: Tool) -> Icon {
    match tool {
        Tool::Settings => Icon::Settings,
        Tool::PopOut => Icon::External,
        Tool::FullScreen => Icon::Expand,
        Tool::Restart => Icon::Refresh,
        Tool::Camera(at) => crate::map_controls::MODES.get(at).map_or(Icon::Eye, |mode| mode.icon),
        Tool::Overlays => Icon::Eye,
        Tool::Export => Icon::Download,
        Tool::Mute => Icon::Volume,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub location: Location,
    pub side: Option<Side>,
    pub narrow: bool,
    pub bar: Bar,
    pub timeline: Option<Timeline>,
    pub maximised: bool,
    pub full_screen: bool,
    pub brand: Option<scene_marks::ArtId>,
}

impl Model {
    pub fn enabled(&self, ctl: Ctl) -> bool {
        let transport = self.bar.transport.as_ref();
        match ctl {
            Ctl::Campaign | Ctl::Map | Ctl::Analytics | Ctl::AddPage | Ctl::Page(_) | Ctl::Country | Ctl::History => self.timeline.is_some(),
            Ctl::Play => transport.is_some_and(|t| t.can_play),
            Ctl::Speed | Ctl::Steps => transport.is_some_and(|t| t.open),
            Ctl::ZoomIn | Ctl::ZoomOut | Ctl::Timeline | Ctl::Date => self.timeline.as_ref().is_some_and(|t| t.enabled),
            _ => true,
        }
    }

    pub fn same_layout(&self, other: &Self) -> bool {
        let same_side = match (&self.side, &other.side) {
            (Some(a), Some(b)) => a.same_layout(b),
            (None, None) => true,
            _ => false,
        };
        self.location == other.location
            && same_side
            && self.narrow == other.narrow
            && self.bar == other.bar
            && self.timeline.is_some() == other.timeline.is_some()
            && self.maximised == other.maximised
            && self.full_screen == other.full_screen
            && self.brand == other.brand
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub hovered: Option<Ctl>,
    pub pressed: Option<Ctl>,
    pub focused: Option<Ctl>,
    pub glow: Vec<(Ctl, f32)>,
    pub line_hover: Option<f32>,
    pub scrubbing: bool,
    pub step_hover: Option<u8>,
}

impl Look {
    pub fn glow_of(&self, ctl: Ctl) -> f32 {
        self.glow.iter().find(|(at, _)| *at == ctl).map_or(if self.hovered == Some(ctl) { 1.0 } else { 0.0 }, |(_, amount)| *amount)
    }

    pub fn step_glow(&mut self, glowing: &[Ctl], rate: f32) -> bool {
        let mut next: Vec<(Ctl, f32)> = Vec::new();
        for &ctl in glowing.iter().chain(self.glow.iter().map(|(ctl, _)| ctl)) {
            if next.iter().any(|(at, _)| *at == ctl) {
                continue;
            }
            let was = self.glow.iter().find(|(at, _)| *at == ctl).map_or(0.0, |(_, amount)| *amount);
            let goal = if self.hovered == Some(ctl) { 1.0 } else { 0.0 };
            let amount = if goal > was { (was + rate).min(goal) } else { (was - rate).max(goal) };
            if amount > 0.0 {
                next.push((ctl, amount));
            }
        }
        let moving = next.iter().any(|(ctl, amount)| *amount < 1.0 || self.hovered != Some(*ctl));
        self.glow = next;
        moving
    }
}

#[derive(Clone, Debug, Default)]
pub struct Scroll {
    pub pages: f32,
    pub pages_target: f32,
    pub pages_started: bool,
    pub library: f32,
    pub library_target: f32,
    pub library_started: bool,
}

impl Scroll {
    pub fn moving(&self) -> bool {
        (self.pages_target - self.pages).abs() > 0.0 || (self.library_target - self.library).abs() > 0.0
    }

    pub fn stop(&mut self) {
        self.pages_target = self.pages;
        self.pages_started = false;
        self.library_target = self.library;
        self.library_started = false;
    }
}

#[derive(Default)]
pub struct Frame {
    pub laid: Option<Arc<Laid>>,
    pub motion: motion::Motion,
    pub look: Look,
    pub scroll: Scroll,
    pub current_page: Option<usize>,
    pub library_query: Option<String>,
    pub view: Option<(u64, line::View, line::View)>,
    pub least: f64,
}

impl Frame {
    pub fn view(&self, timeline: &Timeline) -> line::View {
        match self.view {
            Some((key, _, shown)) if key == timeline.key => shown,
            _ => line::View::whole(timeline.extent),
        }
    }

    pub fn goal(&self, timeline: &Timeline) -> line::View {
        match self.view {
            Some((key, goal, _)) if key == timeline.key => goal,
            _ => line::View::whole(timeline.extent),
        }
    }

    pub fn set_goal(&mut self, timeline: &Timeline, goal: line::View) {
        let shown = self.view(timeline);
        self.view = Some((timeline.key, goal, shown));
    }

    pub fn ease(&mut self, timeline: &Timeline, keep: f64, least: f64, follow: (f64, f64), snap: f64) -> bool {
        let mut goal = self.goal(timeline).within(timeline.extent, least);
        let (ahead, behind) = follow;
        let ahead_of = timeline.position > goal.from + goal.span() * ahead && goal.to < timeline.extent.last;
        if timeline.enabled && timeline.playing && (!goal.shown(timeline.position) || ahead_of) {
            let span = goal.span();
            goal = line::View { from: timeline.position - span * behind, to: timeline.position - span * behind + span }.within(timeline.extent, least);
        }
        let shown = self.view(timeline).within(timeline.extent, least).eased(goal, keep, snap);
        self.view = Some((timeline.key, goal, shown));
        shown != goal
    }
}

pub fn contains(rect: Rect, x: f32, y: f32) -> bool {
    x >= rect.x0 && x <= rect.x1 && y >= rect.y0 && y <= rect.y1
}

pub fn half(value: f32) -> f32 {
    f32::midpoint(value, 0.0)
}

pub fn mid(a: f32, b: f32) -> f32 {
    f32::midpoint(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_layout_ignores_sidebar_tint_slide_position() {
        let make = |tint_at: Option<f32>| Side {
            width: 220.0,
            range: (180.0, 320.0),
            shown: 1.0,
            float: Float::Docked,
            campaign: None,
            tint_at,
            map_current: false,
            analytics_open: true,
            pages: vec![],
            archive: false,
            library: Arc::default(),
            sole: None,
            settings_current: false,
            icons: SideIcons::default(),
        };
        assert!(make(Some(12.0)).same_layout(&make(Some(64.0))), "sliding tint_at keeps the sidebar layout cached");
        assert!(!make(None).same_layout(&make(Some(12.0))), "showing or hiding tint_at still invalidates layout");
        let opened = Side { archive: true, ..make(None) };
        assert!(!opened.same_layout(&make(None)), "opening an empty archive still needs space for search");
    }
}
