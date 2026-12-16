use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use app_state::details::{Area, DetailId, Details, Fit, Window};
use scene_marks::{Fades, Key, Rect, Scene, TextMeasure};
use scene_render::{Layer, Placement, Renderer, WidgetId};
use scene_style::{FamilyStyles, Tokens};
use viewer::game_windows::{
    self as games, Art, Asked, Composition, Facts, GameWindowError, GameWindowRegion, GameWindowScroll, GameWindowScrollControl, HoverState, Modifiers, Panel, Service, Tip, TipPanel, View,
};

use super::Spec;
use app_base::draw_pass::PixelClip;
use viewer::embed::reader_frames::Frames;

pub const READING: &str = crate::missing::BUSY;
pub const WINDOW: &str = "Game Window";
pub const NO_FOLDERS: &str = "Choose the game and user folders in Settings: a game window draws with the installed game's art.";
pub const NO_READER: &str = "The campaign reader isn’t ready yet.";
pub const NO_FRAMES: &str = "The game windows read only through the recording’s reader.";
pub const LIST: &str = "List";
pub const UNAVAILABLE: &str = "unavailable";

pub type Read = fn(&Reading<'_>, &AtomicBool) -> Result<Facts, GameWindowError>;

pub struct Reading<'a> {
    pub asked: &'a Asked,
    pub frames: Option<&'a Arc<Frames>>,
    pub definitions: Option<&'a Arc<dataset::definitions::Definitions>>,
}

pub struct Kind {
    pub spec: Spec,
    pub title: &'static str,
    pub read: Read,
    pub window: &'static dyn games::Window,
}

pub const DESIGNER: &str = native_production::designs_view::DETAIL;
pub const ORGANISATION: &str = native_production::organisations_view::DETAIL;
pub const EVENT: &str = native_politics::feed_view::DETAIL;
pub const DIVISION: &str = native_land::template_view::DETAIL;
pub const ENDPOINTS: [&str; 4] = [DESIGNER, ORGANISATION, EVENT, DIVISION];
pub const NO_EVENT: &str = "That row names no event the feed recorded.";
pub const NO_TEMPLATE: &str = "That row names no division template.";

pub const KINDS: &[Kind] = &[
    Kind { spec: spec_of(DESIGNER, (960.0, 720.0)), title: "Equipment Designer", read: designer_of_row, window: &games::equipment_designer::DESIGNER },
    Kind { spec: spec_of(ORGANISATION, (960.0, 720.0)), title: "Military Industrial Organisation", read: through_reader, window: &games::industrial_organisation::ORGANISATION },
    Kind { spec: spec_of(EVENT, (620.0, 660.0)), title: "Event", read: event_of_row, window: &games::event_window::EVENT },
    Kind { spec: spec_of(DIVISION, (1000.0, 640.0)), title: "Division Designer", read: template_of_row, window: &games::division_designer::DESIGNER },
];

fn template_of_row(reading: &Reading<'_>, _cancel: &AtomicBool) -> Result<Facts, GameWindowError> {
    let frames = reading.frames.ok_or_else(|| GameWindowError::refused(NO_FRAMES))?;
    let row = native_land::template_view::TemplateShown::of(&reading.asked.subject).ok_or_else(|| GameWindowError::refused(NO_TEMPLATE))?;
    let shown = games::division_designer::Shown { template: row.template, hour: row.hour, stats: row.stats };
    let definitions = games::division_designer::Defs(reading.definitions.cloned());
    Ok(Facts::new(reading.asked.clone(), None, games::division_designer::Read { frames: games::facts::Reads(Arc::clone(frames)), shown, definitions }, Vec::new()))
}

fn event_of_row(reading: &Reading<'_>, _cancel: &AtomicBool) -> Result<Facts, GameWindowError> {
    let row = native_politics::feed_view::EventShown::of(&reading.asked.subject).ok_or_else(|| GameWindowError::refused(NO_EVENT))?;
    let shown = games::event_window::Shown {
        news: row.news,
        offered: row.offered,
        title: row.title,
        description: row.description,
        picture: row.picture,
        stand_in: dataset::art::EVENT_UNKNOWN.to_owned(),
        options: row.options,
        options_note: row.options_note,
        seen: row.seen,
    };
    Ok(Facts::new(reading.asked.clone(), None, shown, Vec::new()))
}

fn designer_of_row(reading: &Reading<'_>, _cancel: &AtomicBool) -> Result<Facts, GameWindowError> {
    let frames = reading.frames.ok_or_else(|| GameWindowError::refused(NO_FRAMES))?;
    let read = games::facts::Defined { frames: games::facts::Reads(Arc::clone(frames)), definitions: games::division_designer::Defs(reading.definitions.cloned()) };
    Ok(Facts::new(reading.asked.clone(), None, read, Vec::new()))
}

fn through_reader(reading: &Reading<'_>, _cancel: &AtomicBool) -> Result<Facts, GameWindowError> {
    let frames = reading.frames.ok_or_else(|| GameWindowError::refused(NO_FRAMES))?;
    Ok(Facts::new(reading.asked.clone(), None, games::facts::Reads(Arc::clone(frames)), Vec::new()))
}

pub const fn spec_of(endpoint: &'static str, size: (f32, f32)) -> Spec {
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
    Region(usize),
}

