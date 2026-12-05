use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use app_shell::io::{self, Reader};
use app_state::app::{App, AppEffect, AppEvent, Start};
use app_state::playback::PlaybackEvent;
use app_state::session::{Campaign, CampaignEffect, CampaignEvent, Joins, Recording, Role};
use dashboard_engine::{Content, Decision, Delivery, Found, Page, Placement, Request};
use dataset::Instance;
use playback_clock::Extent;
use replay::campaign::live::Compaction;
use viewer::embed::on_reader::Held;
use viewer::embed::reader_frames::{Framed, Frames};
use widget_core::Body;

const HOURS: i32 = 24 * 7 * 4;
const OPENED_AFTER: usize = 120;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn app() -> App {
    let (app, _) = App::new(Start {
        catalogue: app_shell::catalogue::build(),
        pages: app_state::notice::Restored::Missing,
        settings: app_state::notice::Restored::Read(app_state::settings::Settings::default()),
        notes: app_state::notice::Restored::Missing,
        updates_off: None,
        content_ready: true,
        launch: None,
        session: Default::default(),
        set_aside: Default::default(),
        built_in_themes: vec![app_state::settings::DEFAULT_THEME.to_owned()],
        paths: if cfg!(windows) { app_state::settings::PathSyntax::Windows } else { app_state::settings::PathSyntax::Unix },
        grid: app_state::layout::GridMetrics { row: 26.0, gap: 6.0 },
    });
    app
}

struct Watching {
    app: App,
    role: Role,
    readers: BTreeMap<Role, Arc<Reader>>,
    cache: PathBuf,
}

impl Watching {
    fn open(path: &Path, cache: &Path) -> Watching {
        let mut app = app();
        let effects = app.step(AppEvent::Open(path.to_owned())).effects();
        let (role, token, joins) = effects
            .iter()
            .find_map(|effect| match effect {
                AppEffect::Campaign(role, CampaignEffect::Open { token, joins, .. }) => Some((*role, *token, joins.clone())),
                _ => None,
            })
            .expect("opening a recording asks for its reader");
        let (recording, reader) = io::open(path, cache, &joins).expect("the recording opens at the revision the recorder has committed so far");
        let readers = BTreeMap::from([(role, Arc::new(reader))]);
        assert!(app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording })).applied());
        let last = app.campaigns().shown().map(|(_, branch)| branch.extent.last).expect("a shown history");
        assert!(app.step(AppEvent::Playback(PlaybackEvent::Seek(last))).applied());
        Watching { app, role, readers, cache: cache.to_owned() }
    }

    fn reader(&self) -> Arc<Reader> {
        Arc::clone(&self.readers[&self.role])
    }

    fn shown(&self) -> (Recording, u64, Extent) {
        let (recording, branch) = self.app.campaigns().shown().expect("a shown history");
        (recording.clone(), branch.id, branch.extent)
    }

    fn seek(&mut self, hour: i32) {
        assert!(self.app.step(AppEvent::Playback(PlaybackEvent::Seek(hour))).applied());
    }

    fn ask(&self, page: &mut Page) -> Vec<Decision> {
        let reader = self.reader();
        let sample = self.app.sample().expect("the clock is open");
        let clock = app_shell::dashboard::clock(&sample, 60.0);
        for _ in 0..8 {
            let frame = page.frame(&clock);
            if frame.requests.is_empty() {
                break;
            }
            let asks: Vec<(Instance, Request)> = frame.requests.into_iter().map(|request| (page.engine().instance(request.source).clone(), request)).collect();
            let wanted = page.wanted();
            let deliveries = match reader.live(sample.branch, &self.cache) {
                Ok(live) => io::deliver_live(&live, &asks, &wanted),
                Err(why) => asks.iter().map(|(_, request)| Delivery { request: request.clone(), found: Found::Failed(why.clone()) }).collect(),
            };
            for delivery in io::answered(&reader, deliveries) {
                page.deliver(delivery);
            }
        }
        let _ = page.frame(&clock);
        let sources: Vec<_> = page.sources().map(|(source, _)| source).collect();
        sources.into_iter().map(|source| page.engine().decide(source, false)).collect()
    }

    fn frames(&self) -> Frames {
        let Ok(Some((Held::Reader(on), _))) = self.reader().map_source() else { panic!("the map reads this recording through its reader") };
        Frames::new(on.reader(), on.choices().clone())
    }
}

