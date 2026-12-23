use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use app_state::app::App;
use app_state::layout::{Placement, PlacementId, ViewRef};
use app_state::pages::{Edit, Panel};
use app_state::session::{Branch, Role};
use scene_style::{ChromeStyle, FamilyStyles, Tokens};

use crate::draw_pass::PreparedPass;
use crate::ui_types::{AircraftView, ExportShown, FailureDetail, Grid, HeaderShown, IconMenu, MapGearInputs, MapStill, Out, PopOutShown, Preview, RecordedWith, RowChoices, SaveUpgrade, Spot};

pub type Pixels = [u32; 2];

pub const WIDGET_SETTINGS: &str = "Widget Settings";
pub const TRY_AGAIN: &str = "Try Again";
pub const DISMISS: &str = "Dismiss";
pub const CANCEL: &str = "Cancel";
pub const RESET: &str = "Reset";
pub const OPEN_RECORDING: &str = "Open A Recording";
pub use app_kit::recorded::OpenFailure;
pub const RECORDING_GAPS: &str = "Recording Gaps";
pub const IMPORT_THEME: &str = "Import A Theme";
pub const EXPORT_THEME: &str = "Export";
pub const STORE_IMAGE: &str = "Choose An Image";
pub const FFMPEG_PATH: &str = "FFmpeg Location";
pub const PINNED_OUTSIDE: &str = "The pinned moment is not in this campaign";

pub const PREVIEWS: u32 = 256;

pub fn preview(slot: u32) -> PlacementId {
    PlacementId(u32::MAX - slot.min(PREVIEWS - 1))
}

pub fn is_preview(placement: PlacementId) -> bool {
    placement.0 > u32::MAX - PREVIEWS
}

pub fn pixels(size: egui::Vec2, pixels_per_point: f32) -> scene_marks::ArtSize {
    let size = size * pixels_per_point;
    [size.x.round().max(1.0) as u32, size.y.round().max(1.0) as u32]
}

pub fn edit_overlay_id() -> egui::Id {
    egui::Id::new("edit overlay")
}

pub fn editing(app: &App) -> Option<(&[Placement], &Panel)> {
    match app.pages().edit(app.pages().shown()) {
        Edit::Editing { draft, panel } => Some((draft.as_slice(), panel)),
        Edit::Viewing => None,
    }
}

pub fn inset(metrics: app_state::layout::GridMetrics) -> f32 {
    metrics.gap
}

pub fn grid_width(view_width: f32, metrics: app_state::layout::GridMetrics) -> f32 {
    (view_width - inset(metrics) - inset(metrics)).max(0.0).round()
}

