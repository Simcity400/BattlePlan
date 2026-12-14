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
use widget_data::{Reason, TextValue};

use super::reading::Handle;
use super::{Spec, war_windows};

pub const FACTION: &str = war_windows::FACTION;

const SIZE: (f32, f32) = (400.0, 480.0);
pub(super) const NOWHERE: scene_marks::Rect = scene_marks::Rect::new(0.0, 0.0, 0.0, 0.0);

pub const SPEC: Spec = Spec { endpoint: FACTION, size: SIZE, fit: Fit::Anchored, pauses: false };

pub const NOT_IN_LOG: &str = "the occurrence is not in the log at this hour";
pub const NO_ROW: &str = "the row is not in the dataset at this hour";
pub const BAD_SUBJECT: &str = "the window's subject does not name a row";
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
    Tooltip::new(title, Some(hour), vec![TipRow::new("", TipValue::Pending(why("reading")))], NOWHERE)
}

pub(super) fn why(text: &str) -> Reason {
    dataset::rows::reason(text)
}

pub(super) fn refused(label: &str, name: &str) -> TipRow {
    TipRow::new(label, TipValue::NotApplicable(why(name)))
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
        let asks: Vec<Ask> = descriptors.iter().map(|descriptor| Ask { instance: descriptor.instance(descriptor.defaults()), at: self.at(hour), sort: None, rows: None }).collect();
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
    Tooltip::new(title, Some(hour), vec![TipRow::new(crate::missing::DASH, TipValue::Text(String::new()))], NOWHERE)
}

const OPTIONS_SHOWN: FormatOptions<'static> = FormatOptions { figure: None, compact: false };

pub(super) fn shown(cell: &Cell, format: &widget_data::Format, unit: Option<&str>) -> TipValue {
    match cell {
        Cell::Value(value) => format_value(value, format, &OPTIONS_SHOWN).map_or_else(|_| TipValue::NotRecorded(why(NO_ROW)), |formatted| TipValue::of(&formatted).unit(unit)),
        Cell::Text(text) => TipValue::of(&format_text(text, &OPTIONS_SHOWN)),
        Cell::Int(n) => TipValue::Figure(n.to_string()),
        _ => TipValue::NotRecorded(why(NO_ROW)),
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
        Err(why_not) => Side::Without(Arc::from(why_not)),
    };
    let read = views::Read { dataset: &dataset::countries::COUNTRIES, params: &[] };
    Labels::of(&Beside::new(std::slice::from_ref(&read), std::slice::from_ref(&side)))
}