fn page(kind: &str, view: &str, extent: Extent) -> Page {
    let view = ::catalogue::view(kind, view).expect("the view is listed");
    let placement = Placement { key: 0, view, options: view.options(Vec::new()).unwrap(), rect: scene_marks::Rect::new(0.0, 0.0, 640.0, 300.0) };
    Page::new(vec![placement], timeline::Span::new(extent.first, extent.last).unwrap()).unwrap()
}

fn table(decision: &Decision) -> Option<dataset::State> {
    match (&decision.body, &decision.now) {
        (Body::Picture, Some(Content::Table(state))) => Some((**state).clone()),
        _ => None,
    }
}

fn late_or_exact(decisions: &[Decision], exact: Option<&dataset::State>, what: &str) {
    for decision in decisions {
        match &decision.body {
            Body::Picture => assert_eq!(table(decision).as_ref(), exact.or(table(decision).as_ref()), "{what}: a value read before the reader learnt of the rewrite is exact"),
            Body::Held { .. } | Body::Loading { .. } | Body::Waiting => {}
            other => panic!("{what}: nothing but the previous picture or the loading dots is drawn while the newest revision opens, never {other:?}"),
        }
    }
}

fn framed(frames: &Frames, branch: u64, hour: i32) -> Framed {
    frames.at(branch, hour, dashboard_base::map_tables::selected_tables(), None)
}

