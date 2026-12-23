use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use app_state::details::{Area, DetailId, Details, Fit, Window};
use app_state::settings::CustomDesign;
use scene_marks::{Fades, Key, Rect, Scene, TextMeasure};
use scene_render::{Layer, Placement, Renderer, WidgetId};
use scene_style::{FamilyStyles, Tokens};
pub use viewer_window_host::facts::Open;
pub use viewer_window_host::naval_battle::{DISENGAGE, beside_window, disengages};
use viewer_window_host::facts::{Reading, Subject};
use viewer_window_host::{
    self as games, Art, Asked, Composition, Explicit, GameWindowError, GameWindowRegion, GameWindowScroll, GameWindowScrollControl, HoverState, Modifiers, Panel, Service, Tip, TipPanel, TooltipPosition, View,
};

use super::leaders::contains;
use super::windows::{clip_of, points, seen, topmost};
use super::{Census, Spec};
use crate::io::Reader;
use app_kit::draw_pass::PixelClip;
use content_reader_layers::ResolveOptions;
use playback_frames::Frames;

pub const READING: &str = crate::missing::BUSY;
pub const WINDOW: &str = "Game Window";
pub const NO_FOLDERS: &str = "Choose the game and user folders in Settings: a game window draws with the installed game's art.";
pub const NO_READER: &str = "The campaign reader isn’t ready yet.";
pub const LIST: &str = "List";
pub const UNAVAILABLE: &str = "unavailable";

pub struct Kind {
    pub spec: Spec,
    pub title: &'static str,
    pub subject: Subject<'static>,
}

pub const DESIGNER: &str = native_production::designs_view::DETAIL;
pub const ORGANISATION: &str = native_production::organisations_view::DETAIL;
pub const EVENT: &str = native_politics::feed_view::DETAIL;
pub const DIVISION: &str = native_land::template_view::DETAIL;
pub(crate) const ENDPOINTS: [&str; 4] = [DESIGNER, ORGANISATION, EVENT, DIVISION];

pub fn open_template(details: &Details, subject: &str, hour: i32) -> Option<DetailId> {
    use native_land::template_view::TemplateShown;

    let requested = TemplateShown::of(subject)?.template;
    details.windows().iter().rev()
        .find(|window| window.endpoint == DIVISION && (window.hour == hour || !window.seen)
            && TemplateShown::of(&window.subject).is_some_and(|shown| shown.template == requested))
        .map(|window| window.id)
}

pub const KINDS: &[Kind] = &[
    Kind { spec: spec_of(DESIGNER, (960.0, 720.0)), title: "Equipment Designer", subject: Subject::Equipment },
    Kind { spec: spec_of(ORGANISATION, (960.0, 720.0)), title: "Military Industrial Organisation", subject: Subject::Organisation },
    Kind { spec: spec_of(EVENT, (620.0, 660.0)), title: "Event", subject: Subject::Event },
    Kind { spec: spec_of(DIVISION, (1000.0, 640.0)), title: "Division Designer", subject: Subject::Division },
];

pub(crate) const fn spec_of(endpoint: &'static str, size: (f32, f32)) -> Spec {
    Spec { endpoint, size, fit: Fit::Centred, pauses: false }
}

pub fn kind(endpoint: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| kind.spec.endpoint == endpoint)
}

pub fn spec(endpoint: &str) -> Option<&'static Spec> {
    kind(endpoint).map(|kind| &kind.spec)
}

pub fn title(endpoint: &str) -> Option<&'static str> {
    kind(endpoint).map(|kind| kind.title)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Close,
    Body,
    PreviousDesign,
    NextDesign,
    DesignButton,
    Region(usize),
}

pub fn key(hit: Hit) -> Key {
    match hit {
        Hit::Close => Key::of("game close"),
        Hit::Body => Key::of("game body"),
        Hit::PreviousDesign => Key::of("previous design"),
        Hit::NextDesign => Key::of("next design"),
        Hit::DesignButton => Key::of("design action"),
        Hit::Region(at) => Key::of(("game region", at)),
    }
}

pub fn region_key(region: &GameWindowRegion) -> Key {
    Key::of(("game region", region.path.as_str()))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    Close,
    View(String),
    Scroll(GameWindowScroll),
    Note,
}

pub fn control(region: &GameWindowRegion) -> Option<Control> {
    if region.close {
        return Some(Control::Close);
    }
    if let Some(scroll) = &region.scroll {
        return Some(Control::Scroll(scroll.clone()));
    }
    if let Some(view) = &region.view {
        return Some(Control::View(view.clone()));
    }
    region.tooltip.as_ref().map(|_| Control::Note)
}

pub(crate) fn pressed_view(region: &GameWindowRegion, view: String, modifiers: Modifiers) -> String {
    if modifiers == Modifiers::default() {
        return view;
    }
    region.modified_views.iter().find(|(held, _)| *held == modifiers).map_or(view, |(_, modified)| modified.clone())
}

pub fn actionable(region: &GameWindowRegion) -> bool {
    !region.disabled
        && match control(region) {
            Some(Control::Close | Control::View(_)) => true,
            Some(Control::Scroll(scroll)) => matches!(scroll.control, GameWindowScrollControl::List | GameWindowScrollControl::Step { .. }),
            Some(Control::Note) | None => false,
        }
}

pub fn scrolled(scroll: &GameWindowScroll, by: f32) -> f32 {
    (scroll.position + by).clamp(0.0, scroll.range.max(0.0))
}

pub fn page(scroll: &GameWindowScroll) -> f32 {
    scroll.page.max(1.0) * scroll.step.max(1.0)
}

