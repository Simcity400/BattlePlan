use std::collections::BTreeMap;
use std::path::PathBuf;

use playback_clock::Extent;

use crate::app::{App, AppEffect, AppEvent};
use crate::compare::{Alignment, Compare, Place};
use crate::frame::FramesEvent;
use crate::layout::{Change, Layout, LayoutId, PageId, Reads, TimeMode};
use crate::machine::Token;
use crate::pages::PagesEvent;
use crate::session::{Branch, CampaignEffect, CampaignEvent, Role};

use super::app::start;
use super::session::recording;

fn branch(first: i32, last: i32, gaps: &[(i32, i32)]) -> Branch {
    Branch { id: 0, player_slot: None, extent: Extent { first, last }, gaps: gaps.iter().map(|&(first, last)| Extent { first, last }).collect(), fork: None, joins: Vec::new(), main: true }
}

const A: Role = Role(0);
const B: Role = Role(1);

#[test]
fn calendar_reads_every_campaign_at_its_own_hour_of_the_same_date_and_spans_only_the_campaigns_given() {
    let (a, b) = (branch(100, 200, &[]), branch(150, 400, &[(180, 190)]));
    let compare = Compare::new(&Alignment::Calendar, (A, &a), [(B, &b)]);
    assert_eq!(compare.place(A, 160.4), Place::Hour(160), "the shown campaign reads its own hour");
    assert_eq!(compare.place(B, 160.4), Place::Hour(160), "the same date in the other campaign");
    assert_eq!(compare.place(B, 120.0), Place::Outside, "before the other recording began");
    assert_eq!(compare.place(A, 300.0), Place::Outside, "after the shown recording ended");
    assert_eq!(compare.place(B, 185.9), Place::Gap(Extent { first: 180, last: 190 }), "a gap is named with its dates");
    assert_eq!(compare.place(B, 401.0), Place::Outside);
    assert_eq!(compare.axis(), Extent { first: 100, last: 400 }, "the clock spans the shown campaign and the ones the page reads");
    assert_eq!(Compare::new(&Alignment::Calendar, (A, &a), []).axis(), Extent { first: 100, last: 200 }, "with nothing compared the clock is the shown campaign's");
    assert_eq!(Compare::new(&Alignment::Calendar, (A, &b), [(B, &a)]).axis(), Extent { first: 100, last: 400 }, "a compared campaign that starts earlier widens the start");
}

#[test]
fn anchors_align_each_campaign_at_its_anchor_as_the_old_app_did_and_a_missing_or_late_anchor_reads_nothing() {
    let (a, b, c) = (branch(1000, 2000, &[]), branch(5000, 5100, &[(5040, 5044)]), branch(300, 400, &[]));
    let anchors = Alignment::Anchors(BTreeMap::from([(A, 10), (B, 0)]));
    let compare = Compare::new(&anchors, (A, &a), [(B, &b), (Role(2), &c)]);
    assert_eq!(compare.offset(B), Some(5000 - 1010), "position 0 of the old axis is each track's anchor");
    assert_eq!(compare.place(A, 1010.0), Place::Hour(1010), "the shown campaign keeps its own dates on the clock");
    assert_eq!(compare.place(B, 1010.0), Place::Hour(5000), "the other campaign is at its anchor when the shown one is at its");
    assert_eq!(compare.place(B, 1009.0), Place::Outside, "an hour before the other recording began");
    assert_eq!(compare.place(B, 1052.0), Place::Gap(Extent { first: 5040, last: 5044 }));
    assert_eq!(compare.place(B, 1111.0), Place::Outside);
    assert_eq!(compare.place(Role(2), 1010.0), Place::Outside, "a campaign the stored anchors do not name is not aligned, as the old app dropped its track");
    assert_eq!(compare.axis(), Extent { first: 1000, last: 2000 }, "an unaligned campaign does not widen the clock");
    let late = Compare::new(&Alignment::Anchors(BTreeMap::from([(A, 0), (B, 101)])), (A, &a), [(B, &b)]);
    assert_eq!(late.place(B, 1000.0), Place::Outside, "an anchor after its recording ends aligns nothing");
    let start = Compare::new(&Alignment::Anchors(BTreeMap::from([(A, 0), (B, 0)])), (A, &a), [(B, &b)]);
    assert_eq!(start.place(B, 1000.0), Place::Hour(5000), "anchors at zero align the campaigns by their starts");
    assert_eq!(start.axis(), Extent { first: 1000, last: 2000 });
    let unanchored = Compare::new(&Alignment::Anchors(BTreeMap::from([(B, 5)])), (A, &a), [(B, &b)]);
    assert_eq!(unanchored.place(B, 1000.0), Place::Hour(5005), "a shown campaign with no anchor is anchored at its start");
}

