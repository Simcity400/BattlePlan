use std::collections::BTreeMap;
use std::sync::Arc;

use app_state::details::{DetailId, Details, Fit};
use dashboard_live::{Ask, Generation, Live, Refusal, WindowAsk};
use dataset::log_read::Page;
use dataset::stream_replay::{HistoryReplay, Run};
use dataset::{Descriptor, State};
use views::series::Labels;
use views::{Beside, Side};
use widget_data::format::{FormatOptions, format_text, format_value};
use widget_data::model::Cell;
use widget_data::tooltip::{TipRow, TipValue, Tooltip};
use widget_data::TextValue;

use super::reading::Handle;
use super::{Spec, war_windows};

pub const FACTION: &str = war_windows::FACTION;

const SIZE: (f32, f32) = (400.0, 480.0);
pub(super) const NOWHERE: scene_marks::Rect = scene_marks::Rect::new(0.0, 0.0, 0.0, 0.0);

pub(crate) const SPEC: Spec = Spec { endpoint: FACTION, size: SIZE, fit: Fit::Anchored, pauses: false };

pub(crate) const NOT_IN_LOG: &str = "the occurrence is not in the log at this hour";
pub const NO_ROW: &str = "the row is not in the dataset at this hour";
pub(crate) const BAD_SUBJECT: &str = "the window's subject does not name a row";
pub const NO_READER: &str = "the recording is not open on a reader";
pub const NOT_HISTORY: &str = "the dataset did not answer a history window";

pub fn kind(endpoint: &str) -> Option<&'static str> {
    [FACTION, super::drill::NAVY].into_iter().find(|known| *known == endpoint)
}

pub fn hosted(endpoint: &str) -> bool {
    kind(endpoint).is_some() || super::projects::kind(endpoint).is_some()
}

pub fn title(endpoint: &str) -> Option<&'static str> {
    if super::projects::kind(endpoint).is_some() {
        return super::projects::title(endpoint);
    }
    match kind(endpoint)? {
        FACTION => Some("Faction"),
        other => super::drill::title(other),
    }
}

pub fn busy(title: &str, hour: i32) -> Tooltip {
    Tooltip::new(title, Some(hour), vec![TipRow::new("", TipValue::Pending)], NOWHERE)
}

pub(super) fn unread(label: &str, why: &str) -> TipRow {
    crate::missing::met(label, why, None);
    TipRow::new(label, TipValue::NotRecorded)
}

pub(super) fn refused(label: &str, _name: &str) -> TipRow {
    TipRow::new(label, TipValue::NotApplicable)
}

pub(super) fn heading(label: &str) -> TipRow {
    TipRow::new(label, TipValue::Text(String::new())).strong()
}

pub(super) fn indented(row: TipRow) -> TipRow {
    TipRow { indent: true, ..row }
}

fn refusal_text(refusal: &Refusal) -> String {
    match refusal {
        Refusal::Gap(gap) => format!("{}: {}", crate::missing::RECORDING_GAP, gap.reason),
        Refusal::Outside { first, last } => format!("outside the recorded hours {first} to {last}"),
        Refusal::Beyond { through } => format!("after the recorded hours through {through}"),
        Refusal::Refused { detail, .. } => detail.to_string(),
        Refusal::Cancelled => "cancelled".to_owned(),
        Refusal::Late | Refusal::Superseded => "late".to_owned(),
    }
}

