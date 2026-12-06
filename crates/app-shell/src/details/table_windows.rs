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
            Job::Research(want) => Delivered::Research { id: want.id, result: research::read(want.handle.as_deref(), want.kind, &want.subject, want.hour) },
            Job::Production(production::Wanted::Produced { id, seq, subject, hour, measure, from_hour, handle }) => {
                Delivered::Produced { id, seq, result: production::read_produced_detail(handle.as_deref(), &subject, hour, measure, from_hour) }
            }
            Job::Production(production::Wanted::Line { id, seq, subject, hour, handle }) => Delivered::Line { id, seq, result: production::read_line_detail(handle.as_deref(), &subject, hour) },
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

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Raise,
    Close,
    Escape,
    ToChrome,
    Home,
    Grab,
    Release,
    Drag { dx: f32, dy: f32 },
    Open { from: Key, link: super::projects::Link },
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

    pub fn handle(&self, id: DetailId) -> Option<&Arc<Handle>> {
        self.research.get(id).and_then(research::Held::handle).or_else(|| self.production.handle(id))
    }

    pub fn research(&self) -> &ResearchWindows {
        &self.research
    }

    pub fn production(&self) -> &ProductionDetails {
        &self.production
    }

    pub fn follow(&mut self, details: &Details, retired: &mut Vec<WidgetId>, handle: &dyn Fn(&Window) -> Option<Handle>) -> Vec<Job> {
        let mut jobs: Vec<Job> = self.research.follow(details, retired, handle).into_iter().map(Job::Research).collect();
        jobs.extend(self.production.follow(details, retired, handle).into_iter().map(Job::Production));
        jobs
    }

    pub fn delivered(&mut self, delivered: Delivered) {
        match delivered {
            Delivered::Research { id, result } => self.research.loaded(id, result),
            Delivered::Produced { id, seq, result } => self.production.deliver_produced(id, seq, result),
            Delivered::Line { id, seq, result } => self.production.deliver_line(id, seq, result),
        }
    }

    pub fn wanted_art(&self) -> Vec<(Arc<str>, scene_marks::ArtSize)> {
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
            Pressed::Research(hit @ research::Hit::Link(at)) => self.research.link(id, at).map(|link| vec![Effect::Open { from: research::key(hit), link: link.clone() }]).unwrap_or_default(),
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

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use app_state::Machine;
    use app_state::details::{Area, DetailsEvent, Opening, Origin, Shown};
    use app_state::session::{Joins, RecordingId};
    use dashboard_engine::live::{Ask, Generation};
    use native_production::lines::LINES;
    use native_research::doctrine::{COL_BANK, COL_DAILY, COL_EFFECTIVE_DAILY, COL_MASTERY, COL_SUB_NAME, COL_UNLOCKED};
    use native_research::slots::{COL_BANKED_DAYS, COL_DAYS_LEFT, COL_PROGRESS, COL_TOKEN, SLOTS};
    use widget_core::TextValue;
    use widget_core::model::{Cell, RowKey};

    use super::*;

    const SLOT: &str = "ZZA#7/s/0";
    const TRACK: &str = "ZZA#7/f/0/t/0";
    const LINE: &str = "ZZA#7/9001";
    const COUNTRY: &str = "ZZA#7";
    const HOURS: [i32; 5] = [1, 23, 30, 49, 71];

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn folder(name: &str) -> Folder {
        let folder = Folder(std::env::temp_dir().join(format!("bp-{name}-{}", std::process::id())));
        std::fs::create_dir_all(&folder.0).unwrap();
        folder
    }

    fn written(folder: &Path, native: bool) -> PathBuf {
        let path = folder.join(if native { "native.battleplan" } else { "old.battleplan" });
        dashboard_base::test_fixtures::bakeable_details_recording(&path, dashboard_core::test_fixtures::CAMPAIGN, native);
        path
    }

    fn opened(folder: &Path) -> crate::native::Opened {
        let path = written(folder, true);
        crate::native::Native::open(&path, crate::native::campaign(&path).unwrap(), &Joins::new()).unwrap()
    }

    fn opening(endpoint: &str, subject: &str, hour: i32, shown: &Shown) -> Opening {
        let spec = crate::details::spec(endpoint).unwrap();
        Opening { endpoint: endpoint.to_owned(), subject: subject.to_owned(), title: subject.to_owned(), from: Origin::Chrome, source: None, size: spec.size, fit: spec.fit, shown: shown.clone(), hour, stamp: 1, parent: None, pauses: false, playing: false }
    }

    fn cell(state: &dataset::State, key: &str, column: &str) -> Option<Cell> {
        let at = state.table.position(&RowKey::from(key))?;
        Some(state.table.cell(at, state.table.column(column)?).clone())
    }

    fn units(state: &dataset::State, key: &str, column: &str, scale: u8) -> Option<i64> {
        let fixed = cell(state, key, column)?.value()?.measured()?;
        let units = match fixed.scale().cmp(&scale) {
            std::cmp::Ordering::Equal => fixed.units(),
            std::cmp::Ordering::Less => fixed.units() * 10_i128.pow(u32::from(scale - fixed.scale())),
            std::cmp::Ordering::Greater => fixed.units() / 10_i128.pow(u32::from(fixed.scale() - scale)),
        };
        i64::try_from(units).ok()
    }

    fn known(state: &dataset::State, key: &str, column: &str) -> Option<String> {
        match cell(state, key, column)?.text()? {
            TextValue::Known(text) | TextValue::Partial { text, .. } => Some(text.as_str().to_owned()),
            _ => None,
        }
    }

    #[test]
    fn each_window_asks_the_reader_once_for_its_first_picture_and_leaves_no_interest_when_closed() {
        let held = folder("detail-asks");
        let opened = opened(&held.0);
        let branch = opened.recording.branches[0].id;
        let live = opened.native.live(branch).unwrap();
        let before = opened.native.reader().interest_held();
        let shown = Shown { recording: RecordingId("campaign".to_owned()), revision: "r".to_owned(), branch };
        for (endpoint, subject) in [(research::SLOT, SLOT), (research::DOCTRINE, TRACK), (production::LINE, LINE), (production::PRODUCED, COUNTRY)] {
            let mut details = Details::default();
            let _ = details.step(DetailsEvent::Viewport(Area::new(0.0, 0.0, 1600.0, 900.0)));
            let _ = details.step(DetailsEvent::Shown(Some(shown.clone())));
            let _ = details.step(DetailsEvent::Open(opening(endpoint, subject, 30, &shown)));
            let id = details.top().unwrap().id;
            let mut windows = TableWindows::default();
            let handle = |_: &Window| Handle::over(&live);
            let jobs = windows.follow(&details, &mut Vec::new(), &handle);
            assert_eq!(jobs.len(), 1, "{endpoint}: one ask for the first picture");
            for job in jobs {
                windows.delivered(job.run());
            }
            let counts = windows.handle(id).unwrap().counts();
            assert_eq!(counts.batches, 1, "{endpoint}: the first picture is one batch at the hour through the reader: a stateless chain form needs no hour before");
            assert!(opened.native.reader().interest_held().len() > before.len(), "{endpoint}: an open window declares its own tables");
            let rows = windows.handle(id).unwrap().row_batches();
            assert_eq!(rows, u64::from(endpoint == research::SLOT), "{endpoint}: the slot window's technology effects are one batch of the hour's recorded rows; no other window reads rows");
            assert!(windows.follow(&details, &mut Vec::new(), &handle).is_empty(), "{endpoint}: nothing is asked again for the same hour");
            assert_eq!(windows.handle(id).unwrap().counts(), counts, "{endpoint}: a repaint reads nothing");
            assert_eq!(windows.handle(id).unwrap().row_batches(), rows, "{endpoint}: a repaint reads no rows");
            let _ = details.step(DetailsEvent::Close(id));
            let _ = windows.follow(&details, &mut Vec::new(), &handle);
            assert!(!windows.has(id), "{endpoint}: a closed window is dropped");
            assert_eq!(opened.native.reader().interest_held(), before, "{endpoint}: a closed window leaves no interest");
        }
        assert_eq!(crate::details::withheld_from_rows(false), crate::details::NATIVE_ONLY, "an older-format recording offers none of these windows from a row");
        assert!(crate::details::withheld_from_rows(true).is_empty(), "a new-format recording offers every row's window");
        assert!(research::ENDPOINTS.into_iter().chain(production::ENDPOINTS).all(|endpoint| crate::details::NATIVE_ONLY.contains(&endpoint)));
    }

    #[test]
    fn every_value_a_window_shows_equals_the_dashboard_dataset_it_comes_from_on_the_older_format_at_a_spread_of_hours() {
        let held = folder("detail-dual");
        let opened = opened(&held.0);
        let handle = Handle::over(&opened.native.live(opened.recording.branches[0].id).unwrap()).unwrap();
        let old_path = written(&held.0, false);
        let cache = held.0.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let (recording, reader) = crate::io::open(&old_path, &cache, &Joins::new()).unwrap();
        let old = reader.live(recording.branches[0].id, &cache).unwrap();
        let ask = |instance: dataset::Instance, hour: i32| old.answer(&[Ask { instance, at: old.at(hour), sort: None, rows: None }], &Generation::new(0)).remove(0).map(|answer| answer.state);
        let on_reader = |instance: dataset::Instance, hour: i32| handle.read(&[instance], hour).remove(0).unwrap_or_else(|why| panic!("{hour}: the reader answers the dataset: {why:?}"));
        let (mut tracks, mut slots, mut lines) = (0, 0, 0);
        for hour in HOURS {
            let doctrine = ask(native_research::detail::doctrine::instance(), hour).unwrap_or_else(|why| panic!("{hour}: the older format answers the doctrine dataset: {why:?}"));
            match research::read(Some(&handle), research::Kind::Doctrine, TRACK, hour) {
                Ok(research::Data::Doctrine(detail)) => {
                    assert_eq!(detail.mastery_fixed5.ok(), units(&doctrine, TRACK, COL_MASTERY, 5), "{hour}: mastery");
                    assert_eq!(detail.bank_fixed5.ok(), units(&doctrine, TRACK, COL_BANK, 5), "{hour}: banked mastery");
                    assert_eq!(detail.daily_fixed5.ok(), units(&doctrine, TRACK, COL_DAILY, 5), "{hour}: daily gain of the units");
                    assert_eq!(detail.effective_daily_fixed5.ok(), units(&doctrine, TRACK, COL_EFFECTIVE_DAILY, 5), "{hour}: effective daily gain");
                    assert_eq!(detail.unlocked_count.ok().map(i64::from), units(&doctrine, TRACK, COL_UNLOCKED, 0), "{hour}: unlocked steps");
                    assert_eq!(detail.sub_name.as_ref().and_then(|name| name.display_text()).map(str::to_owned), known(&on_reader(native_research::detail::doctrine::instance(), hour), TRACK, COL_SUB_NAME), "{hour}: subdoctrine, as the reader names it");
                    tracks += 1;
                }
                other => panic!("{hour}: the doctrine window reads its track: {other:?}"),
            }
            let research_slots = ask(SLOTS.instance(SLOTS.defaults()), hour);
            match (research::read(Some(&handle), research::Kind::Slot, SLOT, hour), research_slots) {
                (Ok(research::Data::Slot(detail, _)), Ok(state)) => {
                    assert_eq!(detail.progress_percent_thousandths, units(&state, SLOT, COL_PROGRESS, 3), "{hour}: progress");
                    assert_eq!(detail.days_left_at_hour.map(i64::from), units(&state, SLOT, COL_DAYS_LEFT, 0), "{hour}: days left");
                    assert_eq!(detail.banked_days_raw, units(&state, SLOT, COL_BANKED_DAYS, 5), "{hour}: saved days");
                    assert_eq!(Some(detail.token.clone()), known(&state, SLOT, COL_TOKEN), "{hour}: technology");
                    slots += 1;
                }
                (Err(_), Ok(state)) => assert!(units(&state, SLOT, COL_PROGRESS, 3).is_none(), "{hour}: the slot window refuses only what the dashboard does not show"),
                (_, Err(why)) => panic!("{hour}: the older format answers research slots: {why:?}"),
                (Ok(other), _) => panic!("{hour}: the slot window read {other:?}"),
            }
            let production_lines = ask(LINES.instance(LINES.defaults()), hour).unwrap_or_else(|why| panic!("{hour}: the older format answers production lines: {why:?}"));
            if let Ok(line) = production::read_line_detail(Some(&handle), LINE, hour) {
                assert_eq!(Some(i64::from(line.run.active_factories)), units(&production_lines, LINE, "active", 0), "{hour}: active factories");
                assert_eq!(Some(i64::from(line.run.max_factories)), units(&production_lines, LINE, "max", 0), "{hour}: maximum factories");
                assert_eq!(Some((line.run.efficiency_raw + 16_384) >> 15), units(&production_lines, LINE, "efficiency", 0), "{hour}: the witnessed efficiency rounds to the row");
                assert_eq!(line.line_name, known(&on_reader(LINES.instance(LINES.defaults()), hour), LINE, dataset::NAME.key), "{hour}: design name, as the reader names it");
                lines += 1;
            }
            let _ = production::read_produced_detail(Some(&handle), COUNTRY, hour, game_model::production_detail::ProducedMeasure::Total, None);
        }
        assert_eq!(tracks, HOURS.len(), "the doctrine window was compared at every hour");
        assert!(slots > 0 && lines > 0, "the slot and line windows were compared: {slots} slots, {lines} lines");
    }
}