fn decode_base64(text: &str) -> Vec<u8> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0u32, 0u32);
    for byte in text.bytes() {
        let Some(value) = TABLE.iter().position(|entry| *entry == byte) else { continue };
        held = (held << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    out
}

pub fn covers(region: &GameWindowRegion, at: [f32; 2]) -> bool {
    let inside = |[x, y, w, h]: [f32; 4]| at[0] >= x && at[1] >= y && at[0] < x + w && at[1] < y + h;
    if !inside(region.rect) || region.clip.is_some_and(|clip| !inside(clip)) {
        return false;
    }
    let Some(mask) = &region.alpha_mask else { return true };
    let (x, y) = ((at[0] - region.rect[0]).floor(), (at[1] - region.rect[1]).floor());
    if x < 0.0 || y < 0.0 || x >= mask.width as f32 || y >= mask.height as f32 {
        return false;
    }
    let index = y as usize * mask.width as usize + x as usize;
    decode_base64(&mask.bits_base64).get(index >> 3).is_some_and(|byte| byte >> (index & 7) & 1 == 1)
}

fn wanted_preview(regions: &[GameWindowRegion], pointed: Option<usize>, committing: bool) -> Option<String> {
    if committing {
        return None;
    }
    pointed.and_then(|at| regions.get(at)).and_then(|region| region.preview.clone())
}

fn hovered(regions: &[GameWindowRegion], at: Option<[f32; 2]>) -> Option<usize> {
    at.and_then(|at| region_at(regions, at, false)).filter(|index| regions.get(*index).is_some_and(|region| region.tooltip.is_some() || region.preview.is_some()))
}

pub fn region_at(regions: &[GameWindowRegion], at: [f32; 2], wheel: bool) -> Option<usize> {
    let lists = wheel.then(|| regions.iter().rposition(|region| region.scroll.as_ref().is_some_and(|scroll| scroll.control == GameWindowScrollControl::List) && covers(region, at))).flatten();
    lists.or_else(|| regions.iter().rposition(|region| !region.passthrough && covers(region, at)))
}

#[derive(Default)]
pub(crate) struct TipClock {
    hover: HoverState,
    shown: Option<usize>,
    point: Option<[f32; 2]>,
}

impl TipClock {
    pub fn step(&mut self, hovered: Option<(usize, &str, [f32; 4], [f32; 2])>, now: Instant, timing: [f32; 3]) -> Option<usize> {
        let hit = hovered.map(|(_, text, rect, _)| (text, None, None, rect));
        let point = hovered.map(|(.., point)| point);
        if point.is_some() {
            self.point = point;
        }
        let visible = self.hover.shown(hit, point, now, timing).is_some();
        self.shown = match hovered {
            _ if !visible => None,
            Some((at, ..)) => Some(at),
            None => self.shown,
        };
        self.shown
    }

    pub fn point(&self) -> Option<[f32; 2]> {
        self.point
    }

    pub fn due(&self, now: Instant, timing: [f32; 3]) -> Option<Duration> {
        self.hover.next_change(now, timing)
    }

    pub fn waits(&self) -> bool {
        self.hover.waits()
    }
}

fn replaced<'a>(details: &'a Details, by: &'a Window) -> impl DoubleEndedIterator<Item = &'a Window> {
    details.windows().iter().filter(move |window| window.endpoint == by.endpoint && window.id < by.id)
}

#[derive(Clone)]
pub struct Job {
    pub id: DetailId,
    pub endpoint: &'static str,
    pub asked: Asked,
    pub view: View,
    pub epoch: u64,
    pub cancel: Arc<AtomicBool>,
    pub frames: Option<Arc<Frames>>,
    pub refused: Option<String>,
    pub started_over: u8,
}

pub struct Reply {
    pub id: DetailId,
    pub epoch: u64,
    pub hour: i32,
    pub scale: f32,
    pub result: Result<Arc<Composition>, GameWindowError>,
}

pub enum Step {
    Compose(Box<Job>),
    Move { id: DetailId, dx: f32, dy: f32 },
    Resize { id: DetailId, rect: Area },
}

pub struct Shown {
    pub composition: Arc<Composition>,
    epoch: u64,
    pub hour: i32,
    pub scale: f32,
    panel: Option<Panel>,
    tip_panel: Option<TipPanel>,
    pub tip: Option<(usize, Result<Arc<Tip>, String>)>,
    pub named: bool,
}

struct Asking {
    epoch: u64,
    hour: i32,
    scale: f32,
    cancel: Arc<AtomicBool>,
    naming: bool,
}

struct Thumb {
    region: usize,
    from: f32,
    position: f32,
}

pub struct Held {
    subject: String,
    versions: Option<DesignVersions>,
    original_name: Option<String>,
    target_hour: i32,
    view: View,
    epoch: u64,
    asked: Option<Asking>,
    started_over: u8,
    answered: Option<(u64, i32)>,
    shown: Option<Shown>,
    note: Option<String>,
    refused: Option<String>,
    unnamed: bool,
    whole: bool,
    pictured: bool,
    pub failed: Option<String>,
    pub focus: Option<Hit>,
    pub keys: bool,
    pub hover: Option<usize>,
    pointer: Option<[f32; 2]>,
    clock: TipClock,
    timed: Option<usize>,
    screen: Option<Rect>,
    preview: Option<String>,
    committing: bool,
    thumb: Option<Thumb>,
    widget: Option<WidgetId>,
    front: Option<WidgetId>,
    scene: Scene,
    front_scene: Scene,
    rect: Rect,
    laid: Option<Laid>,
    drawn: Option<u64>,
    frames: Option<Arc<Frames>>,
}

pub enum Press {
    Nothing,
    Close,
    Changed,
    Retarget(String),
    Save(CustomDesign),
    Organisation(super::projects::Link),
}

pub struct DesignVersions {
    recording: String,
    branch: u64,
    source: String,
    copies: Vec<CustomDesign>,
    selected: usize,
}

impl DesignVersions {
    pub fn new(endpoint: &str, subject: &str, recording: &str, branch: u64, designs: &[CustomDesign]) -> Option<Self> {
        let source = match endpoint {
            DIVISION => format!("template:{}", native_land::template_view::TemplateShown::of(subject)?.template),
            DESIGNER => subject.to_owned(),
            _ => return None,
        };
        let mut versions = Self { recording: recording.to_owned(), branch, source, copies: Vec::new(), selected: 0 };
        versions.follow(designs);
        Some(versions)
    }

    pub fn follow(&mut self, designs: &[CustomDesign]) -> Option<bool> {
        let ours = || designs.iter().filter(|design| design.recording == self.recording && design.branch == self.branch && design.source == self.source);
        if ours().eq(&self.copies) {
            return None;
        }
        let shown = self.selected().cloned();
        let copies: Vec<CustomDesign> = ours().cloned().collect();
        let same = |held: &CustomDesign, copy: &CustomDesign| (held.hour, &held.edit) == (copy.hour, &copy.edit);
        let place = self.selected.wrapping_sub(1);
        let kept = |held: &CustomDesign| copies.len() == self.copies.len() && copies.get(place).is_some_and(|copy| same(held, copy));
        let find = |held: &CustomDesign| if kept(held) { Some(place) } else { copies.iter().position(|copy| copy == held).or_else(|| copies.iter().position(|copy| same(held, copy))) };
        self.selected = shown.as_ref().and_then(find).map_or(0, |at| at + 1);
        self.copies = copies;
        Some(self.selected() != shown.as_ref())
    }

    pub fn selected(&self) -> Option<&CustomDesign> {
        self.copies.get(self.selected.checked_sub(1)?)
    }

    pub fn step(&mut self, next: bool) {
        let count = self.copies.len() + 1;
        self.selected = if next { (self.selected + 1) % count } else { (self.selected + count - 1) % count };
    }

    pub fn save(&self, view: &View, hour: i32) -> Option<CustomDesign> {
        view.draft.then(|| CustomDesign {
            recording: self.recording.clone(),
            branch: self.branch,
            source: self.source.clone(),
            hour,
            edit: view.sub_view.clone().unwrap_or_else(|| "{}".to_owned()),
            name: view.design_name.as_deref().map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned),
        })
    }
}

impl Held {
    fn new(subject: String, hour: i32, unlocked_only: bool) -> Self {
        Self {
            subject,
            versions: None,
            original_name: None,
            target_hour: hour,
            view: View { unlocked_only, ..View::default() },
            epoch: 0,
            asked: None,
            started_over: 0,
            answered: None,
            shown: None,
            note: Some(READING.to_owned()),
            refused: None,
            unnamed: false,
            whole: false,
            pictured: false,
            failed: None,
            focus: None,
            keys: false,
            hover: None,
            pointer: None,
            clock: TipClock::default(),
            timed: None,
            screen: None,
            preview: None,
            committing: false,
            thumb: None,
            widget: None,
            front: None,
            scene: Scene::new(),
            front_scene: Scene::new(),
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            laid: None,
            drawn: None,
            frames: None,
        }
    }

    pub fn frames(&self) -> Option<&Arc<Frames>> {
        self.frames.as_ref()
    }

    pub fn hour(&self) -> i32 {
        self.shown_hour().unwrap_or(self.target_hour)
    }

    pub fn shown_hour(&self) -> Option<i32> {
        self.shown.as_ref().and_then(|shown| shown.composition.read_hour).or_else(|| self.answered.map(|(_, hour)| hour))
    }

    pub fn picture(&self) -> Option<&Shown> {
        self.shown.as_ref().filter(|_| self.pictured)
    }

    pub fn composition(&self) -> Option<&Arc<Composition>> {
        self.picture().map(|shown| &shown.composition)
    }

