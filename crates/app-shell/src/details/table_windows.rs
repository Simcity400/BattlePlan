use std::sync::Arc;

use app_state::details::{DetailId, Details, Window};
use scene_marks::{Key, Rect, TextMeasure};
use scene_render::{Renderer, WidgetId};
use scene_style::{ChromeStyle, Tokens};
use widget_core::ArtAtlas;

use super::Census;
use super::production::{self, ProductionDetails};
use super::reading::{Handle, Missing};
use super::research::{self, ResearchWindows};
use crate::headless::draw::PixelClip;

pub enum Job {
    Research(research::WantedData),
    Production(production::Wanted),
}

pub enum Delivered {
    Research { id: DetailId, result: Result<research::Data, Missing> },
    Produced { id: DetailId, seq: u64, result: Result<production::ProducedRead, Missing> },
    Line { id: DetailId, seq: u64, result: Result<game_model::production_detail::LineBreakdownInputs, Missing> },
}

impl Job {
    pub fn run(self) -> Delivered {
        match self {
            Job::Research(want) => Delivered::Research { id: want.id, result: research::read(&want.handle, want.kind, &want.subject, want.hour) },
            Job::Production(production::Wanted::Produced { id, seq, subject, hour, measure, from_hour, handle }) => {
                Delivered::Produced { id, seq, result: production::read_produced_detail(&handle, &subject, hour, measure, from_hour) }
            }
            Job::Production(production::Wanted::Line { id, seq, subject, hour, handle }) => Delivered::Line { id, seq, result: production::read_line_detail(&handle, &subject, hour) },
        }
    }