#[test]
fn a_recording_the_recorder_compacts_under_the_app_is_reopened_at_its_newest_revision_and_its_next_answers_are_exact() {
    let folder = Folder(std::env::temp_dir().join(format!("bp-compaction-follower-{}", std::process::id())));
    std::fs::create_dir_all(&folder.0).unwrap();
    let (path, copy, cache) = (folder.0.join("campaign.battleplan"), folder.0.join("revision.battleplan"), folder.0.join("data"));
    let mut opened: Option<Watching> = None;
    let compactions = dashboard_base::test_fixtures::bakeable_native_recording_compacted_while_open(&path, dashboard_core::test_fixtures::CAMPAIGN, HOURS, OPENED_AFTER, &mut || {
        opened = Some(Watching::open(&path, &cache));
        std::fs::copy(&path, &copy).unwrap();
    });
    assert!(compactions.iter().any(|outcome| matches!(outcome, Compaction::Installed { settled: true, .. })), "the recorder compacted the recording in place while the app held it: {compactions:?}");
    let mut watching = opened.expect("the app opened the recording while it was written");
    let (held, branch, extent) = watching.shown();
    let (hour, earlier) = (extent.last, extent.last - 24);
    let reference = Watching::open(&copy, &cache);
    let mut army = page("army-size", "table", extent);
    let before = reference.ask(&mut page("army-size", "table", extent));
    let exact_last = table(&before[0]).expect("the revision the app opened answers the army table at its last hour");
    let mut early = reference;
    early.seek(earlier);
    let exact_earlier = table(&early.ask(&mut page("army-size", "table", extent))[0]).expect("and at a day before it");
    let frames_last = framed(&early.frames(), branch, hour);
    let frames_earlier = framed(&early.frames(), branch, earlier);
    assert!(matches!((&frames_last, &frames_earlier), (Framed::Frame(_), Framed::Frame(_))), "the map's frames of the opened revision read whole");
    drop(early);

    late_or_exact(&watching.ask(&mut army), Some(&exact_last), "the army table first asked after the rewrite");
    let mut score = page("game-score", "lines", extent);
    late_or_exact(&watching.ask(&mut score), None, "a chart first asked after the rewrite");
    assert!(watching.reader().superseded(), "a read of the revision the recorder rewrote is refused by name, so the reader knows its revision is gone");
    late_or_exact(&watching.ask(&mut army), Some(&exact_last), "the army table asked again");
    let old_frames = watching.frames();
    for (at, exact) in [(hour, &frames_last), (earlier, &frames_earlier)] {
        let read = framed(&old_frames, branch, at);
        assert!(read == Framed::NotReady || read == *exact, "the map's reader feed at hour {at} is withheld or exact, never a gap or an error: {read:?}");
    }
    drop(old_frames);

    let rewritten = app_shell::shell::rewritten(&watching.readers, watching.app.campaigns());
    assert_eq!(rewritten.len(), 1, "one rewritten read starts one reopening: {rewritten:?}");
    let effects: Vec<AppEffect> = rewritten.into_iter().flat_map(|event| watching.app.step(event).effects()).collect();
    let [AppEffect::Campaign(role, CampaignEffect::Follow { token, path: following, joins })] = &effects[..] else { panic!("the app asks for the newest revision: {effects:?}") };
    assert_eq!((*role, following, joins), (watching.role, &path, &Joins::new()));
    assert!(app_shell::shell::rewritten(&watching.readers, watching.app.campaigns()).is_empty(), "a second rewritten read while the reopening is under way starts no other");
    assert!(watching.app.campaigns().shown().is_some(), "the shown picture stays while the newest revision opens");

    let sample = watching.app.sample().unwrap();
    let old = match watching.reader().map_source() {
        Ok(Some((Held::Reader(on), _))) => Arc::downgrade(on.recorded()),
        _ => panic!("the old reader feeds the map"),
    };
    let (newest, reader) = io::reopen(&path, &cache, joins).expect("the newest whole revision opens");
    assert_ne!(newest.revision, held.revision, "the app reads the recording's newest revision, not the one it had");
    let previous = watching.readers.insert(watching.role, Arc::new(reader));
    let effects = watching.app.step(AppEvent::Campaign(*role, CampaignEvent::Opened { token: *token, recording: newest })).effects();
    assert!(!effects.iter().any(|effect| matches!(effect, AppEffect::Campaign(_, CampaignEffect::Release { .. }))), "{effects:?}");
    assert!(matches!(watching.app.campaigns().slot(watching.role).map(|slot| slot.state()), Some(Campaign::Open { following: None, .. })));
    drop(previous);
    assert!(old.upgrade().is_none(), "the old reader is released whole: no map feed, dashboard or window still holds it");
    assert_eq!(app_shell::native::readers_open(), 1, "one reader on the recording after the reopening");
    let after = watching.app.sample().unwrap();
    assert_eq!((after.branch, after.position), (sample.branch, sample.position), "the same history at the same hour");
    assert!(after.generation > sample.generation, "the dashboard and the map ask again, now of the newest revision");
    let (_, _, grown) = watching.shown();
    assert!(grown.first == extent.first && grown.last >= HOURS - 1, "the newest revision holds every hour the recorder wrote: {grown:?}");

    assert_eq!(table(&watching.ask(&mut army)[0]), Some(exact_last), "the army table's next answer is exact");
    assert!(watching.ask(&mut score).iter().all(|decision| decision.body == Body::Picture), "the chart first asked during the rewrite is drawn from the newest revision");
    watching.seek(earlier);
    assert_eq!(table(&watching.ask(&mut army)[0]), Some(exact_earlier), "and at another hour");
    let frames = watching.frames();
    assert_eq!((framed(&frames, branch, hour), framed(&frames, branch, earlier)), (frames_last, frames_earlier), "the map's reader feed moved to the newest revision and reads exactly what the opened revision held");
    assert!(!watching.reader().superseded());
}