    pub fn regions(&self) -> &[GameWindowRegion] {
        self.picture().map_or(&[][..], |shown| shown.composition.regions.as_slice())
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    pub fn design_version(&self) -> Option<(usize, usize)> {
        let versions = self.versions.as_ref()?;
        Some((versions.selected, versions.copies.len()))
    }

    pub fn back(&mut self) -> bool {
        let Some(view) = self.composition().and_then(|c| c.back_view.clone()) else { return false };
        self.show_view(&view)
    }

    pub fn needs_design_button(&self) -> bool {
        self.versions.is_some() && self.composition().is_some_and(|c| c.needs_design_button)
    }

    fn select_design(&mut self, next: bool) {
        if self.view.draft {
            return;
        }
        let Some(versions) = self.versions.as_mut() else { return };
        versions.step(next);
        self.restore_design();
    }

    fn restore_design(&mut self) {
        let selected = self.versions.as_ref().and_then(DesignVersions::selected);
        self.view.sub_view = selected.map(|copy| copy.edit.clone());
        self.view.saved_edit.clone_from(&self.view.sub_view);
        self.view.design_name = selected.and_then(|copy| copy.name.clone());
        self.view.name_caret = None;
        self.original_name = None;
        self.view.draft = false;
        self.view.scroll.clear();
        self.preview = None;
        self.committing = true;
        self.changed();
    }

    fn design_action(&mut self, action: &str) -> Press {
        use games::facts::{DUPLICATE_DESIGN, RESET_DESIGN, SAVE_DESIGN};
        let Some(versions) = &self.versions else { return Press::Nothing };
        if self.committing || self.shown.as_ref().is_none_or(|shown| shown.epoch != self.epoch || shown.hour != self.target_hour) {
            return Press::Nothing;
        }
        match action {
            DUPLICATE_DESIGN if !self.view.draft => {
                self.view.draft = true;
                self.preview = None;
                self.changed();
                Press::Changed
            }
            SAVE_DESIGN => versions.save(&self.view, self.hour()).map_or(Press::Nothing, Press::Save),
            RESET_DESIGN => {
                self.restore_design();
                Press::Changed
            }
            _ => Press::Nothing,
        }
    }

    fn finish_name(&mut self, cancel: bool) {
        if self.view.name_caret.take().is_none() {
            return;
        }
        if cancel || self.view.design_name.as_deref().is_none_or(|name| name.trim().is_empty()) {
            self.view.design_name = self.original_name.take();
        }
        self.original_name = None;
        self.changed();
    }

    pub fn name_input(&mut self, event: &egui::Event) -> bool {
        use egui::{Event, Key};
        let Some(caret) = self.view.name_caret else { return false };
        let Some(text) = self.view.design_name.as_mut() else { return false };
        let mut chars: Vec<_> = text.chars().collect();
        let mut at = caret.min(chars.len());
        match event {
            Event::Text(value) | Event::Paste(value) => {
                let before = chars.len();
                chars.splice(at..at, value.chars().filter(|ch| !ch.is_control()));
                at += chars.len() - before;
            }
            Event::Key { key, pressed: true, modifiers, .. } => match key {
                Key::Enter | Key::Escape | Key::Tab => {
                    self.finish_name(*key == Key::Escape);
                    return true;
                }
                Key::Home => at = 0,
                Key::End => at = chars.len(),
                Key::ArrowLeft => at = at.saturating_sub(1),
                Key::ArrowRight => at = (at + 1).min(chars.len()),
                Key::Backspace if at > 0 => {
                    let from = if modifiers.command || modifiers.ctrl { 0 } else { at - 1 };
                    chars.drain(from..at);
                    at = from;
                }
                Key::Delete if at < chars.len() => {
                    chars.remove(at);
                }
                _ => return true,
            },
            _ => return false,
        }
        *text = chars.into_iter().collect();
        self.view.name_caret = Some(at);
        self.changed();
        true
    }

    pub fn note(&self) -> Option<&str> {
        let fitting = (self.shown.is_some() && !self.pictured).then_some(READING);
        self.failed.as_deref().or(self.note.as_deref()).or(fitting)
    }

    pub fn named(&self) -> bool {
        self.shown.as_ref().is_some_and(|shown| shown.named) && self.failed.is_none()
    }

    pub fn refusal(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    pub fn unnamed(&self) -> Option<&str> {
        if self.failed.is_some() {
            return self.failed.as_deref();
        }
        self.shown.is_none().then_some(self.refused.as_deref()).flatten()
    }

    fn changed(&mut self) {
        self.epoch += 1;
        self.drawn = None;
    }

    fn restart(&mut self) {
        if let Some(asking) = self.asked.take() {
            asking.cancel.store(true, Ordering::SeqCst);
            self.started_over = self.started_over.saturating_add(1);
        }
        self.answered = None;
        self.refused = None;
        self.unnamed = false;
        self.frames = None;
        self.changed();
    }

    pub fn own_close(&self) -> bool {
        self.picture().is_none() || self.failed.is_some()
    }

    pub fn drags(&self, hit: Hit) -> bool {
        match hit {
            Hit::Body => true,
            Hit::Region(at) => self.regions().get(at).is_some_and(|region| match control(region) {
                None | Some(Control::Note) => true,
                Some(Control::Scroll(_)) => false,
                Some(Control::Close | Control::View(_)) => region.disabled,
            }),
            Hit::Close | Hit::PreviousDesign | Hit::NextDesign | Hit::DesignButton => false,
        }
    }

    pub fn scroll_to(&mut self, list: &str, position: f32) -> bool {
        let before = self.view.scroll.get(list).copied().unwrap_or(0.0);
        if (before - position).abs() < f32::EPSILON {
            return false;
        }
        self.view.scroll.insert(list.to_owned(), position);
        self.changed();
        true
    }

    pub fn scroll_by(&mut self, region: usize, steps: f32) -> bool {
        let Some(scroll) = self.regions().get(region).and_then(|region| region.scroll.clone()) else { return false };
        self.scroll_to(&scroll.list, scrolled(&scroll, steps * scroll.step.max(1.0)))
    }

    pub(crate) fn page_by(&mut self, region: usize, pages: f32) -> bool {
        let Some(scroll) = self.regions().get(region).and_then(|region| region.scroll.clone()) else { return false };
        self.scroll_to(&scroll.list, scrolled(&scroll, pages * page(&scroll)))
    }

    pub(crate) fn scroll_end(&mut self, region: usize, end: bool) -> bool {
        let Some(scroll) = self.regions().get(region).and_then(|region| region.scroll.clone()) else { return false };
        self.scroll_to(&scroll.list, if end { scroll.range.max(0.0) } else { 0.0 })
    }

    pub(crate) fn show_view(&mut self, view: &str) -> bool {
        if self.view.sub_view.as_deref() == Some(view) {
            return false;
        }
        self.view.sub_view = Some(view.to_owned());
        self.preview = None;
        self.committing = true;
        self.changed();
        true
    }

    fn asked_view(&self) -> Option<String> {
        self.preview.clone().or_else(|| self.view.sub_view.clone())
    }

    fn follow_preview(&mut self) {
        let focused = match self.focus {
            Some(Hit::Region(at)) if self.keys => Some(at),
            _ => None,
        };
        let wanted = wanted_preview(self.regions(), self.hover.or(focused), self.committing);
        if wanted != self.preview {
            self.preview = wanted;
            self.changed();
        }
    }

    pub fn press(&mut self, hit: Hit, at: Option<[f32; 2]>, modifiers: Modifiers) -> Press {
        let result = self.activate(hit, at, modifiers);
        if self.view.name_caret.is_some()
            && !matches!(hit, Hit::Region(at) if self.regions().get(at).and_then(|region| region.view.as_deref()) == Some(games::facts::RENAME_DESIGN)) {
            self.finish_name(false);
        }
        result
    }

    fn activate(&mut self, hit: Hit, at: Option<[f32; 2]>, modifiers: Modifiers) -> Press {
        match hit {
            Hit::Close => Press::Close,
            Hit::DesignButton => {
                if !self.needs_design_button() {
                    return Press::Nothing;
                }
                self.design_action(if self.view.draft { games::facts::RESET_DESIGN } else { games::facts::DUPLICATE_DESIGN })
            }
            Hit::PreviousDesign | Hit::NextDesign => {
                self.select_design(hit == Hit::NextDesign);
                Press::Changed
            }
            Hit::Region(index) => {
                let Some(region) = self.regions().get(index).cloned() else { return Press::Nothing };
                if region.disabled {
                    return Press::Nothing;
                }
                match control(&region) {
                    Some(Control::Close) => Press::Close,
                    Some(Control::View(view)) => {
                        let view = pressed_view(&region, view, modifiers);
                        if let Some(id) = view.strip_prefix(games::facts::OPEN_ORGANISATION).and_then(|id| id.parse::<u64>().ok()) {
                            return Press::Organisation(super::projects::Link {
                                endpoint: ORGANISATION,
                                subject: format!("{}{id}", native_production::organisations_view::SUBJECT),
                                title: title(ORGANISATION).unwrap_or("MIO").to_owned(),
                                hour: self.hour(),
                            });
                        }
                        if view == games::facts::RENAME_DESIGN {
                            if self.view.draft && self.view.name_caret.is_none() {
                                self.original_name.clone_from(&self.view.design_name);
                                let name = self.view.design_name.get_or_insert_with(|| region.label.unwrap_or_default());
                                self.view.name_caret = Some(name.chars().count());
                                self.changed();
                                return Press::Changed;
                            }
                            return Press::Nothing;
                        }
                        if let Some(id) = view.strip_prefix(games::facts::OPEN_TEMPLATE).and_then(|id| id.parse().ok()) {
                            if self.view.draft || self.committing {
                                return Press::Nothing;
                            }
                            let template = native_land::template_view::TemplateShown { template: id, hour: self.hour(), stats: Vec::new() };
                            return Press::Retarget(template.subject());
                        }
                        if matches!(view.as_str(), games::facts::DUPLICATE_DESIGN | games::facts::SAVE_DESIGN | games::facts::RESET_DESIGN) {
                            return self.design_action(&view);
                        }
                        if self.show_view(&view) { Press::Changed } else { Press::Nothing }
                    }
                    Some(Control::Scroll(scroll)) => {
                        let moved = match scroll.control {
                            GameWindowScrollControl::Step { direction } => self.scroll_to(&scroll.list, scrolled(&scroll, direction as f32 * scroll.step.max(1.0))),
                            GameWindowScrollControl::Track => {
                                let toward = at.zip(self.thumb_of(&scroll)).map_or(1.0, |(at, thumb)| {
                                    let axis = usize::from(scroll.vertical);
                                    if at[axis] < thumb.rect[axis] { -1.0 } else { 1.0 }
                                });
                                self.scroll_to(&scroll.list, scrolled(&scroll, toward * page(&scroll)))
                            }
                            GameWindowScrollControl::Thumb { .. } => {
                                if let Some(at) = at {
                                    let axis = usize::from(scroll.vertical);
                                    self.thumb = Some(Thumb { region: index, from: at[axis], position: scroll.position });
                                }
                                false
                            }
                            GameWindowScrollControl::List => false,
                        };
                        if moved { Press::Changed } else { Press::Nothing }
                    }
                    Some(Control::Note) | None => Press::Nothing,
                }
            }
            Hit::Body => Press::Nothing,
        }
    }

    fn thumb_of(&self, scroll: &GameWindowScroll) -> Option<&GameWindowRegion> {
        self.regions().iter().find(|region| region.scroll.as_ref().is_some_and(|other| other.list == scroll.list && matches!(other.control, GameWindowScrollControl::Thumb { .. })))
    }

    pub fn drag_thumb(&mut self, at: [f32; 2]) -> bool {
        let Some(thumb) = &self.thumb else { return false };
        let (index, from, start) = (thumb.region, thumb.from, thumb.position);
        let Some(scroll) = self.regions().get(index).and_then(|region| region.scroll.clone()) else { return false };
        let GameWindowScrollControl::Thumb { travel, thumb } = scroll.control else { return false };
        let axis = usize::from(scroll.vertical);
        let room = (travel - thumb).max(1) as f32;
        let position = (start + (at[axis] - from) * scroll.range.max(0.0) / room).clamp(0.0, scroll.range.max(0.0));
        self.scroll_to(&scroll.list, position)
    }

    pub fn release(&mut self) {
        self.thumb = None;
    }

    pub fn wheel(&mut self, at: [f32; 2], notches: f32) -> bool {
        let Some(index) = region_at(self.regions(), at, true) else { return false };
        let is_list = self.regions().get(index).and_then(|region| region.scroll.as_ref()).is_some_and(|scroll| scroll.control == GameWindowScrollControl::List);
        is_list && self.scroll_by(index, -notches.signum())
    }

    pub fn hover_at(&mut self, at: Option<[f32; 2]>) -> bool {
        self.pointer = at;
        let next = hovered(self.regions(), at);
        let changed = next != self.hover;
        self.hover = next;
        self.follow_preview();
        changed
    }

    fn timing(&self) -> [f32; 3] {
        self.shown.as_ref().and_then(|shown| shown.composition.tooltip_defines.as_ref().ok()).map_or([0.0; 3], |defines| defines.timing)
    }

    pub(crate) fn step_tip(&mut self, now: Instant) {
        let timing = self.timing();
        let hovered = self.hover.and_then(|at| {
            let region = self.regions().get(at)?;
            Some((at, tooltip_line(region)?, region.rect))
        });
        let pointed = hovered.as_ref().zip(self.pointer).map(|((at, line, rect), point)| (*at, line.as_str(), *rect, point));
        self.timed = self.clock.step(pointed, now, timing);
    }

    pub(crate) fn tip_due(&self, now: Instant) -> Option<Duration> {
        self.shown.as_ref()?;
        self.clock.due(now, self.timing())
    }

    fn tip_region(&self) -> Option<usize> {
        let pointing = self.hover.and_then(|at| self.regions().get(at)).is_some_and(|region| tooltip_line(region).is_some());
        if pointing || self.timed.is_some() {
            return self.timed;
        }
        match self.focus {
            Some(Hit::Region(at)) if self.keys => Some(at),
            _ => None,
        }
    }

    fn screen_in_window(&self, own: [u32; 2]) -> ([f32; 2], [f32; 2]) {
        match (self.screen, self.origin()) {
            (Some(screen), Some(([x, y], scale))) => {
                let at = [self.rect.x0.round() + x as f32, self.rect.y0.round() + y as f32];
                ([(screen.x0 - at[0]) / scale, (screen.y0 - at[1]) / scale], [screen.width() / scale, screen.height() / scale])
            }
            _ => ([0.0; 2], own.map(|side| side as f32)),
        }
    }

    fn bake_tip(&mut self) {
        let at = self.tip_region();
        let Some(shown) = self.shown.as_mut() else { return };
        if shown.tip.as_ref().map(|(held, _)| *held) == at {
            return;
        }
        shown.tip = at.and_then(|at| {
            let line = shown.composition.regions.get(at).and_then(tooltip_line)?;
            Some((at, shown.composition.tooltip.as_ref().map_err(Clone::clone).and_then(|art| art.bake(&line)).map(Arc::new)))
        });
        if let Some(panel) = shown.tip_panel.as_mut() {
            panel.failed = None;
        }
    }

    pub fn tip(&self) -> Option<(usize, &Arc<Tip>, [f32; 2])> {
        let shown = self.picture()?;
        let (at, Ok(tip)) = shown.tip.as_ref()? else { return None };
        if shown.tip_panel.as_ref().is_some_and(|panel| panel.failed.is_some()) {
            return None;
        }
        let region = shown.composition.regions.get(*at)?;
        let pointer = (self.timed == Some(*at)).then(|| self.clock.point()).flatten();
        let margins = shown.composition.tooltip_defines.as_ref().map_or([0; 4], |defines| defines.offsets);
        let ([sx, sy], screen) = self.screen_in_window(shown.composition.logical_size);
        let [x, y, _, h] = region.rect;
        let position = match pointer {
            Some([px, py]) => TooltipPosition { point: [px - sx, py - sy], anchor: None },
            None => TooltipPosition { point: [x - sx, y - sy], anchor: Some(Explicit::At { at: [x - sx, y + h - sy], below: true }) },
        };
        let [px, py] = tip.placed(position, screen, margins);
        Some((*at, tip, [px + sx, py + sy]))
    }

    pub fn tip_refused(&self) -> Option<(usize, String)> {
        let shown = self.shown.as_ref()?;
        let (at, tip) = shown.tip.as_ref()?;
        match tip {
            Err(why) => Some((*at, why.clone())),
            Ok(_) => shown.tip_panel.as_ref().and_then(|panel| panel.failed.clone()).map(|why| (*at, why)),
        }
    }

    pub fn key(&mut self, key: egui::Key) -> bool {
        self.keys = true;
        use egui::Key;
        let Some(Hit::Region(index)) = self.focus else { return false };
        let list = self.regions().get(index).and_then(|region| region.scroll.as_ref()).is_some_and(|scroll| scroll.control == GameWindowScrollControl::List);
        if !list {
            return false;
        }
        match key {
            Key::ArrowUp | Key::ArrowLeft => self.scroll_by(index, -1.0),
            Key::ArrowDown | Key::ArrowRight => self.scroll_by(index, 1.0),
            Key::PageUp => self.page_by(index, -1.0),
            Key::PageDown => self.page_by(index, 1.0),
            Key::Home => self.scroll_end(index, false),
            Key::End => self.scroll_end(index, true),
            _ => false,
        }
    }

    pub(crate) fn focus_order(&self) -> Vec<Hit> {
        let own = self.own_close();
        let mut order = if own { vec![Hit::Close] } else { Vec::new() };
        if !self.view.draft && self.design_version().is_some_and(|(_, copies)| copies > 0) {
            order.extend([Hit::PreviousDesign, Hit::NextDesign]);
        }
        if self.needs_design_button() {
            order.push(Hit::DesignButton);
        }
        order.extend(self.regions().iter().enumerate().filter(|(_, region)| actionable(region) && !(own && region.close)).map(|(at, _)| Hit::Region(at)));
        order
    }

    pub fn ring(&self, hit: Hit) -> bool {
        self.keys && self.focus == Some(hit)
    }

    pub fn focus_next(&mut self, back: bool) -> bool {
        self.keys = true;
        let order = self.focus_order();
        let at = self.focus.and_then(|focus| order.iter().position(|hit| *hit == focus));
        let next = match (at, back) {
            (None, false) => Some(0),
            (None, true) => order.len().checked_sub(1),
            (Some(at), false) => (at + 1 < order.len()).then_some(at + 1),
            (Some(at), true) => at.checked_sub(1),
        };
        self.focus = next.and_then(|at| order.get(at).copied());
        self.drawn = None;
        self.follow_preview();
        self.focus.is_some()
    }

    fn wanted(&self, scale: f32) -> Option<(u64, i32, f32, Option<String>)> {
        if self.asked.is_some() {
            return None;
        }
        let now = (self.epoch, self.target_hour);
        let drawn = self.shown.as_ref().is_some_and(|shown| (shown.epoch, shown.hour) == now && (shown.scale - scale).abs() < f32::EPSILON);
        if drawn {
            return None;
        }
        if self.answered == Some(now) && self.shown.as_ref().is_none_or(|shown| shown.named) {
            return self.refused.clone().filter(|_| !self.unnamed).map(|why| (self.epoch, self.target_hour, scale, Some(why)));
        }
        Some((self.epoch, self.target_hour, scale, None))
    }

    fn body(&self) -> Option<Rect> {
        self.laid.as_ref().map(|laid| laid.body)
    }

    fn origin(&self) -> Option<([i32; 2], f32)> {
        let shown = self.picture()?;
        let [x, y] = panel_origin(self.body()?, shown.composition.logical_size, shown.scale);
        Some(([x as i32, y as i32], shown.scale))
    }

    pub fn at_point(&self, px: [f32; 2]) -> Option<[f32; 2]> {
        self.local([px[0] - self.rect.x0, px[1] - self.rect.y0])
    }

    pub fn thumb_at(&self, hit: Hit) -> bool {
        match hit {
            Hit::Region(at) => self.regions().get(at).and_then(|region| region.scroll.as_ref()).is_some_and(|scroll| matches!(scroll.control, GameWindowScrollControl::Thumb { .. })),
            _ => false,
        }
    }

    pub fn local(&self, px: [f32; 2]) -> Option<[f32; 2]> {
        let ([x, y], scale) = self.origin()?;
        Some([(px[0] - x as f32) / scale, (px[1] - y as f32) / scale])
    }
}

impl Held {
    fn show(&mut self, composition: Arc<Composition>, epoch: u64, hour: i32, scale: f32, named: bool) {
        let (panel, tip_panel) = self.shown.take().map_or((None, None), |shown| (shown.panel, shown.tip_panel));
        self.hover = hovered(&composition.regions, self.pointer);
        self.timed = self.hover.filter(|_| self.timed.is_some());
        self.shown = Some(Shown { composition, epoch, hour, scale, panel, tip_panel, tip: None, named });
        self.follow_preview();
    }
}

pub fn panel_origin(body: Rect, logical: [u32; 2], scale: f32) -> [f32; 2] {
    let width = logical[0] as f32 * scale;
    [(body.x0 + ((body.width() - width) / 2.0).max(0.0)).round(), body.y0.round()]
}

pub(crate) fn snug(logical: [u32; 2], rect: Area, viewport: Option<Area>) -> Option<Area> {
    let [w, h] = logical.map(|side| side.max(1) as f32);
    let shrink = viewport.map_or(1.0, |view| (view.w / w).min(view.h / h)).min(1.0);
    let (w, h) = ((w * shrink).floor().max(1.0), (h * shrink).floor().max(1.0));
    ((rect.w - w).abs() >= 1.0 || (rect.h - h).abs() >= 1.0).then(|| Area { x: (rect.x + (rect.w - w) / 2.0).round(), y: (rect.y + (rect.h - h) / 2.0).round(), w, h })
}

pub(crate) fn fit(logical: [u32; 2], rect: Area, ppp: f32) -> f32 {
    let [w, h] = logical.map(|side| side.max(1) as f32);
    ppp * (rect.w / w).min(rect.h / h).min(1.0)
}

pub struct Laid {
    pub hits: Vec<(Rect, Hit)>,
    pub nodes: Vec<crate::access::Node>,
    pub controls: Vec<crate::access::Control>,
    pub body: Rect,
}

pub struct Games {
    pub pressed: Option<(DetailId, Hit)>,
    kinds: &'static [Kind],
    held: BTreeMap<DetailId, Held>,
    viewport: Option<Rect>,
    service: Option<Arc<Service>>,
    scopes: Vec<Arc<Scope>>,
    scopes_made: u64,
    let_go: bool,
    shown: Option<Arc<Scope>>,
    unlocked_only: bool,
}

impl Default for Games {
    fn default() -> Self {
        Self::with_kinds(KINDS)
    }
}

pub struct Pane<'a> {
    pub id: DetailId,
    pub widget: WidgetId,
    pub clip: PixelClip,
    pub body: Option<(Pass<'a>, PixelClip)>,
    pub front: Option<(WidgetId, PixelClip)>,
    pub top: Option<(TipPass<'a>, PixelClip)>,
}

impl Games {
    pub fn with_kinds(kinds: &'static [Kind]) -> Self {
        Self { pressed: None, kinds, held: BTreeMap::new(), viewport: None, service: None, scopes: Vec::new(), scopes_made: 0, let_go: false, shown: None, unlocked_only: true }
    }

    pub fn kind(&self, endpoint: &str) -> Option<&'static Kind> {
        self.kinds.iter().find(|kind| kind.spec.endpoint == endpoint)
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    pub fn limit_designers(&mut self, unlocked_only: bool) {
        if self.unlocked_only == unlocked_only {
            return;
        }
        self.unlocked_only = unlocked_only;
        for held in self.held.values_mut() {
            held.view.unlocked_only = unlocked_only;
            held.changed();
        }
    }

    pub fn scope(&self) -> Option<&Arc<Scope>> {
        self.shown.as_ref()
    }

    pub fn keeps_any(&self) -> bool {
        !self.scopes.is_empty()
    }

    pub fn service(&self) -> Option<&Arc<Service>> {
        self.service.as_ref()
    }

    pub fn keep<'a>(&mut self, open: impl Iterator<Item = &'a Arc<Reader>> + Clone, folders: Option<(&Path, &Path)>) {
        let (service, shown) = (self.service.as_deref(), self.shown.as_ref());
        self.scopes.retain(|scope| {
            let Campaign { reader, content, resolve, .. } = &scope.of;
            let current = !scope.retired()
                && open.clone().any(|open| Arc::as_ptr(open) == reader.as_ptr() && open.content_generation() == *content)
                && folders == Some((resolve.game_dir.as_path(), resolve.user_dir.as_path()))
                && (shown.is_some_and(|shown| Arc::ptr_eq(shown, scope)) || scope.is_empty() || service.is_some_and(|service| service.holds(&scope.source)));
            if !current {
                scope.retired.store(true, Ordering::SeqCst);
                if let Some(service) = service {
                    service.forget(&scope.source);
                }
            }
            current
        });
        if self.shown.as_ref().is_some_and(|scope| scope.retired()) {
            self.point_at(None);
        }
    }

    pub fn show(&mut self, campaign: Option<Campaign>, service: impl FnOnce() -> Service) {
        let next = campaign.map(|of| {
            self.service.get_or_insert_with(|| Arc::new(service()));
            match self.scopes.iter().find(|scope| scope.of.reader.ptr_eq(&of.reader) && scope.of.content == of.content) {
                Some(scope) => Arc::clone(scope),
                None => {
                    self.scopes_made += 1;
                    let scope = Arc::new(Scope { of, source: self.scopes_made.to_string(), art: Mutex::default(), retired: AtomicBool::new(false) });
                    self.scopes.push(Arc::clone(&scope));
                    scope
                }
            }
        });
        if next.as_ref().map(Arc::as_ptr) != self.shown.as_ref().map(Arc::as_ptr) {
            self.point_at(next);
        }
    }

    fn point_at(&mut self, next: Option<Arc<Scope>>) {
        self.shown = next;
        for held in self.held.values_mut() {
            held.restart();
        }
    }

    pub fn has(&self, id: DetailId) -> bool {
        self.held.contains_key(&id)
    }

    pub fn ready(&self, window: &Window) -> bool {
        self.held.get(&window.id).is_some_and(|held| held.widget.is_some())
    }

    pub fn replaced(&self, details: &Details, by: DetailId) -> Vec<DetailId> {
        details.window(by).filter(|window| self.kind(&window.endpoint).is_some()).map(|window| replaced(details, window).map(|old| old.id).collect()).unwrap_or_default()
    }

    pub fn get(&self, id: DetailId) -> Option<&Held> {
        self.held.get(&id)
    }

    pub fn get_mut(&mut self, id: DetailId) -> Option<&mut Held> {
        self.held.get_mut(&id)
    }

    pub fn take_let_go(&mut self) -> Option<Arc<Service>> {
        std::mem::take(&mut self.let_go).then(|| self.service.clone()).flatten()
    }

    pub fn close_gone(&mut self, details: &Details, renderer: &mut Renderer) {
        let gone: Vec<DetailId> = self.held.keys().filter(|id| !details.windows().iter().any(|window| window.id == **id)).copied().collect();
        for id in &gone {
            if let Some(held) = self.held.remove(id) {
                if let Some(asking) = &held.asked {
                    asking.cancel.store(true, Ordering::SeqCst);
                }
                for widget in [held.widget, held.front].into_iter().flatten() {
                    let _ = renderer.remove_widget(widget);
                }
            }
        }
        self.let_go |= !gone.is_empty();
        if !gone.is_empty()
            && self.held.is_empty()
            && let Some(scope) = self.shown.as_ref().filter(|scope| !scope.is_whole())
        {
            scope.retired.store(true, Ordering::SeqCst);
        }
    }

    pub fn follow(&mut self, details: &Details, ppp: f32, shown: Option<(&str, &str, u64)>, frames: Option<&dyn Fn() -> Arc<Frames>>, designs: &[CustomDesign]) -> Vec<Step> {
        let mut steps = Vec::new();
        let open: Vec<&Window> = details.windows().iter().filter(|window| self.kind(&window.endpoint).is_some()).collect();
        let Some((recording, revision, branch)) = shown else { return steps };
        for window in open {
            let Some(kind) = self.kind(&window.endpoint) else { continue };
            let unlocked_only = self.unlocked_only;
            let held = self.held.entry(window.id).or_insert_with(|| Held::new(window.subject.clone(), window.hour, unlocked_only));
            if held.subject != window.subject || held.versions.as_ref().is_some_and(|v| v.branch != branch || v.recording != recording) {
                held.subject.clone_from(&window.subject);
                held.frames = None;
                held.versions = None;
                held.restore_design();
            }
            if held.versions.is_none() && matches!(window.endpoint.as_str(), DIVISION | DESIGNER) {
                held.versions = DesignVersions::new(&window.endpoint, &held.subject, recording, branch, designs);
            }
            if !held.view.draft
                && let Some(other) = held.versions.as_mut().and_then(|versions| versions.follow(designs))
            {
                held.drawn = None;
                if other {
                    held.restore_design();
                }
            }
            let target = held.versions.as_ref().and_then(DesignVersions::selected).map_or(window.hour, |copy| copy.hour);
            if window.endpoint != EVENT && !held.view.draft && held.target_hour != target {
                held.target_hour = target;
                held.drawn = None;
            }
            if window.endpoint != EVENT && held.frames.is_none()
                && let Some(made) = frames
            {
                held.frames = Some(made());
            }
            let logical = held.shown.as_ref().map(|shown| shown.composition.logical_size);
            let old = replaced(details, window).next_back().filter(|_| !window.seen);
            let place = old.map_or(window.rect, |old| old.rect);
            let rect = logical.and_then(|logical| snug(logical, place, details.viewport())).unwrap_or(place);
            if rect != window.rect {
                steps.push(Step::Resize { id: window.id, rect });
                if old.is_some_and(|old| (rect.w, rect.h) == (old.rect.w, old.rect.h)) {
                    let fitted = details.fits(rect);
                    steps.push(Step::Move { id: window.id, dx: rect.x - fitted.x, dy: rect.y - fitted.y });
                }
            }
            let scale = logical.map_or(ppp, |logical| fit(logical, rect, ppp));
            let wanted = held.wanted(scale);
            held.pictured |= held.shown.as_ref().is_some_and(|shown| (shown.scale - scale).abs() < f32::EPSILON);
            let naming = wanted.as_ref().is_some_and(|(.., refused)| refused.is_some()) || held.asked.as_ref().is_some_and(|asked| asked.naming);
            held.whole = held.pictured || held.failed.is_some() || held.shown.is_none() && held.refused.is_some() && !naming;
            let Some((epoch, hour, scale, refused)) = wanted else { continue };
            let cancel = Arc::new(AtomicBool::new(false));
            held.asked = Some(Asking { epoch, hour, scale, cancel: Arc::clone(&cancel), naming: refused.is_some() });
            steps.push(Step::Compose(Box::new(Job {
                id: window.id,
                endpoint: kind.spec.endpoint,
                asked: Asked {
                    kind: kind.spec.endpoint.to_owned(),
                    subject: held.subject.clone(),
                    source_id: self.shown.as_ref().map_or_else(String::new, |scope| scope.source.clone()),
                    revision: revision.to_owned(),
                    branch,
                    hour,
                },
                view: View { scale, sub_view: held.asked_view(), ..held.view.clone() },
                epoch,
                cancel,
                frames: held.frames.clone(),
                refused,
                started_over: held.started_over,
            })));
        }
        steps
    }

    pub fn design_saved(&mut self, id: DetailId, copy: &CustomDesign) {
        for (window, held) in &mut self.held {
            let Some(versions) = &mut held.versions else { continue };
            if versions.recording != copy.recording || versions.branch != copy.branch || versions.source != copy.source {
                continue;
            }
            versions.copies.push(copy.clone());
            if *window == id {
                versions.selected = versions.copies.len();
                held.restore_design();
            }
            held.drawn = None;
        }
    }

    pub fn composed(&mut self, reply: Reply) -> bool {
        self.let_go = true;
        let Some(held) = self.held.get_mut(&reply.id) else { return false };
        let Some(asking) = &held.asked else { return false };
        if (asking.epoch, asking.hour) != (reply.epoch, reply.hour) || (asking.scale - reply.scale).abs() >= f32::EPSILON {
            return false;
        }
        let (cancelled, naming) = (asking.cancel.load(Ordering::SeqCst), asking.naming);
        held.asked = None;
        if cancelled || reply.epoch != held.epoch || matches!(reply.result, Err(GameWindowError::Cancelled)) {
            held.started_over = held.started_over.saturating_add(u8::from(!cancelled));
            return true;
        }
        held.started_over = 0;
        held.committing = false;
        held.drawn = None;
        held.failed = None;
        if naming {
            match reply.result {
                Ok(composition) => held.show(composition, reply.epoch, reply.hour, reply.scale, true),
                Err(_) => {
                    held.shown = None;
                    held.unnamed = true;
                }
            }
            return true;
        }
        held.answered = Some((reply.epoch, reply.hour));
        held.refused = None;
        held.unnamed = false;
        match reply.result {
            Ok(composition) => {
                let before = held.shown.as_ref().map_or(&[][..], |shown| shown.composition.warnings.as_slice());
                crate::missing::log_changed("game window", before, &composition.warnings);
                for (data, why) in &composition.withheld {
                    crate::missing::met(data, why, composition.read_hour.or(Some(reply.hour)));
                }
                held.note = None;
                held.show(composition, reply.epoch, reply.hour, reply.scale, false);
            }
            Err(GameWindowError::Waiting(_)) => {
                held.shown = None;
                held.note = Some(crate::missing::BUSY.to_owned());
            }
            Err(GameWindowError::Refused(why)) => {
                crate::missing::met("Game Window", &why, Some(reply.hour));
                held.shown = None;
                held.note = Some(crate::missing::BLANK_VALUE.to_owned());
                held.refused = Some(why);
            }
            Err(why) => {
                held.shown = None;
                held.note = Some(why.to_string());
                held.refused = Some(why.to_string());
            }
        }
        true
    }

    pub fn panels(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) {
        for held in self.held.values_mut() {
            let Some(shown) = held.shown.as_mut() else { continue };
            let made = match shown.panel.as_mut() {
                Some(panel) if Arc::ptr_eq(panel.composition(), &shown.composition) => Ok(()),
                Some(panel) => {
                    self.let_go = true;
                    panel.replace(device, queue, Arc::clone(&shown.composition))
                }
                None => Panel::new(device, queue, format, Arc::clone(&shown.composition)).map(|panel| {
                    shown.panel = Some(panel);
                }),
            };
            if let Err(why) = made {
                held.failed = Some(why.to_string());
                shown.panel = None;
            }
            let tipped = match shown.tip_panel.as_mut() {
                Some(panel) if Arc::ptr_eq(panel.composition(), &shown.composition) => Ok(()),
                Some(panel) => panel.replace(device, queue, Arc::clone(&shown.composition)),
                None if shown.composition.tooltip.is_ok() => TipPanel::new(device, queue, format, Arc::clone(&shown.composition)).map(|panel| {
                    shown.tip_panel = Some(panel);
                }),
                None => Ok(()),
            };
            if let Err(why) = tipped {
                shown.tip_panel = None;
                if let Some((_, tip)) = shown.tip.as_mut() {
                    *tip = Err(why.to_string());
                }
            }
        }
    }

    pub fn waiting(&self) -> bool {
        self.held.values().any(|held| held.asked.is_some())
    }

    pub fn opening(&self) -> bool {
        self.held.values().any(|held| held.shown.is_none() && held.refused.is_none() && held.failed.is_none())
    }

    pub fn unfinished(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.held.values().filter_map(|held| match &held.shown {
            _ if held.asked.is_some() => Some("a game window is being composed"),
            Some(_) if held.clock.waits() => Some("the game's own delay before a tooltip"),
            None if held.refused.is_none() && held.failed.is_none() => Some("a game window has no picture"),
            Some(shown) if shown.composition.lazy.busy() => Some("a game window's art is still decoding"),
            _ => None,
        })
    }

    pub fn due(&self) -> Option<Duration> {
        let now = Instant::now();
        self.held.values().filter_map(|held| held.tip_due(now)).min()
    }

    #[expect(clippy::too_many_arguments, reason = "one pass over every game window: its state, size, style and the shared renderer")]
    pub fn sync(&mut self, details: &Details, viewport: Rect, renderer: &mut Renderer, tokens: &Tokens, styles: &FamilyStyles, text: &dyn TextMeasure, ppp: f32, revision: u64) -> Result<(), String> {
        self.viewport = Some(viewport);
        for window in details.windows() {
            let Some(held) = self.held.get_mut(&window.id) else { continue };
            if held.widget.is_none() && !held.whole && window.withheld() {
                continue;
            }
            let rect = super::host::pixels(window.rect, ppp);
            let mut placed = |slot: &mut Option<WidgetId>| -> Result<WidgetId, String> {
                match *slot {
                    Some(widget) => Ok(widget),
                    None => {
                        let widget = renderer.add_widget(Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                        *slot = Some(widget);
                        Ok(widget)
                    }
                }
            };
            let widget = placed(&mut held.widget)?;
            let front = placed(&mut held.front)?;
            if held.rect != rect {
                for widget in [widget, front] {
                    renderer.set_placement(widget, Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                }
                held.rect = rect;
                held.drawn = None;
            }
            held.screen = Some(viewport);
            held.step_tip(Instant::now());
            held.bake_tip();
            let stamp = stamp(window, held, rect, revision, ppp);
            if held.drawn == Some(stamp) {
                continue;
            }
            let look = Look { title: &window.title, held, tokens, styles, text };
            let (back, overlay, laid) = lay(&look, (rect.width(), rect.height()));
            held.scene.reconcile(back, Fades::NONE);
            renderer.apply(widget, &held.scene.patch()).map_err(|why| why.to_string())?;
            held.front_scene.reconcile(overlay, Fades::NONE);
            renderer.apply(front, &held.front_scene.patch()).map_err(|why| why.to_string())?;
            held.laid = Some(laid);
            held.drawn = Some(stamp);
        }
        Ok(())
    }

    pub fn at(&self, details: &Details, px: [f32; 2]) -> Option<(usize, DetailId, Hit)> {
        let hit = |held: &Held, local| match held.laid.as_ref().and_then(|laid| laid.hits.iter().rev().find(|(hit, _)| contains(*hit, local)).map(|(_, hit)| *hit)) {
            Some(Hit::Body) => held.local(local).and_then(|at| region_at(held.regions(), at, false)).map_or(Hit::Body, Hit::Region),
            Some(hit) => hit,
            None => Hit::Body,
        };
        topmost(details, px, self.viewport, &self.held, |_, held| Some(held.rect), hit)
    }

    pub fn hit_of(&self, id: DetailId, key: Key) -> Option<Hit> {
        let held = self.held.get(&id)?;
        [Hit::Close, Hit::Body, Hit::PreviousDesign, Hit::NextDesign, Hit::DesignButton]
            .into_iter()
            .find(|hit| self::key(*hit) == key)
            .or_else(|| held.regions().iter().position(|region| region_key(region) == key).map(Hit::Region))
    }

    pub fn panes<'a>(&'a mut self, details: &Details, size: [u32; 2]) -> Vec<Pane<'a>> {
        let viewport = self.viewport;
        let order: Vec<DetailId> = details.visible().map(|window| window.id).collect();
        let mut held: BTreeMap<DetailId, &'a mut Held> = self.held.iter_mut().map(|(id, held)| (*id, held)).collect();
        let mut out = Vec::new();
        for id in order {
            let Some(held) = held.remove(&id) else { continue };
            let Some(widget) = held.widget else { continue };
            let Some(clip) = seen(viewport, held.rect).and_then(|rect| clip_of(rect, size)) else { continue };
            let body_px = held.body().map(|body| Rect::new(body.x0 + held.rect.x0, body.y0 + held.rect.y0, body.x1 + held.rect.x0, body.y1 + held.rect.y0));
            let body_clip = body_px.and_then(|body| seen(viewport, body)).and_then(|body| clip_of(body, size));
            let front = held.front.zip(body_clip);
            let screen_clip = viewport.map_or(Some(held.rect), Some).and_then(|screen| clip_of(screen, size));
            let origin = held.origin().map(|([x, y], scale)| ([x + held.rect.x0.round() as i32, y + held.rect.y0.round() as i32], scale));
            let tipped = held.tip().map(|(_, tip, at)| (Arc::clone(tip), at));
            let (body, top) = match (body_clip, origin, held.failed.is_none()) {
                (Some(body_clip), Some((origin, scale)), true) => {
                    let tip_clip = screen_clip.unwrap_or(body_clip);
                    let Held { shown, failed, .. } = held;
                    match shown.as_mut() {
                        Some(Shown { panel, tip_panel, .. }) => {
                            let body = panel.as_mut().map(|panel| (Pass { panel, origin, scale, failed }, body_clip));
                            let top = tipped.zip(tip_panel.as_mut()).map(|((tip, [x, y]), panel)| {
                                let at = [origin[0] + (x * scale).round() as i32, origin[1] + (y * scale).round() as i32];
                                (TipPass { panel, tip, origin: at, scale }, tip_clip)
                            });
                            (body, top)
                        }
                        None => (None, None),
                    }
                }
                _ => (None, None),
            };
            out.push(Pane { id, widget, clip, body, front, top });
        }
        out
    }

    pub fn access(&self, details: &Details, ppp: f32) -> Vec<crate::access::Window> {
        details
            .visible()
            .filter_map(|window| {
                let held = self.held.get(&window.id)?;
                let laid = held.laid.as_ref()?;
                let nodes = laid.nodes.iter().map(|node| crate::access::Node { key: node.key, parent: None, role: node.role, actionable: node.actionable, name: node.name.clone(), value: node.value.clone(), bounds: node.bounds }).collect();
                Some(crate::access::Window { id: window.id, stamp: window.stamp, title: window.title.clone(), rect: points(held.rect, ppp), nodes, controls: laid.controls.clone() })
            })
            .collect()
    }

    pub fn census(&self) -> Census {
        let mut census = Census { windows: self.held.len(), ..Census::default() };
        let service = self.service.as_ref().map(|service| service.census()).unwrap_or_default();
        census.gpu_bytes += service.window_bytes;
        let mut counted = service.art;
        for held in self.held.values() {
            census.count(&held.scene);
            census.count(&held.front_scene);
            if let Some(panel) = held.shown.as_ref().and_then(|shown| shown.tip_panel.as_ref()) {
                let bytes = panel.bytes();
                census.gpu_bytes += bytes.gpu;
                census.cpu_bytes += bytes.cpu;
            }
            if let Some(panel) = held.shown.as_ref().and_then(|shown| shown.panel.as_ref()) {
                let bytes = panel.bytes();
                census.gpu_bytes += bytes.gpu;
                census.cpu_bytes += bytes.cpu;
                let (pages, art) = panel.art();
                if !counted.contains(&pages) {
                    counted.push(pages);
                    census.gpu_bytes += art;
                }
            }
        }
        census
    }

    pub fn forget(&mut self) -> Option<Arc<Service>> {
        for held in self.held.values_mut() {
            held.widget = None;
            held.front = None;
            held.laid = None;
            held.drawn = None;
            held.scene = Scene::new();
            held.front_scene = Scene::new();
            held.shown = None;
            held.pictured = false;
            held.note = Some(READING.to_owned());
            held.restart();
        }
        self.service.take()
    }

    pub fn drop_all(&mut self, renderer: &mut Renderer) {
        for (_, held) in std::mem::take(&mut self.held) {
            for widget in [held.widget, held.front].into_iter().flatten() {
                let _ = renderer.remove_widget(widget);
            }
        }
    }
}

pub struct Pass<'a> {
    pub panel: &'a mut Panel,
    pub origin: [i32; 2],
    pub scale: f32,
    pub failed: &'a mut Option<String>,
}

impl app_kit::draw_pass::PreparedPass for Pass<'_> {
    fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, _encoder: &mut wgpu::CommandEncoder, _target_size: [u32; 2], _layout: &app_kit::draw_pass::DrawLayout) -> Vec<wgpu::CommandBuffer> {
        match self.panel.prepare(device, queue, self.scale) {
            Ok(made) => made,
            Err(why) => {
                *self.failed = Some(why.to_string());
                Vec::new()
            }
        }
    }

    fn render(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, target_size: [u32; 2], clip: Option<PixelClip>) {
        if self.failed.is_some() {
            return;
        }
        let clip = clip.unwrap_or(PixelClip { x: 0, y: 0, width: target_size[0], height: target_size[1] });
        if let Err(why) = self.panel.render(encoder, target, self.origin, [clip.x, clip.y, clip.width, clip.height], target_size) {
            *self.failed = Some(why.to_string());
        }
    }
}