pub fn tooltip_id(at: usize) -> egui::Id {
    egui::Id::new(("tooltip", at))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Encoders {
    pub media_foundation: Option<String>,
    pub ffmpeg: Option<String>,
}

pub fn encoders<M, F>(media_foundation: &Result<M, String>, ffmpeg: &Result<F, String>) -> Encoders {
    Encoders { media_foundation: media_foundation.as_ref().err().cloned(), ffmpeg: ffmpeg.as_ref().err().cloned() }
}

pub fn history_labels(branches: &[Branch]) -> BTreeMap<u64, String> {
    use widget_data::date::format_day;
    let names: Vec<String> = branches
        .iter()
        .map(|branch| match (branch.main, branch.fork) {
            (true, _) => "Main Branches".to_owned(),
            (false, Some(fork)) => format!("Left Behind {}", format_day(fork)),
            (false, None) => format!("Separate From {}", format_day(branch.extent.first)),
        })
        .collect();
    branches
        .iter()
        .enumerate()
        .map(|(at, branch)| {
            let same = names.iter().filter(|name| **name == names[at]).count();
            let number = names[..at].iter().filter(|name| **name == names[at]).count() + 1;
            (branch.id, if same > 1 { format!("{} ({number})", names[at]) } else { names[at].clone() })
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    Busy,
    Refused,
    Unsaved,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageNote {
    pub title: String,
    pub value: Option<String>,
    pub progress: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AircraftChip {
    pub title: String,
    pub spoken: String,
    pub tip: String,
    pub open: bool,
    pub dot: Option<Dot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramePlane {
    SideBack,
    SideTint,
    Side,
    SideGlass,
    Bar,
    BarGlass,
    Top,
}

pub struct BuiltFrame {
    pub easing: bool,
    pub peeking: bool,
    pub planes: Vec<(FramePlane, scene_render::Layer, scene_marks::Build)>,
    pub wants: Vec<(Arc<str>, scene_marks::ArtSize)>,
}

#[derive(Clone, Debug)]
pub struct RecordingMeta {
    pub reader_id: usize,
    pub recorded_with: RecordedWith,
    pub unheld: Vec<unheld::Group>,
}

#[derive(Clone, Copy, Debug)]
pub struct CardPlace {
    pub anchor: egui::Rect,
    pub within: egui::Rect,
    pub hole: Option<egui::Rect>,
    pub label: Option<egui::Rect>,
}

pub struct Shown<'a> {
    pub app: &'a App,
    pub open_failure: fn(&str) -> OpenFailure,
    pub map: Option<&'a app_state::map::MapView>,
    pub map_refused: Option<&'a str>,
    pub map_loading: Option<String>,
    pub page_note: Option<PageNote>,
    pub map_pane_cut: Option<String>,
    pub upgrades: BTreeMap<Role, SaveUpgrade>,
    pub map_tile: Option<egui::Rect>,
    pub grid_height: f32,
    pub grid_inset: f32,
    pub semantics: &'a [crate::access::Frame],
    pub spots: &'a [Spot],
    pub tooltips: &'a [(widget_data::Tooltip, CardPlace)],
    pub row_choices: Option<&'a RowChoices>,
    pub widget_country_name: &'a dyn Fn(&Placement, &str) -> Option<String>,
    pub cells: Option<Grid>,
    pub unavailable: &'a BTreeMap<ViewRef, String>,
    pub drilled_previews: BTreeMap<ViewRef, Placement>,
    pub map_still: Option<&'a MapStill>,
    pub header: Option<&'a HeaderShown>,
    pub diagnostics: Option<&'a str>,
    pub detail: Option<&'a FailureDetail>,
    pub icon_menu: Option<&'a IconMenu>,
    pub fonts: Option<&'a [scene_text::InstalledFamily]>,
    pub uses: &'a [Use],
    pub inspected: Option<&'a Inspected>,
    pub pointer: Option<egui::Pos2>,
    pub announcement: Option<&'a str>,
    pub map_access: Option<crate::access::MapTree<'a>>,
    pub map_ring: Option<egui::Rect>,
    pub details: &'a [crate::access::Window],
    pub aircraft: Option<AircraftView<'a>>,
    pub recording: Option<RecordingMeta>,
    pub export: ExportShown<'a>,
    pub map_inputs: MapGearInputs<'a>,
    pub encoders: Option<&'a Encoders>,
    pub version: &'a str,
    pub text: &'a dyn scene_marks::TextMeasure,
    pub brand: Option<scene_marks::ArtId>,
    pub maximised: bool,
    pub full_screen: bool,
    pub agent: Option<&'a str>,
    pub stage: &'a crate::ui_types::Stage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Paint {
    Role(scene_style::ColourRole),
    Series(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct UsageAsk {
    pub paints: Vec<Paint>,
    pub skip: Vec<egui::Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Use {
    pub rect: egui::Rect,
    pub radius: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InspectAsk {
    pub at: egui::Pos2,
    pub skip: Vec<egui::Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inspected {
    pub at: egui::Pos2,
    pub found: Option<(scene_style::ColourRole, Use)>,
}

pub trait ChromeHost: PreparedPass {
    fn replace_device(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat);
    fn set_native_texture(&mut self, device: &wgpu::Device, id: Option<egui::TextureId>, view: &wgpu::TextureView) -> egui::TextureId;
    fn free_native_texture(&mut self, id: egui::TextureId);
    fn restyle(&mut self, tokens: &Tokens, styles: &FamilyStyles, reduced: bool);
    fn pop_out(&self, device: &wgpu::Device, format: wgpu::TextureFormat) -> Box<dyn ChromeHost>;
    fn refont(&mut self, families: &scene_text::Families);
    fn measure_with(&mut self, text: Arc<dyn scene_marks::TextMeasure + Send + Sync>);
    fn context(&self) -> &egui::Context;
    fn chrome_style(&self) -> ChromeStyle;
    fn tokens(&self) -> Tokens;
    fn reduced(&self) -> bool;
    fn header_flag_size(&self) -> egui::Vec2;
    fn card_printed(&self, tip: &widget_core::Tooltip) -> Vec<(String, String)>;
    fn any_popover_open(&self) -> bool;
    fn plate_holds_escape(&self) -> bool;
    fn note_input(&self, events: &[egui::Event]);
    fn keyboard_led(&self) -> bool;
    fn layout_glide(&self, elapsed_seconds: f32) -> Option<f32>;
    fn catalogue_previews(&self) -> &[Preview];
    fn scroll_to(&mut self, points: f32);
    fn scroll_by(&mut self, points: f32);
    fn scroll_by_direct(&mut self, points: f32);
    fn scrolling(&self) -> bool;
    fn chrome_scrolling(&self) -> bool;
    fn scrolled_this_frame(&self) -> bool;
    fn expansion(&self) -> Option<crate::ui_types::Expansion>;
    fn focus_search(&mut self);
    fn dismiss_archive(&mut self);
    fn toggle_sidebar_overlay(&mut self);
    fn find(&self, label: &str) -> Option<egui::Pos2>;
    fn timeline_span(&self) -> Option<playback_clock::Extent>;
    fn cover(&self, label: &str, at: egui::Pos2) -> Option<&'static str>;
    fn find_id(&self, label: &str) -> Option<egui::accesskit::NodeId>;
    fn tree(&self) -> Vec<crate::ui_types::A11y>;
    fn whole_tree(&self) -> Option<egui::accesskit::TreeUpdate>;
    fn causes(&self) -> &[String];
    fn run(&mut self, shown: &Shown<'_>, events: Vec<egui::Event>, size: Pixels, pixels_per_point: f32, zoom: f32, dt: f64, focused: bool) -> Out;
    fn refresh_layout(&mut self, shown: &Shown<'_>, size: Pixels, pixels_per_point: f32, zoom: f32);
    fn moving(&self) -> bool;
    fn run_popout(&mut self, shown: &PopOutShown<'_>, events: Vec<egui::Event>, size: Pixels, scale: (f32, f32), focused: bool) -> Out;
    fn build_frame(&mut self, cx: &widget_core::Ctx<'_>, dt: f64, reduced: bool, s: f32, tier: scene_style::GlassTier) -> Option<BuiltFrame>;
    fn has_menus(&self) -> bool;
    fn build_page(&self, cx: &widget_core::Ctx<'_>, s: f32) -> Option<(scene_marks::Build, Vec<(Arc<str>, scene_marks::ArtSize)>)>;
    fn drawn_bounds(&self) -> Option<scene_marks::Rect>;
    fn stage(&self) -> Option<crate::ui_types::StagePlace>;
    fn campaign_flag(&self) -> Option<widget_data::art::Art>;
    fn build_menus(&self, cx: &widget_core::Ctx<'_>, s: f32) -> (scene_marks::Build, Vec<(Arc<str>, scene_marks::ArtSize)>);
    fn probe_frame(&self, cx: &widget_core::Ctx<'_>, s: f32, tier: scene_style::GlassTier) -> Vec<(FramePlane, scene_marks::Build)>;
    fn probe_menus(&self, cx: &widget_core::Ctx<'_>, s: f32) -> scene_marks::Build;
    fn usage_ask(&self) -> Option<UsageAsk>;
    fn inspect_ask(&self) -> Option<InspectAsk>;
    fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder) -> Vec<wgpu::CommandBuffer>;
    fn render(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView);
}

impl PreparedPass for Box<dyn ChromeHost> {
    fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target_size: [u32; 2],
        layout: &crate::draw_pass::DrawLayout,
    ) -> Vec<wgpu::CommandBuffer> {
        PreparedPass::prepare(&mut **self, device, queue, encoder, target_size, layout)
    }

    fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        target_size: [u32; 2],
        clip: Option<crate::draw_pass::PixelClip>,
    ) {
        PreparedPass::render(&mut **self, device, queue, encoder, target, target_size, clip);
    }

    fn page_dimmed(&self) -> bool {
        PreparedPass::page_dimmed(&**self)
    }

    fn render_base(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        PreparedPass::render_base(&mut **self, encoder, target);
    }
}

pub type NewChromeFn = fn(&wgpu::Device, wgpu::TextureFormat, &Tokens, &FamilyStyles, bool) -> Box<dyn ChromeHost>;

static CHROME_FACTORY: OnceLock<NewChromeFn> = OnceLock::new();

pub fn register_chrome(factory: NewChromeFn) {
    let _ = CHROME_FACTORY.set(factory);
}

pub fn new_chrome(device: &wgpu::Device, format: wgpu::TextureFormat, tokens: &Tokens, styles: &FamilyStyles, reduced: bool) -> Box<dyn ChromeHost> {
    let factory = CHROME_FACTORY.get().expect("chrome host factory was not registered; call app_ui_chrome::install() before constructing Shell");
    factory(device, format, tokens, styles, reduced)
}