    pub fn refusal(&self) -> impl FnOnce(String) -> Delivered + Send + 'static {
        let (id, seq, line) = match self {
            Job::Research(want) => (want.id, None, false),
            Job::Production(production::Wanted::Produced { id, seq, .. }) => (*id, Some(*seq), false),
            Job::Production(production::Wanted::Line { id, seq, .. }) => (*id, Some(*seq), true),
        };
        move |why| {
            let missing = Missing::Refused(why);
            match (seq, line) {
                (None, _) => Delivered::Research { id, result: Err(missing) },
                (Some(seq), false) => Delivered::Produced { id, seq, result: Err(missing) },
                (Some(seq), true) => Delivered::Line { id, seq, result: Err(missing) },
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    Raise,
    Close,
    Escape,
    ToChrome,
    Home,
    Grab,
    Release,
    Drag { dx: f32, dy: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pressed {
    Research(research::Hit),
    Production(production::Hit),
}

#[derive(Default)]
pub struct TableWindows {
    research: ResearchWindows,
    production: ProductionDetails,
    pressed: Option<(DetailId, Pressed)>,
}

pub fn handles(endpoint: &str) -> bool {
    research::kind(endpoint).is_some() || production::is_production(endpoint)
}

pub fn title(endpoint: &str) -> Option<&'static str> {
    research::kind(endpoint).map(research::title).or_else(|| production::title_for(endpoint))
}

impl TableWindows {
    pub fn has(&self, id: DetailId) -> bool {
        self.research.has(id) || self.production.has(id)
    }

    pub fn research(&self) -> &ResearchWindows {
        &self.research
    }

    pub fn production(&self) -> &ProductionDetails {
        &self.production
    }

    pub fn follow(&mut self, details: &Details, renderer: &mut Renderer, handle: &dyn Fn(&Window) -> Option<Handle>) -> Vec<Job> {
        let mut jobs: Vec<Job> = self.research.follow(details, renderer, handle).into_iter().map(Job::Research).collect();
        jobs.extend(self.production.follow(details, renderer, handle).into_iter().map(Job::Production));
        jobs
    }

    pub fn delivered(&mut self, delivered: Delivered) {
        match delivered {
            Delivered::Research { id, result } => self.research.loaded(id, result),
            Delivered::Produced { id, seq, result } => self.production.deliver_produced(id, seq, result),
            Delivered::Line { id, seq, result } => self.production.deliver_line(id, seq, result),
        }
    }

    pub fn wanted_art(&self) -> Vec<Arc<str>> {
        self.research.wanted_art()
    }

    #[expect(clippy::too_many_arguments, reason = "one pass over every window that reads tables at its hour: state, viewport, renderer, tokens, chrome, text and art")]
    pub fn sync(&mut self, details: &Details, viewport: Rect, renderer: &mut Renderer, tokens: &Tokens, chrome: &ChromeStyle, text: &dyn TextMeasure, art: &dyn ArtAtlas, ppp: f32, revision: u64) -> Result<(), String> {
        self.research.sync(details, viewport, renderer, tokens, text, art, ppp, revision)?;
        self.production.sync(details, viewport, renderer, tokens, chrome, text, ppp, revision)
    }

    pub fn order(&self, details: &Details, size: [u32; 2]) -> Vec<(DetailId, WidgetId, PixelClip)> {
        let mut order = self.research.order(details, size);
        order.extend(self.production.order(details, size));
        order
    }

    pub fn at(&self, details: &Details, px: [f32; 2]) -> Option<(usize, DetailId)> {
        let research = self.research.at(details, px).map(|(index, id, _)| (index, id));
        let production = self.production.at(details, px).map(|(index, id, _)| (index, id));
        research.into_iter().chain(production).max_by_key(|(index, _)| *index)
    }

    fn hit(&self, details: &Details, id: DetailId, px: [f32; 2]) -> Option<Pressed> {
        if self.research.has(id) {
            return self.research.at(details, px).filter(|(_, over, _)| *over == id).map(|(_, _, hit)| Pressed::Research(hit));
        }
        self.production.at(details, px).filter(|(_, over, _)| *over == id).map(|(_, _, hit)| Pressed::Production(hit))
    }

    pub fn activate(&mut self, id: DetailId, key: Key) -> Option<Vec<Effect>> {
        let hit = match self.research.hit_of(id, key) {
            Some(hit) => Pressed::Research(hit),
            None => Pressed::Production(self.production.hit_of(id, key)?),
        };
        Some(self.press(id, hit))
    }

    fn press(&mut self, id: DetailId, hit: Pressed) -> Vec<Effect> {
        match hit {
            Pressed::Research(research::Hit::Close) | Pressed::Production(production::Hit::Close) => vec![Effect::Close],
            Pressed::Research(_) => Vec::new(),
            Pressed::Production(hit) => {
                self.production.press(id, hit);
                Vec::new()
            }
        }
    }

    fn pressable(hit: Pressed) -> bool {
        !matches!(hit, Pressed::Research(research::Hit::Title | research::Hit::Body) | Pressed::Production(production::Hit::Title | production::Hit::Body))
    }

    fn scroll_by(&mut self, id: DetailId, by: f32) {
        if self.research.has(id) {
            self.research.scroll_by(id, by);
        } else {
            self.production.scroll_by(id, by);
        }
    }

    fn scroll_to(&mut self, id: DetailId, to: f32) {
        if self.research.has(id) {
            self.research.scroll_to(id, to);
        } else {
            self.production.scroll_to(id, to);
        }
    }

    pub fn input(&mut self, details: &Details, id: DetailId, event: &egui::Event, ppp: f32, step: f32, dragging: Option<egui::Pos2>) -> Vec<Effect> {
        let px = |at: egui::Pos2| [at.x * ppp, at.y * ppp];
        match event {
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } => {
                let hit = self.hit(details, id, px(*pos));
                self.pressed = hit.map(|hit| (id, hit));
                let mut effects = vec![Effect::Raise];
                if matches!(hit, Some(Pressed::Research(research::Hit::Title) | Pressed::Production(production::Hit::Title))) {
                    effects.push(Effect::Grab);
                }
                effects
            }
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, .. } => {
                let hit = self.hit(details, id, px(*pos));
                let mut effects = vec![Effect::Release];
                if let Some((pressed, at)) = self.pressed.take()
                    && pressed == id
                    && hit == Some(at)
                    && Self::pressable(at)
                {
                    effects.extend(self.press(id, at));
                }
                effects
            }
            egui::Event::PointerMoved(at) => match dragging {
                Some(from) => vec![Effect::Drag { dx: at.x - from.x, dy: at.y - from.y }],
                None => Vec::new(),
            },
            egui::Event::MouseWheel { unit, delta, .. } => {
                let by = match unit {
                    egui::MouseWheelUnit::Point => -delta.y * ppp,
                    egui::MouseWheelUnit::Line => -delta.y * step,
                    egui::MouseWheelUnit::Page => -delta.y * details.window(id).map_or(step, |window| window.rect.h * ppp),
                };
                self.scroll_by(id, by);
                Vec::new()
            }
            egui::Event::Key { key, pressed: true, modifiers, .. } => self.key(details, id, *key, *modifiers, ppp, step),
            _ => Vec::new(),
        }
    }

    fn key(&mut self, details: &Details, id: DetailId, key: egui::Key, modifiers: egui::Modifiers, ppp: f32, step: f32) -> Vec<Effect> {
        use egui::Key;
        let nudge = app_state::details::NUDGE;
        match key {
            Key::Escape => vec![Effect::Escape],
            Key::Tab => {
                let inside = if self.research.has(id) { self.research.focus_next(id, modifiers.shift) } else { self.production.focus_next(id, modifiers.shift) };
                if inside { Vec::new() } else { vec![Effect::ToChrome] }
            }
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown if modifiers.ctrl => {
                let (dx, dy) = match key {
                    Key::ArrowLeft => (-nudge, 0.0),
                    Key::ArrowRight => (nudge, 0.0),
                    Key::ArrowUp => (0.0, -nudge),
                    _ => (0.0, nudge),
                };
                vec![Effect::Drag { dx, dy }]
            }
            Key::Home if modifiers.ctrl => vec![Effect::Home],
            Key::ArrowDown | Key::ArrowUp => {
                let down = key == Key::ArrowDown;
                if !(self.production.has(id) && self.production.step_row(id, if down { 1 } else { -1 }, step)) {
                    self.scroll_by(id, if down { step } else { -step });
                }
                Vec::new()
            }
            Key::PageDown | Key::PageUp => {
                let page = details.window(id).map_or(step, |window| window.rect.h * ppp - step);
                self.scroll_by(id, if key == Key::PageDown { page } else { -page });
                Vec::new()
            }
            Key::Home => {
                self.scroll_to(id, 0.0);
                Vec::new()
            }
            Key::End => {
                self.scroll_by(id, f32::MAX / 4.0);
                Vec::new()
            }
            Key::Enter | Key::Space => {
                let focused = if self.research.has(id) { self.research.focused(id).map(Pressed::Research) } else { self.production.focused(id).map(Pressed::Production) };
                match focused.filter(|hit| Self::pressable(*hit)) {
                    Some(hit) => self.press(id, hit),
                    None => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }

    pub fn access(&self, details: &Details, ppp: f32) -> Vec<crate::access::Window> {
        let mut windows = self.research.access(details, ppp);
        windows.extend(self.production.access(details, ppp));
        windows
    }

    pub fn census(&self) -> Census {
        let (research, production) = (self.research.census(), self.production.census());
        Census {
            windows: research.windows + production.windows,
            targets: research.targets + production.targets,
            gpu_bytes: research.gpu_bytes + production.gpu_bytes,
            cpu_bytes: research.cpu_bytes + production.cpu_bytes,
        }
    }

    pub fn forget(&mut self) {
        self.research.forget();
        self.production.forget();
    }

    pub fn drop_all(&mut self, renderer: &mut Renderer) {
        self.research.drop_all(renderer);
        self.production.drop_all(renderer);
    }
}