pub struct TipPass<'a> {
    pub panel: &'a mut TipPanel,
    pub tip: Arc<Tip>,
    pub origin: [i32; 2],
    pub scale: f32,
}

impl app_kit::draw_pass::PreparedPass for TipPass<'_> {
    fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, _encoder: &mut wgpu::CommandEncoder, _target_size: [u32; 2], _layout: &app_kit::draw_pass::DrawLayout) -> Vec<wgpu::CommandBuffer> {
        match self.panel.prepare(device, queue, &self.tip, self.scale) {
            Ok(made) => made,
            Err(why) => {
                self.panel.failed = Some(why.to_string());
                Vec::new()
            }
        }
    }

    fn render(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, target_size: [u32; 2], clip: Option<PixelClip>) {
        if self.panel.failed.is_some() {
            return;
        }
        let clip = clip.unwrap_or(PixelClip { x: 0, y: 0, width: target_size[0], height: target_size[1] });
        if let Err(why) = self.panel.render(encoder, target, self.origin, [clip.x, clip.y, clip.width, clip.height], target_size) {
            self.panel.failed = Some(why.to_string());
        }
    }
}

fn stamp(window: &Window, held: &Held, rect: Rect, revision: u64, ppp: f32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    window.title.hash(&mut hasher);
    [rect.width().to_bits(), rect.height().to_bits(), ppp.to_bits()].hash(&mut hasher);
    revision.hash(&mut hasher);
    held.hour().hash(&mut hasher);
    held.focus.map(key).map(|key| key.0).hash(&mut hasher);
    held.hover.hash(&mut hasher);
    held.tip().map(|(at, _, [x, y])| (at, x.to_bits(), y.to_bits())).hash(&mut hasher);
    held.tip_refused().hash(&mut hasher);
    held.note().hash(&mut hasher);
    held.unnamed().hash(&mut hasher);
    held.picture().map(|shown| (Arc::as_ptr(&shown.composition) as usize, shown.scale.to_bits())).hash(&mut hasher);
    hasher.finish()
}