#[test]
fn a_load_inside_a_compared_campaign_is_a_gap_up_to_its_first_sample_and_its_start_stays_the_lines_first_hour() {
    let (a, loaded) = (branch(0, 500, &[]), branch(200, 400, &[(241, 244)]));
    let calendar = Compare::new(&Alignment::Calendar, (A, &a), [(B, &loaded)]);
    assert_eq!(calendar.place(B, 240.0), Place::Hour(240), "the parent keeps the hours up to the join");
    assert_eq!(calendar.place(B, 241.0), Place::Gap(Extent { first: 241, last: 244 }));
    assert_eq!(calendar.place(B, 245.0), Place::Hour(245), "the loaded play owns its first sample");
    let start = Compare::new(&Alignment::Anchors(BTreeMap::from([(A, 0), (B, 0)])), (A, &a), [(B, &loaded)]);
    assert_eq!(start.place(B, 41.0), Place::Gap(Extent { first: 241, last: 244 }), "the anchor counts from the line's first hour, not the load");
    assert_eq!(start.place(B, 45.0), Place::Hour(245));
}

#[test]
fn a_pin_or_range_carries_through_the_alignment_is_clipped_to_the_new_recording_and_is_dropped_when_wholly_outside() {
    let (a, b) = (branch(100, 200, &[]), branch(150, 400, &[]));
    let calendar = Compare::new(&Alignment::Calendar, (A, &a), [(B, &b)]);
    assert_eq!(calendar.carry(A, B, TimeMode::Pin(170)), Some(TimeMode::Pin(170)), "the same date");
    assert_eq!(calendar.carry(A, B, TimeMode::Range { from: 160, to: 190 }), Some(TimeMode::Range { from: 160, to: 190 }));
    assert_eq!(calendar.carry(A, B, TimeMode::Range { from: 120, to: 170 }), Some(TimeMode::Range { from: 150, to: 170 }), "half outside is clipped to the recording");
    assert_eq!(calendar.carry(A, B, TimeMode::Range { from: 100, to: 140 }), None);
    assert_eq!(calendar.carry(A, B, TimeMode::Pin(120)), None);
    assert_eq!(calendar.carry(B, A, TimeMode::Range { from: 190, to: 300 }), Some(TimeMode::Range { from: 190, to: 200 }));
    assert_eq!(calendar.carry(A, B, TimeMode::Follow), Some(TimeMode::Follow));
    let anchors = Compare::new(&Alignment::Anchors(BTreeMap::from([(A, 0), (B, 0)])), (A, &a), [(B, &b)]);
    assert_eq!(anchors.carry(A, B, TimeMode::Pin(110)), Some(TimeMode::Pin(160)), "under anchors the same offset from the anchor");
    assert_eq!(anchors.carry(B, A, TimeMode::Range { from: 150, to: 400 }), Some(TimeMode::Range { from: 100, to: 200 }));
}

#[test]
fn a_stored_layout_without_alignment_reads_as_calendar_and_one_with_anchors_and_a_campaign_reads_back_unchanged() {
    let stored = r#"{"id":1,"name":"Default","placements":[]}"#;
    let layout: Layout = serde_json::from_str(stored).unwrap();
    assert_eq!(layout.alignment, Alignment::Calendar);
    assert_eq!(serde_json::to_string(&layout).unwrap(), stored, "a calendar layout is written exactly as before");
    let app = start();
    let mut placement = app.pages().placements()[0].clone();
    placement.reads = Reads::Role(Role(1));
    let anchored = Layout { id: LayoutId(2), name: Some("Compared".into()), placements: vec![placement], alignment: Alignment::Anchors(BTreeMap::from([(A, 12), (B, 0)])) };
    let back: Layout = serde_json::from_str(&serde_json::to_string(&anchored).unwrap()).unwrap();
    assert_eq!(back, anchored);
}

fn opened(app: &mut App, n: u32, first: i32, last: i32) -> Role {
    let path = PathBuf::from(format!("campaign-{n}.battleplan"));
    let effects = app.step(AppEvent::Load(path.clone())).effects();
    let (role, token) = token_of(&effects).expect("an open request");
    reply(app, role, token, &path, first, last);
    role
}

fn token_of(effects: &[AppEffect]) -> Option<(Role, Token)> {
    effects.iter().find_map(|effect| match effect {
        AppEffect::Campaign(role, CampaignEffect::Open { token, .. }) => Some((*role, *token)),
        _ => None,
    })
}

fn reply(app: &mut App, role: Role, token: Token, path: &PathBuf, first: i32, last: i32) {
    let mut held = recording(path, 1);
    held.branches[0].extent = Extent { first, last };
    assert!(app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: held })).applied());
}

fn set(app: &mut App, index: usize, change: Change) {
    let id = app.pages().placements()[index].id;
    let outcome = app.step(AppEvent::Frames(FramesEvent::Set(id, change)));
    assert!(outcome.applied(), "{outcome:?}");
}