pub trait Source {
    fn tables(&self, descriptors: &[&'static Descriptor], hour: i32) -> Vec<Result<Arc<State>, String>>;
    fn page(&self, descriptor: &'static Descriptor, hour: i32, offset: u64, filter: Option<&dataset::log::Filter>) -> Result<Page, String>;
    fn spans(&self, descriptor: &'static Descriptor, hour: i32) -> Result<Vec<Run>, String>;
    fn through(&self) -> Option<i32>;
}

impl Source for Live {
    fn tables(&self, descriptors: &[&'static Descriptor], hour: i32) -> Vec<Result<Arc<State>, String>> {
        let asks: Vec<Ask> = descriptors.iter().map(|descriptor| Ask { instance: descriptor.instance(descriptor.defaults()), at: self.at(hour) }).collect();
        self.answer(&asks, &Generation::new(0)).into_iter().map(|answer| answer.map(|answer| answer.state).map_err(|refusal| refusal_text(&refusal))).collect()
    }

    fn page(&self, descriptor: &'static Descriptor, hour: i32, offset: u64, filter: Option<&dataset::log::Filter>) -> Result<Page, String> {
        let log = views::LogAsk { offset: u32::try_from(offset).unwrap_or(u32::MAX), limit: 1, filter: filter.cloned(), shallow: false, feed_kinds: None, sift: Default::default() };
        let scope = views::Scope { trailing: None, px: 0, zoom: None, log: Some(log) };
        let ask = WindowAsk { instance: descriptor.instance(descriptor.defaults()), at: self.at(hour), scope };
        let answer = self.windows(&[ask], &Generation::new(0)).into_iter().next().ok_or_else(|| NOT_IN_LOG.to_owned())?;
        match answer.map_err(|refusal| refusal_text(&refusal))?.slice.window.base.clone() {
            views::window::Base::Log(page) => Ok(*page),
            _ => Err(NOT_IN_LOG.to_owned()),
        }
    }

    fn spans(&self, descriptor: &'static Descriptor, hour: i32) -> Result<Vec<Run>, String> {
        let scope = views::Scope { trailing: None, px: 0, zoom: None, log: None };
        let ask = WindowAsk { instance: descriptor.instance(descriptor.defaults()), at: self.at(hour), scope };
        let answer = self.windows(&[ask], &Generation::new(0)).into_iter().next().ok_or_else(|| NOT_HISTORY.to_owned())?.map_err(|refusal| refusal_text(&refusal))?;
        let window = &answer.slice.window;
        if !matches!(window.base, views::window::Base::History { .. }) {
            return Err(NOT_HISTORY.to_owned());
        }
        let mut replay = HistoryReplay::default();
        window.gains(None, hour, |gains| {
            for (_, gain) in gains {
                if let views::Gain::History { hour: at, records } = gain
                    && *at <= hour
                {
                    let _ = replay.hour(*at, records);
                }
            }
        });
        Ok(replay.shown(window.first).runs)
    }

    fn through(&self) -> Option<i32> {
        Some(self.frontier().through)
    }
}

impl Source for Handle {
    fn tables(&self, descriptors: &[&'static Descriptor], hour: i32) -> Vec<Result<Arc<State>, String>> {
        self.live().tables(descriptors, hour)
    }

    fn page(&self, descriptor: &'static Descriptor, hour: i32, offset: u64, filter: Option<&dataset::log::Filter>) -> Result<Page, String> {
        self.live().page(descriptor, hour, offset, filter)
    }

    fn spans(&self, descriptor: &'static Descriptor, hour: i32) -> Result<Vec<Run>, String> {
        self.live().spans(descriptor, hour)
    }

    fn through(&self) -> Option<i32> {
        self.live().through()
    }
}

pub fn read(source: &dyn Source, endpoint: &str, subject: &str, hour: i32) -> Tooltip {
    let title = title(endpoint).unwrap_or(endpoint);
    let made = match kind(endpoint) {
        Some(FACTION) => war_windows::faction(source, subject, hour),
        Some(_) => super::drill::read(source, subject, hour),
        None => Err(BAD_SUBJECT.to_owned()),
    };
    made.unwrap_or_else(|why_not| missing(title, hour, &why_not))
}

pub fn missing(title: &str, hour: i32, reason: &str) -> Tooltip {
    let _ = reason;
    Tooltip::new(title, Some(hour), vec![TipRow::new(crate::missing::BLANK_VALUE, TipValue::Text(String::new()))], NOWHERE)
}

const OPTIONS_SHOWN: FormatOptions<'static> = FormatOptions { figure: None, compact: false };

pub(super) fn shown(cell: &Cell, format: &widget_data::Format, unit: Option<&str>) -> TipValue {
    match cell {
        Cell::Value(value) => format_value(value, format, &OPTIONS_SHOWN).map_or_else(|_| TipValue::NotRecorded, |formatted| TipValue::of(&formatted).unit(unit)),
        Cell::Text(text) => TipValue::of(&format_text(text, &OPTIONS_SHOWN)),
        Cell::Int(n) => TipValue::Figure(n.to_string()),
        _ => TipValue::NotRecorded,
    }
}

pub(super) fn text_of(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Text(TextValue::Known(text) | TextValue::Partial { text, .. }) => Some(text.as_str().to_owned()),
        _ => None,
    }
}

pub(super) fn labels_of(state: Result<Arc<State>, String>) -> Labels {
    let side = match state {
        Ok(state) => Side::Read(state),
        Err(why_not) => Side::Without(why_not.into()),
    };
    let read = views::Read { dataset: &dataset::countries::COUNTRIES, params: &[] };
    Labels::of(&Beside::new(std::slice::from_ref(&read), std::slice::from_ref(&side)))
}

pub(super) fn text_of_tip(value: &TipValue) -> String {
    match value {
        TipValue::Figure(text) | TipValue::Text(text) => text.clone(),
        TipValue::List(_) | TipValue::Pair(_) | TipValue::Comparison { .. } | TipValue::WithCount { .. } => value.printed().0,
        TipValue::NotRecorded | TipValue::NotApplicable | TipValue::Pending => crate::missing::BLANK_VALUE.to_owned(),
    }
}

#[derive(Clone)]
pub struct Job {
    pub id: DetailId,
    pub ticket: u64,
    pub endpoint: String,
    pub subject: String,
    pub hour: i32,
    pub handle: Option<Arc<Handle>>,
    pub owner: Option<Arc<super::game_text::Kept>>,
}

struct Held {
    hour: i32,
    ticket: u64,
    waiting: bool,
    handle: Option<Arc<Handle>>,
    links: Vec<(usize, super::projects::Link)>,
}

#[derive(Default)]
pub struct Readers {
    held: BTreeMap<DetailId, Held>,
    next: u64,
}

impl Readers {
    pub fn renew(&mut self) {
        for held in self.held.values_mut() {
            *held = Held { hour: i32::MIN, ticket: 0, waiting: false, handle: None, links: std::mem::take(&mut held.links) };
        }
    }

    pub fn follow(&mut self, details: &Details) -> Vec<Job> {
        let open: Vec<&app_state::details::Window> = details.windows().iter().filter(|window| hosted(&window.endpoint)).collect();
        self.held.retain(|id, _| open.iter().any(|window| window.id == *id));
        let mut jobs = Vec::new();
        for window in open {
            if self.held.get(&window.id).is_some_and(|held| held.hour == window.hour || held.waiting) {
                continue;
            }
            self.next += 1;
            let (handle, links) = self.held.remove(&window.id).map_or((None, Vec::new()), |held| (held.handle, held.links));
            self.held.insert(window.id, Held { hour: window.hour, ticket: self.next, waiting: true, handle: handle.clone(), links });
            jobs.push(Job { id: window.id, ticket: self.next, endpoint: window.endpoint.clone(), subject: window.subject.clone(), hour: window.hour, handle, owner: None });
        }
        jobs
    }

    pub fn loaded(&mut self, id: DetailId, ticket: u64, handle: Option<Arc<Handle>>, links: Vec<(usize, super::projects::Link)>) -> bool {
        let Some(held) = self.held.get_mut(&id).filter(|held| held.ticket == ticket) else { return false };
        held.waiting = false;
        if held.handle.is_none() {
            held.handle = handle;
        }
        held.links = links;
        true
    }

    pub fn link(&self, id: DetailId, row: usize) -> Option<&super::projects::Link> {
        self.held.get(&id)?.links.iter().find(|(at, _)| *at == row).map(|(_, link)| link)
    }

    pub fn opening(&self) -> bool {
        self.held.values().any(|held| held.waiting && held.handle.is_none())
    }

    pub fn unfinished(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.held.values().filter(|held| held.waiting).map(|_| "a detail pane is being read")
    }

    pub fn holds(&self, id: DetailId) -> bool {
        self.held.contains_key(&id)
    }
}

pub type Ran = (Option<Arc<Handle>>, Tooltip, Vec<(usize, super::projects::Link)>);

pub fn run(job: &Job, branch: impl FnOnce() -> Result<Arc<Live>, String>) -> Ran {
    let title = title(&job.endpoint).unwrap_or("");
    let handle = match job.handle.clone() {
        Some(handle) => Ok(handle),
        None => branch().map(|live| Arc::new(Handle::over(&live))),
    };
    match handle {
        Ok(handle) if super::projects::kind(&job.endpoint).is_some() => {
            let (facts, links) = super::projects::read(&handle, job.owner.as_deref(), &job.endpoint, &job.subject, job.hour);
            (Some(handle), facts, links)
        }
        Ok(handle) => {
            let facts = read(&*handle, &job.endpoint, &job.subject, job.hour);
            (Some(handle), facts, Vec::new())
        }
        Err(why_not) => (None, missing(title, job.hour, &why_not), Vec::new()),
    }
}