pub struct Look<'a> {
    pub title: &'a str,
    pub held: &'a Held,
    pub tokens: &'a Tokens,
    pub styles: &'a FamilyStyles,
    pub text: &'a dyn TextMeasure,
}

pub fn hour_text(hour: i32) -> String {
    widget_data::date::format_date_time(hour)
}

pub(crate) fn tooltip_line(region: &GameWindowRegion) -> Option<String> {
    let tip = region.tooltip.as_ref()?;
    let parts: Vec<&str> = [Some(tip.title.as_str()), tip.body.as_deref(), tip.detail.as_deref()].into_iter().flatten().filter(|part| !part.trim().is_empty()).collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}

pub fn spoken_tooltip(region: &GameWindowRegion) -> Option<String> {
    tooltip_line(region).map(|line| games::strip_markup(&line))
}

pub fn region_name(region: &GameWindowRegion, title: &str) -> String {
    match control(region) {
        Some(Control::Close) => format!("Close {title}"),
        Some(Control::Scroll(_)) if region.tooltip.is_none() => LIST.to_owned(),
        Some(Control::View(view)) if region.tooltip.is_none() => region.label.clone().unwrap_or(view),
        _ => region.tooltip.as_ref().map_or_else(|| region.path.clone(), |tip| games::strip_markup(&tip.title)),
    }
}