#[test]
fn changing_a_widgets_campaign_carries_its_pin_and_range_through_the_alignment_and_resets_silently_when_wholly_outside() {
    let mut app = start();
    let a = opened(&mut app, 0, 100, 200);
    let b = opened(&mut app, 1, 150, 400);
    assert_eq!(app.campaigns().shown_role(), Some(a));
    set(&mut app, 1, Change::Time(TimeMode::Range { from: 160, to: 190 }));
    set(&mut app, 1, Change::Reads(Reads::Role(b)));
    assert_eq!(app.pages().placements()[1].time, TimeMode::Range { from: 160, to: 190 }, "the same dates in a campaign with another start");
    set(&mut app, 1, Change::Reads(Reads::Shown));
    set(&mut app, 1, Change::Time(TimeMode::Range { from: 120, to: 170 }));
    set(&mut app, 1, Change::Reads(Reads::Role(b)));
    assert_eq!(app.pages().placements()[1].time, TimeMode::Range { from: 150, to: 170 }, "a range half outside is clipped to the recording");
    set(&mut app, 1, Change::Reads(Reads::Shown));
    set(&mut app, 1, Change::Time(TimeMode::Range { from: 100, to: 140 }));
    set(&mut app, 1, Change::Reads(Reads::Role(b)));
    assert_eq!(app.pages().placements()[1].time, TimeMode::Follow, "wholly outside resets to the view's default time");
    set(&mut app, 0, Change::Time(TimeMode::Pin(110)));
    set(&mut app, 0, Change::Reads(Reads::Role(b)));
    assert_eq!(app.pages().placements()[0].time, TimeMode::Follow);
    let before = app.notices().shown().len();
    set(&mut app, 1, Change::Reads(Reads::Shown));
    assert_eq!(app.notices().shown().len(), before, "and says nothing about it");
}

#[test]
fn the_clock_spans_the_shown_campaign_and_only_the_campaigns_this_page_reads() {
    let mut app = start();
    let _a = opened(&mut app, 0, 100, 200);
    let b = opened(&mut app, 1, 150, 400);
    assert_eq!(app.playback().extent(), Some(Extent { first: 100, last: 200 }), "a loaded campaign no widget reads leaves the clock alone");
    set(&mut app, 1, Change::Reads(Reads::Role(b)));
    assert_eq!(app.playback().extent(), Some(Extent { first: 100, last: 400 }));
    assert_eq!(app.compare().unwrap().place(b, 300.0), Place::Hour(300));
    set(&mut app, 1, Change::Reads(Reads::Shown));
    assert_eq!(app.playback().extent(), Some(Extent { first: 100, last: 200 }));
}

#[test]
fn choosing_a_library_recording_opens_it_without_showing_it_and_assigns_the_widget_once_it_has_opened() {
    let mut app = start();
    let a = opened(&mut app, 0, 100, 200);
    let id = app.pages().placements()[1].id;
    let path = PathBuf::from("campaign-1.battleplan");
    let effects = app.step(AppEvent::Assign(id, path.clone())).effects();
    let (b, token) = token_of(&effects).expect("the recording is opened");
    assert_eq!(app.campaigns().shown_role(), Some(a), "it is not shown");
    assert_eq!(app.pages().placements()[1].reads, Reads::Shown, "nothing is assigned before it opens");
    reply(&mut app, b, token, &path, 150, 400);
    assert_eq!(app.pages().placements()[1].reads, Reads::Role(b));
    assert_eq!(app.campaigns().shown_role(), Some(a));
    let other = app.pages().placements()[0].id;
    let another = PathBuf::from("campaign-2.battleplan");
    let (c, token) = token_of(&app.step(AppEvent::Assign(other, another.clone())).effects()).unwrap();
    let mut moved = app.clone();
    assert!(moved.step(AppEvent::Pages(PagesEvent::Show(PageId("land".into())))).applied());
    assert_eq!(moved.pages().placements()[0].id, other);
    reply(&mut moved, c, token, &another, 150, 400);
    assert_eq!(moved.pages().placements()[0].reads, Reads::Shown, "the widget with the same id on another page keeps its campaign");
    app.step(AppEvent::Campaign(c, CampaignEvent::NotOpened { token, why: "broken".into(), gone: false }));
    assert_eq!(app.pages().placements()[0].reads, Reads::Shown, "a recording that did not open assigns nothing");
    assert!(app.step(AppEvent::Assign(other, path)).applied(), "a loaded recording is assigned at once");
    assert_eq!(app.pages().placements()[0].reads, Reads::Role(b));
}