pub fn key(hit: Hit) -> Key {
    match hit {
        Hit::Close => Key::of("game close"),
        Hit::Body => Key::of("game body"),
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

pub fn pressed_view(region: &GameWindowRegion, view: String, modifiers: Modifiers) -> String {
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
pub struct TipClock {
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
}

pub fn handovers(details: &Details, kind_of: impl Fn(&str) -> bool) -> Vec<(DetailId, DetailId, (f32, f32))> {
    let windows = details.windows();
    let mut out = Vec::new();
    for (at, newer) in windows.iter().enumerate().rev() {
        if !kind_of(&newer.endpoint) || out.iter().any(|(old, _, _): &(DetailId, DetailId, (f32, f32))| *old == newer.id) {
            continue;
        }
        let newest = windows[at + 1..].iter().all(|window| window.endpoint != newer.endpoint);
        if !newest {
            continue;
        }
        for older in windows[..at].iter().filter(|window| window.endpoint == newer.endpoint && window.id < newer.id) {
            out.push((older.id, newer.id, (older.rect.x - newer.rect.x, older.rect.y - newer.rect.y)));
        }
    }
    out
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
    Close(DetailId),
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
    target_hour: i32,
    view: View,
    epoch: u64,
    asked: Option<Asking>,
    answered: Option<(u64, i32)>,
    pub shown: Option<Shown>,
    note: Option<String>,
    refused: Option<String>,
    unnamed: bool,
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
}

impl Held {
    fn new(subject: String, hour: i32, unlocked_only: bool) -> Self {
        Self {
            subject,
            target_hour: hour,
            view: View { unlocked_only, ..View::default() },
            epoch: 0,
            asked: None,
            answered: None,
            shown: None,
            note: Some(READING.to_owned()),
            refused: None,
            unnamed: false,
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

    pub fn composition(&self) -> Option<&Arc<Composition>> {
        self.shown.as_ref().map(|shown| &shown.composition)
    }

    pub fn regions(&self) -> &[GameWindowRegion] {
        self.shown.as_ref().map_or(&[][..], |shown| shown.composition.regions.as_slice())
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    pub fn note(&self) -> Option<&str> {
        self.failed.as_deref().or(self.note.as_deref())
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
        (self.shown.is_none() && self.unnamed).then(|| self.refused.as_deref()).flatten()
    }

    fn changed(&mut self) {
        self.epoch += 1;
        self.drawn = None;
    }

    pub fn own_close(&self) -> bool {
        self.unnamed().is_some()
    }

    pub fn drags(&self, hit: Hit) -> bool {
        match hit {
            Hit::Body => true,
            Hit::Region(at) => self.regions().get(at).is_some_and(|region| match control(region) {
                None | Some(Control::Note) => true,
                Some(Control::Scroll(_)) => false,
                Some(Control::Close | Control::View(_)) => region.disabled,
            }),
            Hit::Close => false,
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

    pub fn page_by(&mut self, region: usize, pages: f32) -> bool {
        let Some(scroll) = self.regions().get(region).and_then(|region| region.scroll.clone()) else { return false };
        self.scroll_to(&scroll.list, scrolled(&scroll, pages * page(&scroll)))
    }

    pub fn scroll_end(&mut self, region: usize, end: bool) -> bool {
        let Some(scroll) = self.regions().get(region).and_then(|region| region.scroll.clone()) else { return false };
        self.scroll_to(&scroll.list, if end { scroll.range.max(0.0) } else { 0.0 })
    }

    pub fn show_view(&mut self, view: &str) -> bool {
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
        match hit {
            Hit::Close => Press::Close,
            Hit::Region(index) => {
                let Some(region) = self.regions().get(index).cloned() else { return Press::Nothing };
                if region.disabled {
                    return Press::Nothing;
                }
                match control(&region) {
                    Some(Control::Close) => Press::Close,
                    Some(Control::View(view)) => {
                        let view = pressed_view(&region, view, modifiers);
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

    pub fn step_tip(&mut self, now: Instant) {
        let timing = self.timing();
        let hovered = self.hover.and_then(|at| {
            let region = self.regions().get(at)?;
            Some((at, tooltip_line(region)?, region.rect))
        });
        let pointed = hovered.as_ref().zip(self.pointer).map(|((at, line, rect), point)| (*at, line.as_str(), *rect, point));
        self.timed = self.clock.step(pointed, now, timing);
    }

    pub fn tip_due(&self, now: Instant) -> Option<Duration> {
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
        let shown = self.shown.as_ref()?;
        let (at, Ok(tip)) = shown.tip.as_ref()? else { return None };
        if shown.tip_panel.as_ref().is_some_and(|panel| panel.failed.is_some()) {
            return None;
        }
        let region = shown.composition.regions.get(*at)?;
        let pointer = (self.timed == Some(*at)).then(|| self.clock.point()).flatten();
        let margins = shown.composition.tooltip_defines.as_ref().map_or([0; 4], |defines| defines.offsets);
        let ([sx, sy], screen) = self.screen_in_window(shown.composition.logical_size);
        let [x, y, w, h] = region.rect;
        let [px, py] = tip.placed(screen, pointer.map(|[px, py]| [px - sx, py - sy]), [x - sx, y - sy, w, h], margins);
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

    pub fn focus_order(&self) -> Vec<Hit> {
        let own = self.own_close();
        let mut order = if own { vec![Hit::Close] } else { Vec::new() };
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
        let shown = self.shown.as_ref()?;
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

pub fn snug(logical: [u32; 2], rect: Area, viewport: Option<Area>) -> Option<Area> {
    let [w, h] = logical.map(|side| side.max(1) as f32);
    let shrink = viewport.map_or(1.0, |view| (view.w / w).min(view.h / h)).min(1.0);
    let (w, h) = ((w * shrink).floor().max(1.0), (h * shrink).floor().max(1.0));
    ((rect.w - w).abs() >= 1.0 || (rect.h - h).abs() >= 1.0).then(|| Area { x: (rect.x + (rect.w - w) / 2.0).round(), y: (rect.y + (rect.h - h) / 2.0).round(), w, h })
}

pub fn fit(logical: [u32; 2], body: Rect, ppp: f32) -> f32 {
    let [w, h] = logical.map(|side| (side as f32 * ppp).max(1.0));
    ppp * (body.width() / w).min(body.height() / h).min(1.0)
}

pub struct Laid {
    pub hits: Vec<(Rect, Hit)>,
    pub nodes: Vec<crate::access::Node>,
    pub controls: Vec<crate::access::Control>,
    pub body: Rect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Census {
    pub windows: usize,
    pub targets: usize,
    pub gpu_bytes: u64,
    pub cpu_bytes: u64,
}

pub struct Games {
    pub pressed: Option<(DetailId, Hit)>,
    kinds: &'static [Kind],
    held: BTreeMap<DetailId, Held>,
    viewport: Option<Rect>,
    service: Option<Arc<Service>>,
    art: Arc<Mutex<Option<(ArtKey, Arc<Art>)>>>,
    unlocked_only: bool,
}

impl Default for Games {
    fn default() -> Self {
        Self::with_kinds(KINDS)
    }
}

fn clip_of(rect: Rect, size: [u32; 2]) -> Option<PixelClip> {
    let x0 = rect.x0.max(0.0) as u32;
    let y0 = rect.y0.max(0.0) as u32;
    let x1 = (rect.x1.max(0.0) as u32).min(size[0]);
    let y1 = (rect.y1.max(0.0) as u32).min(size[1]);
    (x1 > x0 && y1 > y0).then_some(PixelClip { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
}

fn meet(a: Rect, b: Rect) -> Option<Rect> {
    let cut = Rect::new(a.x0.max(b.x0), a.y0.max(b.y0), a.x1.min(b.x1), a.y1.min(b.y1));
    (cut.x1 > cut.x0 && cut.y1 > cut.y0).then_some(cut)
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
        Self { pressed: None, kinds, held: BTreeMap::new(), viewport: None, service: None, art: Arc::new(Mutex::new(None)), unlocked_only: true }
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

    pub fn release_unused(&mut self) {
        if self.held.is_empty() {
            self.service = None;
            *self.art.lock().unwrap_or_else(|error| error.into_inner()) = None;
        }
    }

    pub fn has(&self, id: DetailId) -> bool {
        self.held.contains_key(&id)
    }

    pub fn get(&self, id: DetailId) -> Option<&Held> {
        self.held.get(&id)
    }

    pub fn get_mut(&mut self, id: DetailId) -> Option<&mut Held> {
        self.held.get_mut(&id)
    }

    pub fn bind(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Arc<Service> {
        Arc::clone(self.service.get_or_insert_with(|| Arc::new(Service::in_frame(device.clone(), queue.clone(), format))))
    }

    pub fn art(&self) -> Arc<Mutex<Option<(ArtKey, Arc<Art>)>>> {
        Arc::clone(&self.art)
    }

    pub fn follow(&mut self, details: &Details, renderer: &mut Renderer, ppp: f32, shown: Option<(&str, &str, u64)>, frames: Option<&dyn Fn() -> Arc<Frames>>) -> Vec<Step> {
        let mut steps = Vec::new();
        let open: Vec<&Window> = details.windows().iter().filter(|window| self.kind(&window.endpoint).is_some()).collect();
        let gone: Vec<DetailId> = self.held.keys().filter(|id| !open.iter().any(|window| window.id == **id)).copied().collect();
        for id in gone {
            if let Some(held) = self.held.remove(&id) {
                if let Some(asking) = &held.asked {
                    asking.cancel.store(true, Ordering::SeqCst);
                }
                for widget in [held.widget, held.front].into_iter().flatten() {
                    let _ = renderer.remove_widget(widget);
                }
            }
        }
        let kinds = self.kinds;
        for (old, new, (dx, dy)) in handovers(details, |endpoint| kinds.iter().any(|kind| kind.spec.endpoint == endpoint)) {
            steps.push(Step::Close(old));
            steps.push(Step::Move { id: new, dx, dy });
        }
        let Some((recording, revision, branch)) = shown else { return steps };
        for window in open {
            let Some(kind) = self.kind(&window.endpoint) else { continue };
            let unlocked_only = self.unlocked_only;
            let held = self.held.entry(window.id).or_insert_with(|| Held::new(window.subject.clone(), window.hour, unlocked_only));
            if window.endpoint != EVENT && held.target_hour != window.hour {
                held.target_hour = window.hour;
                held.drawn = None;
            }
            if window.endpoint != EVENT && held.frames.is_none()
                && let Some(made) = frames
            {
                held.frames = Some(made());
            }
            if let Some(rect) = held.shown.as_ref().and_then(|shown| snug(shown.composition.logical_size, window.rect, details.viewport())) {
                steps.push(Step::Resize { id: window.id, rect });
            }
            let scale = held.shown.as_ref().zip(held.body()).map_or(ppp, |(shown, body)| fit(shown.composition.logical_size, body, ppp));
            let Some((epoch, hour, scale, refused)) = held.wanted(scale) else { continue };
            let cancel = Arc::new(AtomicBool::new(false));
            held.asked = Some(Asking { epoch, hour, scale, cancel: Arc::clone(&cancel), naming: refused.is_some() });
            steps.push(Step::Compose(Box::new(Job {
                id: window.id,
                endpoint: kind.spec.endpoint,
                asked: Asked {
                    kind: kind.spec.endpoint.to_owned(),
                    subject: held.subject.clone(),
                    recording: recording.to_owned(),
                    revision: revision.to_owned(),
                    branch,
                    hour,
                },
                view: View { scale, sub_view: held.asked_view(), ..held.view.clone() },
                epoch,
                cancel,
                frames: held.frames.clone(),
                refused,
            })));
        }
        steps
    }

    pub fn composed(&mut self, reply: Reply) -> bool {
        let Some(held) = self.held.get_mut(&reply.id) else { return false };
        let Some(asking) = &held.asked else { return false };
        if (asking.epoch, asking.hour) != (reply.epoch, reply.hour) || (asking.scale - reply.scale).abs() >= f32::EPSILON {
            return false;
        }
        let (cancelled, naming) = (asking.cancel.load(Ordering::SeqCst), asking.naming);
        held.asked = None;
        if cancelled || reply.epoch != held.epoch || matches!(reply.result, Err(GameWindowError::Cancelled)) {
            return true;
        }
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
                Some(panel) => panel.replace(device, queue, Arc::clone(&shown.composition)),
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

    pub fn due(&self) -> Option<Duration> {
        let now = Instant::now();
        self.held.values().filter_map(|held| held.tip_due(now)).min()
    }

    #[expect(clippy::too_many_arguments, reason = "one pass over every game window: its state, size, style and the shared renderer")]
    pub fn sync(&mut self, details: &Details, viewport: Rect, renderer: &mut Renderer, tokens: &Tokens, styles: &FamilyStyles, text: &dyn TextMeasure, ppp: f32, revision: u64) -> Result<(), String> {
        self.viewport = Some(viewport);
        for window in details.windows() {
            let Some(held) = self.held.get_mut(&window.id) else { continue };
            if window.endpoint == EVENT && held.answered.is_none() {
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
        details.windows().iter().enumerate().rev().find_map(|(index, window)| {
            let held = self.held.get(&window.id)?;
            if held.shown.is_none() && held.unnamed().is_none() {
                return None;
            }
            let r = self.viewport.map_or(Some(held.rect), |view| meet(held.rect, view))?;
            if !(px[0] >= r.x0 && px[0] < r.x1 && px[1] >= r.y0 && px[1] < r.y1) {
                return None;
            }
            let local = [px[0] - held.rect.x0, px[1] - held.rect.y0];
            let laid = held.laid.as_ref();
            let chrome = laid.and_then(|laid| laid.hits.iter().rev().find(|(hit, _)| local[0] >= hit.x0 && local[0] < hit.x1 && local[1] >= hit.y0 && local[1] < hit.y1).map(|(_, hit)| *hit));
            let hit = match chrome {
                Some(Hit::Body) => held.local(local).and_then(|at| region_at(held.regions(), at, false)).map_or(Hit::Body, Hit::Region),
                Some(hit) => hit,
                None => Hit::Body,
            };
            Some((index, window.id, hit))
        })
    }

    pub fn hit_of(&self, id: DetailId, key: Key) -> Option<Hit> {
        let held = self.held.get(&id)?;
        [Hit::Close, Hit::Body]
            .into_iter()
            .find(|hit| self::key(*hit) == key)
            .or_else(|| held.regions().iter().position(|region| region_key(region) == key).map(Hit::Region))
    }

    pub fn panes<'a>(&'a mut self, details: &Details, size: [u32; 2]) -> Vec<Pane<'a>> {
        let viewport = self.viewport;
        let order: Vec<DetailId> = details.windows().iter().map(|window| window.id).collect();
        let mut held: BTreeMap<DetailId, &'a mut Held> = self.held.iter_mut().map(|(id, held)| (*id, held)).collect();
        let mut out = Vec::new();
        for id in order {
            let Some(held) = held.remove(&id) else { continue };
            let Some(widget) = held.widget else { continue };
            let Some(clip) = viewport.map_or(Some(held.rect), |view| meet(held.rect, view)).and_then(|rect| clip_of(rect, size)) else { continue };
            let body_px = held.body().map(|body| Rect::new(body.x0 + held.rect.x0, body.y0 + held.rect.y0, body.x1 + held.rect.x0, body.y1 + held.rect.y0));
            let body_clip = body_px.and_then(|body| viewport.map_or(Some(body), |view| meet(body, view))).and_then(|body| clip_of(body, size));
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
            .windows()
            .iter()
            .filter_map(|window| {
                let held = self.held.get(&window.id)?;
                let laid = held.laid.as_ref()?;
                let rect = egui::Rect::from_min_max(egui::pos2(held.rect.x0 / ppp, held.rect.y0 / ppp), egui::pos2(held.rect.x1 / ppp, held.rect.y1 / ppp));
                let nodes = laid.nodes.iter().map(|node| crate::access::Node { key: node.key, parent: None, role: node.role, actionable: node.actionable, name: node.name.clone(), value: node.value.clone(), bounds: node.bounds }).collect();
                Some(crate::access::Window { id: window.id, stamp: window.stamp, title: window.title.clone(), rect, nodes, controls: laid.controls.clone() })
            })
            .collect()
    }

    pub fn census(&self) -> Census {
        let mut census = Census { windows: self.held.len(), ..Census::default() };
        let service = self.service.as_ref().map(|service| service.census()).unwrap_or_default();
        census.gpu_bytes += service.window_bytes;
        let mut counted = service.art;
        for held in self.held.values() {
            for scene in [&held.scene, &held.front_scene] {
                let (pool, order) = (scene.pool_len() as u64, scene.order_len() as u64);
                census.gpu_bytes += pool * 64 + order * 4;
                census.cpu_bytes += pool * 64 + order * 4 + scene.record_count() as u64 * 64;
            }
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

    pub fn forget(&mut self) {
        for held in self.held.values_mut() {
            held.widget = None;
            held.front = None;
            held.laid = None;
            held.drawn = None;
            held.scene = Scene::new();
            held.front_scene = Scene::new();
            if let Some(shown) = held.shown.as_mut() {
                shown.panel = None;
                shown.tip_panel = None;
            }
        }
        self.service = None;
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

impl app_base::draw_pass::PreparedPass for Pass<'_> {
    fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, _encoder: &mut wgpu::CommandEncoder, _target_size: [u32; 2], _layout: &app_base::draw_pass::DrawLayout) -> Vec<wgpu::CommandBuffer> {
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

impl app_base::draw_pass::PreparedPass for TipPass<'_> {
    fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, _encoder: &mut wgpu::CommandEncoder, _target_size: [u32; 2], _layout: &app_base::draw_pass::DrawLayout) -> Vec<wgpu::CommandBuffer> {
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
    held.shown.as_ref().map(|shown| (Arc::as_ptr(&shown.composition) as usize, shown.scale.to_bits())).hash(&mut hasher);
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

pub fn tooltip_line(region: &GameWindowRegion) -> Option<String> {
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

static LAY_HOOK: std::sync::OnceLock<LayFn> = std::sync::OnceLock::new();

pub fn register_lay(f: LayFn) {
    let _ = LAY_HOOK.set(f);
}

fn lay(look: &Look<'_>, size: (f32, f32)) -> (scene_marks::Build, scene_marks::Build, Laid) {
    let f = LAY_HOOK.get().expect("game detail painter was not registered; call app_details_ui::install()");
    f(look, size)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtKey {
    pub recording: String,
    pub revision: String,
    pub game: PathBuf,
    pub user: PathBuf,
}

pub struct Inputs {
    pub reading: Arc<viewer::embed::on_reader::OnReader>,
    pub game: PathBuf,
    pub user: PathBuf,
    pub cache: PathBuf,
    pub service: Arc<Service>,
    pub art: Arc<Mutex<Option<(ArtKey, Arc<Art>)>>>,
    pub definitions: Option<Arc<dataset::definitions::Definitions>>,
}

fn resolve_art(job: &Job, inputs: &Inputs) -> Result<Arc<Art>, GameWindowError> {
    let key = ArtKey { recording: job.asked.recording.clone(), revision: job.asked.revision.clone(), game: inputs.game.clone(), user: inputs.user.clone() };
    if let Some((held, art)) = inputs.art.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
        && *held == key
    {
        return Ok(Arc::clone(art));
    }
    let resolve = content_reader_layers::ResolveOptions { game_dir: inputs.game.clone(), user_dir: inputs.user.clone(), cache_dir: inputs.cache.clone() };
    let on = &inputs.reading;
    let content = on.content(&resolve).map_err(|error| GameWindowError::refused(format!("Could not resolve recorded content: {error}")))?;
    let identity = &on.recorded().identity;
    let mods: Vec<content_reader_layers::content::visual::RecordedMod> =
        identity.mods.iter().map(|entry| content_reader_layers::content::visual::RecordedMod { id: entry.id.clone(), name: entry.display_name.clone() }).collect();
    let language = identity.language.strip_prefix("l_").unwrap_or(&identity.language).to_owned();
    let art = Arc::new(Art::resolve(
        games::facts::Recorded { source_id: &job.asked.recording, revision: &job.asked.revision, content: Arc::new(content), resolve, mods: &mods, language },
        &[],
        &job.cancel,
    )?);
    *inputs.art.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((key, Arc::clone(&art)));
    Ok(art)
}

pub fn run(job: &Job, inputs: &Inputs, kind: &Kind) -> Result<Arc<Composition>, GameWindowError> {
    crate::pool::off_frame();
    if job.cancel.load(Ordering::SeqCst) {
        return Err(GameWindowError::Cancelled);
    }
    let art = resolve_art(job, inputs)?;
    if let Some(why) = &job.refused {
        let facts = Facts::new(job.asked.clone(), None, games::refusal::Refused { title: kind.title.to_owned(), why: why.clone() }, Vec::new());
        return games::Window::compose(&games::refusal::REFUSAL, &inputs.service, &art, &facts, &job.view, &job.cancel).map(Arc::new);
    }
    let reading = Reading { asked: &job.asked, frames: job.frames.as_ref(), definitions: inputs.definitions.as_ref() };
    let facts = (kind.read)(&reading, &job.cancel)?;
    if job.cancel.load(Ordering::SeqCst) {
        return Err(GameWindowError::Cancelled);
    }
    kind.window.compose(&inputs.service, &art, &facts, &job.view, &job.cancel).map(Arc::new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_state::Machine;
    use app_state::details::{Area, DetailsEvent, Opening, Origin, Shown as Bound};
    use app_state::session::RecordingId;
    use viewer::game_windows::{GameWindowTooltip, RegionAlphaMask};

    fn region(path: &str, rect: [f32; 4]) -> GameWindowRegion {
        GameWindowRegion { label: None, path: path.to_owned(), rect, clip: None, disabled: false, close: false, passthrough: false, view: None, preview: None, modified_views: Vec::new(), tooltip: None, alpha_mask: None, scroll: None }
    }

    fn list(path: &str, control: GameWindowScrollControl, position: f32) -> GameWindowScroll {
        GameWindowScroll { list: path.to_owned(), vertical: true, position, range: 100.0, step: 10.0, page: 3.0, control }
    }

    #[test]
    fn a_region_is_a_button_a_note_or_a_scrollbar_and_a_disabled_one_never_acts() {
        let mut close = region("root.close", [0.0, 0.0, 10.0, 10.0]);
        close.close = true;
        let mut tab = region("root.tab", [0.0, 0.0, 10.0, 10.0]);
        tab.view = Some("policy".to_owned());
        let mut note = region("root.note", [0.0, 0.0, 10.0, 10.0]);
        note.tooltip = Some(GameWindowTooltip { title: "Funds".to_owned(), body: Some("12".to_owned()), detail: None, missing: Vec::new() });
        let mut scroll = region("root.list", [0.0, 0.0, 10.0, 10.0]);
        scroll.scroll = Some(list("root.list", GameWindowScrollControl::List, 0.0));
        scroll.passthrough = true;
        assert_eq!(role(&close), egui::accesskit::Role::Button);
        assert_eq!(role(&tab), egui::accesskit::Role::Button);
        assert_eq!(role(&note), egui::accesskit::Role::Note);
        assert_eq!(role(&scroll), egui::accesskit::Role::ScrollBar);
        assert!(actionable(&close) && actionable(&tab) && actionable(&scroll) && !actionable(&note));
        tab.disabled = true;
        tab.tooltip = Some(GameWindowTooltip { title: "Policy".to_owned(), body: None, detail: Some("Needs a design team".to_owned()), missing: Vec::new() });
        assert!(!actionable(&tab));
        assert_eq!(region_value(&tab).as_deref(), Some("unavailable, Needs a design team"));
        assert_eq!(region_name(&close, "Equipment Designer"), "Close Equipment Designer");
        let mut stat = region("root.stat", [0.0, 0.0, 10.0, 10.0]);
        stat.tooltip = Some(GameWindowTooltip { title: "\u{11}YSoft Attack\u{11}!".to_owned(), body: Some("Damage\n\nLight Tank: \u{11}G+2.0\u{11}!\u{13}increase_texticon ".to_owned()), detail: None, missing: Vec::new() });
        assert_eq!(tooltip_line(&stat).as_deref(), Some("\u{11}YSoft Attack\u{11}!\nDamage\n\nLight Tank: \u{11}G+2.0\u{11}!\u{13}increase_texticon "), "the drawn tooltip keeps the game's colours and icons");
        assert_eq!((region_name(&stat, "Equipment Designer"), region_value(&stat).as_deref()), ("Soft Attack".to_owned(), Some("Damage\n\nLight Tank: +2.0")), "its spoken name and value are plain");
        assert_eq!(spoken_tooltip(&stat).as_deref(), Some("Soft Attack\nDamage\n\nLight Tank: +2.0"));
        let mut slot = region("root.slot", [0.0, 0.0, 10.0, 10.0]);
        slot.view = Some("open".to_owned());
        assert_eq!(pressed_view(&slot, "open".to_owned(), Modifiers::SHIFT), "open", "a region with no Shift+Click action acts as a click");
        slot.modified_views = vec![(Modifiers::SHIFT, "removed".to_owned()), (Modifiers::CTRL, "regiment removed".to_owned())];
        assert_eq!(pressed_view(&slot, "open".to_owned(), Modifiers::default()), "open");
        assert_eq!(pressed_view(&slot, "open".to_owned(), Modifiers::SHIFT), "removed", "Shift+Click takes the region's own Shift+Click view, as the game's designer slot removes on Shift+Click");
        assert_eq!(pressed_view(&slot, "open".to_owned(), Modifiers::CTRL), "regiment removed", "Ctrl+Click takes the region's own Ctrl+Click view");
        assert_eq!(pressed_view(&slot, "open".to_owned(), Modifiers::CTRL_SHIFT), "open", "a held set of keys the region names no action for acts as a click, never as one of its keys alone");
    }

    #[test]
    fn a_wheel_goes_to_the_list_under_the_pointer_and_a_click_to_the_art_above_it() {
        let mut button = region("root.row/button", [10.0, 10.0, 20.0, 10.0]);
        button.tooltip = Some(GameWindowTooltip { title: "Row".to_owned(), body: None, detail: None, missing: Vec::new() });
        let mut scroll = region("root.list", [0.0, 0.0, 100.0, 100.0]);
        scroll.scroll = Some(list("root.list", GameWindowScrollControl::List, 0.0));
        scroll.passthrough = true;
        let other = region("root.other", [200.0, 0.0, 10.0, 10.0]);
        let regions = [button, scroll, other];
        assert_eq!(region_at(&regions, [15.0, 15.0], false), Some(0), "a click reaches the row, not the list it sits in");
        assert_eq!(region_at(&regions, [15.0, 15.0], true), Some(1), "a wheel scrolls the list under the pointer");
        assert_eq!(region_at(&regions, [150.0, 5.0], true), None, "a list beside another is never scrolled by it");
        assert_eq!(hovered(&regions, Some([15.0, 15.0])), Some(0), "a region with hover text is hovered");
        assert_eq!(hovered(&regions, Some([205.0, 5.0])), None, "one with neither hover text nor a preview is not");
        let mut entry = region("root.entry", [300.0, 0.0, 10.0, 10.0]);
        entry.view = Some("fitted".to_owned());
        entry.preview = Some("previewed".to_owned());
        let entries = [entry];
        assert_eq!(hovered(&entries, Some([305.0, 5.0])), Some(0), "a picker entry that previews its choice is hovered though it has no hover text");
        assert_eq!(wanted_preview(&entries, Some(0), false).as_deref(), Some("previewed"), "a hovered entry asks for its preview");
        assert_eq!(wanted_preview(&entries, Some(0), true), None, "after a click, the picture still on screen belongs to the view before it, so its entries preview nothing until the new view arrives");
    }

    #[test]
    fn an_alpha_mask_lets_a_click_through_the_transparent_corner() {
        let mut shaped = region("root.shield", [10.0, 10.0, 4.0, 2.0]);
        let bits = [0b0000_0001u8, 0b0000_0000];
        shaped.alpha_mask = Some(RegionAlphaMask { width: 4, height: 2, bits_base64: games::encode_base64(&bits) });
        assert!(covers(&shaped, [10.5, 10.5]));
        assert!(!covers(&shaped, [11.5, 10.5]));
        assert!(!covers(&shaped, [10.5, 11.5]));
        let mut clipped = region("root.cut", [0.0, 0.0, 10.0, 10.0]);
        clipped.clip = Some([0.0, 0.0, 5.0, 10.0]);
        assert!(covers(&clipped, [4.0, 4.0]) && !covers(&clipped, [6.0, 4.0]));
    }

    #[test]
    fn list_positions_are_clamped_and_paged_by_the_rows_the_list_shows() {
        let at = list("root.list", GameWindowScrollControl::List, 95.0);
        assert_eq!(scrolled(&at, 10.0), 100.0);
        assert_eq!(scrolled(&at, -200.0), 0.0);
        assert_eq!(page(&at), 30.0);
    }

    fn opening(endpoint: &str, subject: &str, shown: &Bound) -> Opening {
        Opening {
            endpoint: endpoint.to_owned(),
            subject: subject.to_owned(),
            title: subject.to_owned(),
            from: Origin::Chrome,
            source: None,
            size: (400.0, 300.0),
            fit: Fit::Centred,
            shown: shown.clone(),
            hour: 10,
            stamp: 0,
            parent: None,
            pauses: false,
            playing: false,
            clock: Default::default(),
        }
    }

    #[test]
    fn a_second_window_of_one_kind_takes_the_first_ones_place_and_closes_it() {
        let shown = Bound { recording: RecordingId("campaign".to_owned()), revision: "rev-1".to_owned(), branch: 1 };
        let mut details = Details::default();
        let _ = details.step(DetailsEvent::Viewport(Area::new(0.0, 0.0, 1600.0, 900.0)));
        let _ = details.step(DetailsEvent::Shown(Some(shown.clone())));
        let _ = details.step(DetailsEvent::Open(opening("game:designer", "design:1", &shown)));
        let first = details.top().unwrap().id;
        let _ = details.step(DetailsEvent::Drag { id: first, dx: -300.0, dy: -100.0 });
        let moved = details.window(first).unwrap().rect;
        let _ = details.step(DetailsEvent::Open(opening("game:organisation", "mio:3", &shown)));
        let _ = details.step(DetailsEvent::Open(opening("game:designer", "design:2", &shown)));
        let second = details.top().unwrap().id;
        let is_game = |endpoint: &str| endpoint.starts_with("game:");
        let handed = handovers(&details, is_game);
        assert_eq!(handed.len(), 1, "only the same kind hands over: {handed:?}");
        let (old, new, (dx, dy)) = handed[0];
        assert_eq!((old, new), (first, second));
        let _ = details.step(DetailsEvent::Close(old));
        let _ = details.step(DetailsEvent::Drag { id: new, dx, dy });
        assert_eq!(details.window(second).unwrap().rect, moved, "the new window opens where the old one was left");
        assert!(details.window(first).is_none());
        assert!(handovers(&details, is_game).is_empty());
    }

    #[test]
    fn the_game_windows_are_registered_the_reader_windows_read_through_the_reader_and_the_event_window_reads_its_row() {
        for endpoint in ENDPOINTS {
            assert!(kind(endpoint).is_some() && crate::details::spec(endpoint).is_some(), "{endpoint} is registered");
        }
        let asked = Asked { kind: DESIGNER.to_owned(), subject: "design:7".to_owned(), recording: "campaign".to_owned(), revision: "rev-1".to_owned(), branch: 1, hour: 10 };
        let reading = Reading { asked: &asked, frames: None, definitions: None };
        for endpoint in [DESIGNER, ORGANISATION, DIVISION] {
            let read = (kind(endpoint).unwrap().read)(&reading, &AtomicBool::new(false));
            assert!(matches!(&read, Err(GameWindowError::Refused(why)) if why == NO_FRAMES), "{endpoint} without the reader is refused by name");
        }
        let unread = (kind(EVENT).unwrap().read)(&reading, &AtomicBool::new(false));
        assert!(matches!(&unread, Err(GameWindowError::Refused(why)) if why == NO_EVENT), "an event window refuses a subject that names no recorded event");
        let row = native_politics::feed_view::EventShown {
            news: false,
            offered: true,
            title: Ok("Front of Steel".to_owned()),
            description: Err("The window's description was not recorded".to_owned()),
            picture: Ok("GFX_report_event_generic_factory".to_owned()),
            options: vec![(Ok("Hold the line".to_owned()), false), (Ok("Fall back".to_owned()), true)],
            options_note: None,
            seen: Vec::new(),
        };
        let asked_row = Asked { kind: EVENT.to_owned(), subject: row.subject(), ..asked.clone() };
        let facts = (kind(EVENT).unwrap().read)(&Reading { asked: &asked_row, frames: None, definitions: None }, &AtomicBool::new(false)).expect("an event window draws its row's own content without the reader");
        let shown = facts.get::<games::event_window::Shown>().expect("the event window's facts");
        assert_eq!((shown.offered, &shown.title, &shown.description, &shown.picture, &shown.options), (row.offered, &row.title, &row.description, &row.picture, &row.options), "the row's content, missing parts and chosen option arrive unchanged");
        assert!(Held::new("design:7".to_owned(), 10, false).frames().is_none(), "a window holds the reader's frames only once the shell hands them over");
        assert_eq!(native_production::designs_view::SUBJECT, games::equipment_designer::SUBJECT, "a design row names the designer's subject");
        assert_eq!(native_production::organisations_view::SUBJECT, games::industrial_organisation::SUBJECT, "an organisation row names the organisation window's subject");
        assert_eq!(native_land::template_view::SUBJECT, games::division_designer::SUBJECT, "a template row names the division designer's subject");
        let template = native_land::template_view::TemplateShown { template: 41, hour: 10, stats: vec![("soft-attack".to_owned(), Ok("13.8".to_owned())), ("hp".to_owned(), Err("The recording holds no designer stats".to_owned()))] };
        let round = native_land::template_view::TemplateShown::of(&template.subject()).expect("a template row's subject reads back");
        assert_eq!((round.template, round.hour, &round.stats), (41, 10, &template.stats), "the template, the hour and every stat with its missing reason arrive unchanged");
        assert!(native_land::template_view::TemplateShown::of("template:").is_none(), "a subject that names no template reads as none, which the window refuses by name");
        assert!(crate::details::withheld(true).is_empty(), "a new-format recording offers every row's window");
        assert_eq!(crate::details::withheld(false), ENDPOINTS, "an older-format recording offers no game window from a row");
        assert!(ENDPOINTS.iter().all(|endpoint| crate::details::withheld_from_rows(false).contains(endpoint)), "an older-format recording offers no game window from a row");
    }

    fn asking(epoch: u64, naming: bool) -> Asking {
        Asking { epoch, hour: 10, scale: 1.0, cancel: Arc::new(AtomicBool::new(false)), naming }
    }

    #[test]
    fn a_hovered_tooltip_waits_the_games_show_delay_which_moving_between_regions_never_restarts() {
        let timing = [0.5, 1.0, 0.1];
        let start = dashboard_base::stamps::start();
        let at = |seconds: f32| start + Duration::from_secs_f32(seconds);
        let (funds, cost) = ([0.0, 0.0, 10.0, 10.0], [20.0, 0.0, 10.0, 10.0]);
        let mut clock = TipClock::default();
        assert_eq!(clock.step(Some((3, "Funds", funds, [5.0, 5.0])), at(0.0), timing), None, "nothing shows before TOOLTIP_SHOW_DELAY");
        assert!(clock.due(at(0.0), timing).is_some_and(|due| due <= Duration::from_secs_f32(0.51)), "the host is woken when the delay ends");
        assert_eq!(clock.step(Some((4, "Cost", cost, [25.0, 5.0])), at(0.3), timing), None, "a region reached during the delay waits for it too");
        assert_eq!(clock.step(Some((4, "Cost", cost, [25.0, 5.0])), at(0.6), timing), Some(4), "moving to another region keeps the delay that started on the first");
        assert_eq!(clock.step(Some((3, "Funds", funds, [5.0, 5.0])), at(0.7), timing), Some(3), "a shown tooltip changes to the next region at once");
        assert_eq!(clock.point(), Some([5.0, 5.0]));
        assert_eq!(clock.step(None, at(0.75), timing), Some(3), "it stays for TOOLTIP_HIDE_DELAY after the pointer leaves");
        assert_eq!(clock.step(None, at(0.9), timing), None);
        assert_eq!(clock.step(Some((3, "Funds", funds, [5.0, 5.0])), at(1.0), timing), None, "coming back waits the delay again");
    }

    #[test]
    fn a_reply_for_a_replaced_view_is_rejected_and_the_newest_is_asked_for() {
        let id = DetailId(1);
        let mut held = Held::new("design:1".to_owned(), 10, false);
        assert_eq!(held.wanted(1.0), Some((0, 10, 1.0, None)));
        held.asked = Some(asking(0, false));
        assert_eq!(held.wanted(1.0), None, "one compose in flight per window");
        let mut games = Games::with_kinds(KINDS);
        games.held.insert(id, held);
        let reply = |epoch: u64, why: &str| Reply { id, epoch, hour: 10, scale: 1.0, result: Err(GameWindowError::refused(why)) };
        let unheld = Arc::new(unheld::Unheld::default());
        let _entered = unheld.enter();
        assert!(games.composed(reply(0, "Hour 10 is not recorded on this branch")));
        assert_eq!(games.get(id).unwrap().note(), Some(crate::missing::BLANK_VALUE), "a refused window shows a dash");
        assert_eq!(
            unheld.groups(),
            [unheld::Group { cause: None, reason: "Hour 10 is not recorded on this branch".into(), data: vec![("Game Window".into(), Some(10))] }],
            "the refusal is named to the recording's details"
        );
        let refused = "Hour 10 is not recorded on this branch".to_owned();
        assert_eq!(games.get(id).unwrap().wanted(1.0), Some((0, 10, 1.0, Some(refused.clone()))), "a refused hour asks only for the game's popup naming the refusal");
        assert_eq!(games.get(id).unwrap().unnamed(), None, "until the popup answers, nothing is drawn");
        games.get_mut(id).unwrap().asked = Some(asking(0, true));
        assert!(games.composed(reply(0, "The interface declares no default_info_popup_window")));
        assert_eq!(games.get(id).unwrap().wanted(1.0), None, "a refused hour is not asked again, nor its popup");
        assert_eq!(games.get(id).unwrap().unnamed(), Some(refused.as_str()), "a refusal the game's art cannot name is still named, in text");
        assert!(games.get(id).unwrap().own_close(), "and only that window keeps a close of its own");
        assert!(!games.composed(reply(0, "again")), "a second reply for the same job is not taken");
        let held = games.get_mut(id).unwrap();
        assert!(held.show_view("policy"));
        assert_eq!(held.wanted(1.0), Some((1, 10, 1.0, None)));
        held.asked = Some(asking(1, false));
        assert!(held.show_view("traits"));
        assert!(games.composed(reply(1, "a reply for the policy tab")));
        assert_eq!(games.get(id).unwrap().note(), Some(crate::missing::BLANK_VALUE), "a reply for a replaced tab is rejected");
        assert_eq!(games.get(id).unwrap().wanted(1.0), Some((2, 10, 1.0, None)), "and the newest view is asked for");
        assert_eq!(unheld.len(), 1, "a rejected reply names nothing: {:?}", unheld.groups());
        let held = games.get_mut(id).unwrap();
        held.preview = Some("previewed".to_owned());
        assert_eq!(held.asked_view().as_deref(), Some("previewed"), "while a picker entry is hovered its preview is asked for");
        assert!(held.show_view("fitted"));
        assert_eq!(held.asked_view().as_deref(), Some("fitted"), "a click asks for the view it leads to and ends the preview");
    }

    #[test]
    fn a_panel_sits_on_whole_pixels_and_a_region_is_hit_where_it_is_drawn() {
        let body = Rect::new(0.0, 40.0, 1001.0, 700.0);
        let scale = 1.25;
        let [ox, oy] = panel_origin(body, [400, 300], scale);
        assert_eq!([ox, oy], [251.0, 40.0], "the panel's origin is a whole device pixel, so its art and its regions share it");
        let button = region("root.button", [10.0, 20.0, 30.0, 12.0]);
        let drawn = [ox + 25.0 * scale, oy + 26.0 * scale];
        assert!(covers(&button, [(drawn[0] - ox) / scale, (drawn[1] - oy) / scale]));
        assert!(!covers(&button, [(ox - 1.0 - ox) / scale, (drawn[1] - oy) / scale]));
        assert!(fit([2000, 300], body, scale) < scale, "a game window wider than its body is drawn smaller, never cut");
        assert_eq!(fit([400, 300], body, scale), scale);
        let opened = Area::new(100.0, 100.0, 620.0, 660.0);
        assert_eq!(snug([580, 370], opened, Some(Area::new(0.0, 0.0, 1440.0, 900.0))), Some(Area::new(120.0, 245.0, 580.0, 370.0)), "the window shrinks to its game window about its centre");
        assert_eq!(snug([580, 370], Area::new(120.0, 245.0, 580.0, 370.0), None), None, "a window already the game window's size is left where it was dragged");
        assert_eq!(snug([1000, 800], opened, Some(Area::new(0.0, 0.0, 800.0, 400.0))), Some(Area::new(160.0, 230.0, 500.0, 400.0)), "a game window larger than the view keeps its shape and fits");
    }
}