pub fn region_value(region: &GameWindowRegion) -> Option<String> {
    let mut parts = Vec::new();
    if region.disabled {
        parts.push(UNAVAILABLE.to_owned());
    }
    if let Some(scroll) = &region.scroll
        && scroll.control == GameWindowScrollControl::List
    {
        parts.push(format!("{} of {}", scroll.position.round(), scroll.range.round()));
    }
    if let Some(tip) = &region.tooltip {
        parts.extend([tip.body.as_deref(), tip.detail.as_deref()].into_iter().flatten().map(games::strip_markup).filter(|part| !part.is_empty()));
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

pub fn role(region: &GameWindowRegion) -> egui::accesskit::Role {
    use egui::accesskit::Role;
    match control(region) {
        Some(Control::Close | Control::View(_)) => Role::Button,
        Some(Control::Scroll(scroll)) => match scroll.control {
            GameWindowScrollControl::List => Role::ScrollBar,
            GameWindowScrollControl::Step { .. } => Role::Button,
            GameWindowScrollControl::Track | GameWindowScrollControl::Thumb { .. } => Role::GenericContainer,
        },
        Some(Control::Note) | None => Role::Note,
    }
}

pub type LayFn = fn(&Look<'_>, (f32, f32)) -> (scene_marks::Build, scene_marks::Build, Laid);

struct Hooks {
    lay: LayFn,
    open: Open,
}

static HOOKS: std::sync::OnceLock<Hooks> = std::sync::OnceLock::new();

pub fn register(lay: LayFn, open: Open) {
    let _ = HOOKS.set(Hooks { lay, open });
}

fn hooks() -> &'static Hooks {
    HOOKS.get().expect("the application installs its game windows at startup")
}

fn lay(look: &Look<'_>, size: (f32, f32)) -> (scene_marks::Build, scene_marks::Build, Laid) {
    (hooks().lay)(look, size)
}

pub const START_OVER: u8 = 2;
pub const CONTENT_CHANGING: &str = "The game’s files changed while the window was reading them. Open it again.";

pub struct Campaign {
    pub reader: Weak<Reader>,
    pub content: u64,
    pub revision: String,
    pub resolve: ResolveOptions,
}

pub struct Scope {
    of: Campaign,
    source: String,
    art: Mutex<Option<Arc<Art>>>,
    retired: AtomicBool,
}

impl Scope {
    fn is_whole(&self) -> bool {
        self.art.try_lock().map_or(true, |kept| kept.as_ref().is_none_or(|art| art.is_whole()))
    }

    pub fn retired(&self) -> bool {
        self.retired.load(Ordering::SeqCst)
    }

    fn is_empty(&self) -> bool {
        self.art.try_lock().map_or(true, |kept| kept.is_none())
    }

    fn art(&self, reader: &Reader) -> Result<Arc<Art>, GameWindowError> {
        let mut kept = self.art.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(art) = kept.as_ref() {
            if !art.is_current() {
                self.retired.store(true, Ordering::SeqCst);
                return Err(GameWindowError::Cancelled);
            }
            return Ok(Arc::clone(art));
        }
        for _ in 0..2 {
            let art = Arc::new(self.resolved(reader)?);
            if art.is_current() {
                *kept = Some(Arc::clone(&art));
                return Ok(art);
            }
        }
        Err(GameWindowError::refused(CONTENT_CHANGING))
    }

    fn resolved(&self, reader: &Reader) -> Result<Art, GameWindowError> {
        let Campaign { revision, resolve, .. } = &self.of;
        let reading = reader.native().on_reader().map_err(GameWindowError::refused)?;
        let content = reading.content_shared(resolve).map_err(|error| GameWindowError::refused(format!("Could not resolve recorded content: {error}")))?;
        let identity = reading.recorded().identity();
        let mods: Vec<content_reader_layers::content::visual::RecordedMod> =
            identity.mods.iter().map(|entry| content_reader_layers::content::visual::RecordedMod { id: entry.id.clone(), name: entry.display_name.clone() }).collect();
        let language = identity.language.strip_prefix("l_").unwrap_or(&identity.language).to_owned();
        Art::resolve(
            games::facts::Recorded { source_id: &self.source, revision, content, resolve: resolve.clone(), mods: &mods, language },
            &[],
            &self.retired,
        )
    }
}

pub fn plain_text(text: &str) -> String {
    games::strip_markup(text)
}

pub fn naval_battle(shown: &games::naval_battle::Shown, service: &Service, art: &Art, scale: f32, cancel: &AtomicBool) -> Result<Composition, GameWindowError> {
    crate::pool::off_frame();
    let Some(_working) = service.enter() else { return Err(GameWindowError::Cancelled) };
    let asked = Asked { kind: "naval battle".into(), subject: String::new(), source_id: art.source_id.clone(), revision: art.revision.clone(), branch: 0, hour: 0 };
    let (window, facts) = (hooks().open)(Subject::NavalBattle(shown), &Reading { asked: &asked, frames: None, definitions: None })?;
    window.compose(service, art, &facts, &View { scale, ..View::default() }, cancel)
}

pub fn run(job: &Job, service: &Service, scope: &Scope, reader: &Reader, definitions: Option<&Arc<dataset::definitions::Definitions>>, kind: &Kind) -> Result<Arc<Composition>, GameWindowError> {
    crate::pool::off_frame();
    let Some(_working) = service.enter() else { return Err(GameWindowError::Cancelled) };
    if job.cancel.load(Ordering::SeqCst) || scope.retired() {
        return Err(GameWindowError::Cancelled);
    }
    let art = scope.art(reader)?;
    let subject = match &job.refused {
        Some(why) => Subject::Refused { title: kind.title, why },
        None => kind.subject,
    };
    let reading = Reading { asked: &job.asked, frames: job.frames.as_ref(), definitions };
    let (window, facts) = (hooks().open)(subject, &reading)?;
    if job.cancel.load(Ordering::SeqCst) {
        return Err(GameWindowError::Cancelled);
    }
    let composition = window.compose(service, &art, &facts, &job.view, &job.cancel)?;
    if job.started_over < START_OVER && !art.is_current() {
        scope.retired.store(true, Ordering::SeqCst);
        return Err(GameWindowError::Cancelled);
    }
    Ok(Arc::new(composition))
}