#[test]
fn a_campaign_unloaded_while_a_widget_reads_it_keeps_the_choice_and_is_read_again_when_loaded_again() {
    let mut app = start();
    let _a = opened(&mut app, 0, 100, 200);
    let b = opened(&mut app, 1, 150, 400);
    set(&mut app, 1, Change::Reads(Reads::Role(b)));
    assert!(app.step(AppEvent::Campaign(b, CampaignEvent::Close)).applied());
    assert_eq!(app.pages().placements()[1].reads, Reads::Role(b), "the layout keeps the widget's campaign");
    assert_eq!(app.playback().extent(), Some(Extent { first: 100, last: 200 }), "an unloaded campaign leaves the clock");
    assert_eq!(app.compare().unwrap().extent(b), None);
    let again = opened(&mut app, 1, 150, 400);
    assert_eq!(again, b, "loading it again fills the slot the widget reads");
    assert_eq!(app.compare().unwrap().place(b, 300.0), Place::Hour(300));
    assert_eq!(app.playback().extent(), Some(Extent { first: 100, last: 400 }));
}

#[test]
fn a_widget_reading_another_campaign_takes_its_dates_and_its_hour_now_from_that_campaign_through_the_alignment() {
    use crate::app::Start;
    use crate::notice::Restored;
    use crate::settings::{PathSyntax, Settings};
    let mut document = start().pages().document().clone();
    let shown = document.shown.clone();
    let page = document.pages.iter_mut().find(|page| page.id == shown).unwrap();
    let layout = page.layout_mut();
    layout.alignment = Alignment::Anchors(BTreeMap::from([(A, 10), (B, 0)]));
    layout.placements[0].reads = Reads::Role(Role(2));
    layout.placements[1].reads = Reads::Role(B);
    let mut settings = Settings::default();
    settings.folders.recordings = Some(PathBuf::from("/recordings"));
    let start = Start { catalogue: super::pages::catalogue(), pages: Restored::Read(document), settings: Restored::Read(settings), notes: Restored::Missing, updates_off: None, content_ready: true, launch: None, session: Default::default(), set_aside: Default::default(), paths: PathSyntax::Unix, grid: super::app::GRID };
    let (mut app, _) = App::new(start);
    assert_eq!(opened(&mut app, 0, 100, 200), A);
    assert_eq!(opened(&mut app, 1, 5000, 5100), B);
    assert_eq!(opened(&mut app, 2, 300, 400), Role(2));
    assert!(app.step(AppEvent::Playback(crate::playback::PlaybackEvent::Seek(130))).applied());
    let (branch, now) = app.read_by(Reads::Shown).unwrap();
    assert_eq!((branch.extent, now), (Extent { first: 100, last: 200 }, Some(130)), "the shown campaign's own dates and the clock's hour");
    let (branch, now) = app.read_by(Reads::Role(B)).unwrap();
    assert_eq!((branch.extent, now), (Extent { first: 5000, last: 5100 }, Some(5020)), "a date range or pin is chosen among the compared campaign's dates, and now is its aligned hour");
    let (branch, now) = app.read_by(Reads::Role(Role(2))).unwrap();
    assert_eq!((branch.extent, now), (Extent { first: 300, last: 400 }, None), "a campaign the anchors do not align has its dates but no hour now");

    use crate::export::{ExportEffect, ExportEvent, MIXED_CAMPAIGNS, Shape, Target};
    let id = app.pages().placements()[1].id;
    app.step(AppEvent::TimelineSpan(Some(Extent { first: 120, last: 140 })));
    app.step(AppEvent::ExportOf(Target::Widget(shown.clone(), id)));
    let [AppEffect::Export(ExportEffect::RenderPreview { ref job, .. })] = app.step(AppEvent::Export(ExportEvent::Preview)).effects()[..] else { panic!() };
    let source = app.campaigns().slot(B).unwrap();
    let (recording, branch) = source.shown().unwrap();
    assert_eq!(job.bound_recording(app.campaigns()), Some((B, recording)));
    assert_eq!((job.branch, job.extent), (branch.id, branch.extent));
    assert_eq!((job.config.from, job.config.to, job.config.at), (5010, 5030, 5020.0));
    assert_eq!(app.campaigns().shown_role(), Some(A));
    let mut page = job.clone();
    page.target = Target::Page(shown);
    assert_eq!(page.source_role(app.pages(), A), Err(MIXED_CAMPAIGNS));
    page.config.shape = Shape::Tall;
    page.framed.layout.widgets = vec![id];
    assert_eq!(page.source_role(app.pages(), A), Ok(B), "only the widgets in the export determine its campaign");
    app.step(AppEvent::Export(ExportEvent::Destination("/videos/out.mp4".into())));
    let [AppEffect::Export(ExportEffect::Start { ref job, .. })] = app.step(AppEvent::Export(ExportEvent::Start)).effects()[..] else { panic!() };
    assert_eq!(job.framed.reader.as_ref().unwrap().role, B);
    assert_eq!(job.framed.hour, 5020);
}