pub(super) fn text_of_tip(value: &TipValue) -> String {
    match value {
        TipValue::Figure(text) | TipValue::Text(text) => text.clone(),
        TipValue::List(_) | TipValue::Pair(_) => value.printed().0,
        TipValue::Partial { figure, .. } => figure.clone(),
        TipValue::NotRecorded(_) | TipValue::NotApplicable(_) | TipValue::Pending(_) => crate::missing::DASH.to_owned(),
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
            jobs.push(Job { id: window.id, ticket: self.next, endpoint: window.endpoint.clone(), subject: window.subject.clone(), hour: window.hour, handle });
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
            let (facts, links) = super::projects::read(&handle, &job.endpoint, &job.subject, job.hour);
            (Some(handle), facts, links)
        }
        Ok(handle) => {
            let facts = read(&*handle, &job.endpoint, &job.subject, job.hour);
            (Some(handle), facts, Vec::new())
        }
        Err(why_not) => (None, missing(title, job.hour, &why_not), Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_state::Machine;
    use app_state::details::{Area, DetailsEvent, Opening, Origin, Shown};
    use widget_data::model::{Column, RowKey, Table};
    use widget_data::{Fixed, Text, Value};

    struct Folder(std::path::PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn folder(name: &str) -> Folder {
        let folder = Folder(std::env::temp_dir().join(format!("bp-reader-windows-{name}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&folder.0);
        std::fs::create_dir_all(&folder.0).unwrap();
        folder
    }

    const SUBJECTS: [(&str, &str); 1] = [(FACTION, "faction#1")];

    fn opening(endpoint: &str, subject: &str, shown: &Shown, hour: i32) -> Opening {
        Opening {
            endpoint: endpoint.to_owned(),
            subject: subject.to_owned(),
            title: subject.to_owned(),
            from: Origin::Chrome,
            source: None,
            size: SIZE,
            fit: Fit::Anchored,
            shown: shown.clone(),
            hour,
            stamp: 0,
            parent: None,
            pauses: false,
            playing: false,
            clock: Default::default(),
        }
    }

    fn text(words: &str) -> Cell {
        Cell::Text(TextValue::Known(Text::new(words).unwrap()))
    }

    fn missing_shows_a_dash(facts: &Tooltip) {
        for row in &facts.rows {
            if matches!(row.value, TipValue::NotRecorded(_) | TipValue::NotApplicable(_)) {
                let said = crate::details::layout::value_text(&row.value).0;
                assert!(!said.is_empty() && said.split_whitespace().count() <= 3, "{}: a missing value is said in a few words, never a sentence: {said}", row.label);
            }
        }
    }

    #[test]
    fn a_following_window_keeps_its_read_in_flight_as_the_hour_moves_and_asks_the_latest_once_it_lands() {
        let shown = Shown { recording: app_state::session::RecordingId("recording".into()), revision: "r1".into(), branch: 1 };
        let mut details = Details::default();
        let _ = details.step(DetailsEvent::Viewport(Area::new(0.0, 0.0, 1600.0, 900.0)));
        let _ = details.step(DetailsEvent::Shown(Some(shown.clone())));
        let (endpoint, subject) = SUBJECTS[0];
        let _ = details.step(DetailsEvent::Open(Opening { clock: app_state::details::Clock::Playhead, ..opening(endpoint, subject, &shown, 12) }));
        let mut readers = Readers::default();
        let first = readers.follow(&details).pop().expect("the window asks for its first picture");
        let _ = details.step(DetailsEvent::Playhead(13));
        assert!(readers.follow(&details).is_empty(), "the hour moving on while a read is in flight asks nothing more");
        assert!(readers.loaded(first.id, first.ticket, None, Vec::new()), "the read in flight is never superseded");
        let next = readers.follow(&details);
        assert_eq!(next.iter().map(|job| job.hour).collect::<Vec<_>>(), [13], "once it lands the latest hour is asked");
    }

    #[test]
    fn each_reader_window_asks_its_own_reader_once_for_its_hour_and_leaves_no_interest_when_closed() {
        let folder = folder("asks");
        let path = folder.0.join("native.battleplan");
        dashboard_base::test_fixtures::fixture_recording(&path, dashboard_core::test_fixtures::CAMPAIGN, 48);
        let opened = crate::native::Native::open(&path, crate::native::campaign(&path).unwrap(), &app_state::session::Joins::new()).unwrap();
        let branch = opened.recording.branches[0].id;
        let dashboard = opened.native.live(branch).unwrap();
        let reader = opened.native.reader().clone();
        let before = reader.interest_held();
        let shown = Shown { recording: opened.recording.id.clone(), revision: opened.recording.revision, branch };
        let mut details = Details::default();
        let _ = details.step(DetailsEvent::Viewport(Area::new(0.0, 0.0, 1600.0, 900.0)));
        let _ = details.step(DetailsEvent::Shown(Some(shown.clone())));
        for (endpoint, subject) in SUBJECTS {
            let _ = details.step(DetailsEvent::Open(opening(endpoint, subject, &shown, 12)));
        }
        let mut readers = Readers::default();
        let jobs = readers.follow(&details);
        assert_eq!(jobs.len(), SUBJECTS.len(), "each open window asks for its first picture");
        let mut kept = Vec::new();
        for job in &jobs {
            let (handle, facts, links) = run(job, || Ok(Arc::clone(&dashboard)));
            let handle = handle.expect("the window holds a handle on the reader");
            assert!(!std::ptr::eq(handle.live(), Arc::as_ptr(&dashboard)), "{}: the window's handle is its own, not the dashboard's", job.endpoint);
            assert!(facts.rows.iter().all(|row| !matches!(row.value, TipValue::Pending(_))), "{}: the first picture is read, never left waiting", job.endpoint);
            missing_shows_a_dash(&facts);
            assert!(links.is_empty(), "{}: a row window offers no window inside it", job.endpoint);
            assert!(readers.loaded(job.id, job.ticket, Some(Arc::clone(&handle)), links));
            kept.push((job.endpoint.clone(), handle.counts()));
        }
        assert!(reader.interest_held().len() > before.len(), "the windows' tables are the reader's interest while they are open");
        assert!(readers.follow(&details).is_empty(), "the same hour again asks nothing");
        for (job, (endpoint, counts)) in jobs.iter().zip(&kept) {
            let held = readers.held.get(&job.id).and_then(|held| held.handle.clone()).unwrap();
            assert_eq!(held.counts(), *counts, "{endpoint}: nothing more was read for the same hour");
        }
        drop(jobs);
        for id in details.windows().iter().map(|window| window.id).collect::<Vec<_>>() {
            let _ = details.step(DetailsEvent::Close(id));
        }
        assert!(readers.follow(&details).is_empty());
        assert_eq!(reader.interest_held(), before, "closing every window leaves no interest of theirs");
    }

    #[test]
    fn the_reader_windows_show_missing_values_at_a_spread_of_hours() {
        let folder = folder("formats");
        let new_path = folder.0.join("native.battleplan");
        dashboard_base::test_fixtures::fixture_recording(&new_path, dashboard_core::test_fixtures::CAMPAIGN, 48);
        let opened = crate::native::Native::open(&new_path, crate::native::campaign(&new_path).unwrap(), &app_state::session::Joins::new()).unwrap();
        let window = Handle::over(&opened.native.live(opened.recording.branches[0].id).unwrap());
        for hour in [0, 11, 23, 36, 47] {
            let mut subjects: Vec<(&str, String)> = SUBJECTS.iter().map(|(endpoint, subject)| (*endpoint, (*subject).to_owned())).collect();
            if let Some(Ok(state)) = window.tables(&[&native_wars::factions::FACTION_NAMES], hour).into_iter().next() {
                subjects.extend(state.table.rows().iter().filter(|row| !row.key.as_str().contains('/')).map(|row| (FACTION, row.key.as_str().to_owned())));
            }
            for (endpoint, subject) in subjects {
                let shown = read(&window, endpoint, &subject, hour);
                missing_shows_a_dash(&shown);
            }
        }
    }


    struct Fake {
        tables: Vec<(&'static str, Arc<State>)>,
        page: Option<Page>,
        runs: Vec<(&'static str, Vec<Run>)>,
    }

    impl Source for Fake {
        fn tables(&self, descriptors: &[&'static Descriptor], _: i32) -> Vec<Result<Arc<State>, String>> {
            descriptors.iter().map(|descriptor| self.tables.iter().find(|(name, _)| *name == descriptor.name).map(|(_, state)| Arc::clone(state)).ok_or_else(|| NO_ROW.to_owned())).collect()
        }

        fn page(&self, _: &'static Descriptor, _: i32, _: u64, _: Option<&dataset::log::Filter>) -> Result<Page, String> {
            self.page.clone().ok_or_else(|| NOT_IN_LOG.to_owned())
        }

        fn spans(&self, descriptor: &'static Descriptor, _: i32) -> Result<Vec<Run>, String> {
            self.runs.iter().find(|(name, _)| *name == descriptor.name).map(|(_, runs)| runs.clone()).ok_or_else(|| NOT_HISTORY.to_owned())
        }

        fn through(&self) -> Option<i32> {
            None
        }
    }

    fn state(descriptor: &Descriptor, rows: Vec<(&str, Vec<Cell>)>) -> Arc<State> {
        let mut table = Table::new(descriptor.columns.iter().map(|column| Column::new(column.key, column.label)).collect());
        for (key, cells) in rows {
            table.push(RowKey::new(key), cells).unwrap();
        }
        Arc::new(State::new(table))
    }

    fn known(n: i64) -> Cell {
        Cell::Value(Value::known(Fixed::from(n)))
    }

    fn values(facts: &Tooltip) -> Vec<(String, String)> {
        facts.rows.iter().map(|row| (row.label.clone(), crate::details::layout::value_text(&row.value).0)).collect()
    }

    #[test]
    fn the_faction_window_lays_out_its_rows_values_and_named_refusals_from_its_datasets() {
        let dash = crate::missing::DASH.to_owned();
        use native_wars::faction_goals::FACTION_GOALS;
        use native_wars::faction_history::FACTION_HISTORY;
        use native_wars::faction_pools::FACTION_POOLS;
        use native_wars::factions::FACTION_NAMES;
        let run = |key: u64, lane: u64, id: i64, start: i32, end: Option<i32>, held_before: bool| Run { key, lane, start, id, held_before, end, unseen: false };
        let country = |name: &str, tag: &str| vec![text(name), Cell::Empty, Cell::Empty, text(tag)];
        let countries = state(&dataset::countries::COUNTRIES, vec![("ZZA#1", country("Zedland", "ZZA")), ("ZZB#2", country("Bexmark", "ZZB"))]);
        let row_of = |facts: &Tooltip, label: &str| values(facts).into_iter().find(|(shown, _)| shown == label).map(|(_, value)| value);
        let named_refusal = |facts: &Tooltip, label: &str, name: &str| facts.rows.iter().any(|row| row.label == label && matches!(&row.value, TipValue::NotApplicable(said) if said.as_str() == name));

        let names = state(&FACTION_NAMES, vec![("faction#7", vec![text("Iron Pact"), text("faction#7"), Cell::Empty]), ("faction#7/at/0", vec![text("Old Pact"), text("faction#7"), known(3)]), ("faction#7/at/1", vec![text("Iron Pact"), text("faction#7"), known(9)])]);
        let goal = |faction: &str, name: &str, state_text: &str, term: &str| vec![text(faction), text(name), known(40), text(state_text), Cell::Empty, text(term), Cell::Empty];
        let goals = state(&FACTION_GOALS, vec![("faction#7/held#0", goal("faction#7", "Hold the Line", "In Progress", "Short term")), ("faction#7/completed#0", goal("faction#7", "Founding", "Completed", "Long term")), ("faction#8/held#0", goal("faction#8", "Elsewhere", "In Progress", "Short term")), ("faction#7/manifest", vec![text("faction#7"), text("Unity Charter"), Cell::Empty, Cell::Empty, Cell::Empty, text("Long term"), Cell::Empty]), ("faction#8/manifest", vec![text("faction#8"), Cell::Text(TextValue::NotApplicable(why(native_wars::faction_goals::NO_MANIFEST))), Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty])]);
        let pools = state(&FACTION_POOLS, vec![("faction#7/resource#0", vec![text("faction#7"), text("resources"), text("Steel"), Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, known(12)])]);
        let fake = Fake {
            tables: vec![(FACTION_NAMES.name, names), (FACTION_GOALS.name, goals), (FACTION_POOLS.name, pools), (dataset::countries::COUNTRIES.name, Arc::clone(&countries))],
            page: None,
            runs: vec![(FACTION_HISTORY.name, vec![run(1, 7, 1, 0, None, true), run(2, 7, 0, 5, Some(9), false), run(2, 8, 1, 2, None, false)])],
        };
        let facts = read(&fake, FACTION, "faction#7", 20);
        missing_shows_a_dash(&facts);
        assert_eq!(facts.title, "Iron Pact", "the faction's latest name");
        assert_eq!(row_of(&facts, war_windows::STATUS).as_deref(), Some(war_windows::ACTIVE));
        let unrecorded = crate::missing::DASH.to_owned();
        assert_eq!(row_of(&facts, war_windows::FOUNDED), Some(unrecorded.clone()), "a faction held from before the recorded hours has no founding date to show, so it is a dash, never the first recorded hour");
        assert_eq!(row_of(&facts, war_windows::LEADER).as_deref(), Some("Zedland"), "the member with the leader's run, named at the hour");
        let members: Vec<(String, String)> = facts.rows.iter().skip_while(|row| row.label != war_windows::MEMBERS).skip(1).take_while(|row| row.indent).map(|row| (row.label.clone(), crate::details::layout::value_text(&row.value).0)).collect();
        assert_eq!(
            members,
            [("Zedland".to_owned(), format!("Since {}", widget_data::date::format_date_time(0))),("Bexmark".to_owned(), format!("{} – {}", widget_data::date::format_date_time(5), widget_data::date::format_date_time(9)))],
            "every member of this faction and no other, with the hours it joined and left"
        );
        assert_eq!(row_of(&facts, "Old Pact"), Some(widget_data::date::format_date_time(3)), "each name the faction held, from the hour it was first seen");
        assert!(row_of(&facts, "Hold the Line").is_some_and(|value| value != dash) && row_of(&facts, "Elsewhere").is_none(), "this faction's held goals only");
        assert!(facts.rows.iter().any(|row| row.label == "Short term" && row.strong), "held goals are grouped by term");
        assert_eq!(row_of(&facts, war_windows::COMPLETED).as_deref(), Some("1"));
        assert!(row_of(&facts, "Steel").is_some_and(|value| value != dash), "the faction's pooled resources");
        assert_eq!(row_of(&facts, war_windows::MANIFEST_LABEL).as_deref(), Some("Unity Charter"), "the goal the faction holds as its manifest, and not a held goal");
        assert!(row_of(&facts, "Unity Charter").is_none(), "the manifest is not listed again among the held goals");
        assert_eq!(row_of(&read(&fake, FACTION, "faction#8", 20), war_windows::MANIFEST_LABEL).as_deref(), Some(war_windows::NO_MANIFEST), "a faction that holds no manifest says so");
        assert!(named_refusal(&facts, war_windows::LOGO_LABEL, war_windows::LOGO));
        let unread = read(&Fake { tables: vec![(dataset::countries::COUNTRIES.name, Arc::clone(&countries))], page: None, runs: Vec::new() }, FACTION, "faction#7", 20);
        missing_shows_a_dash(&unread);
        assert_eq!((unread.title.as_str(), row_of(&unread, war_windows::STATUS)), (dash.as_str(), Some(unrecorded)), "a faction whose tables were not read says so, never a guess");
    }
}
