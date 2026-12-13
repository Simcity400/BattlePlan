use std::sync::Arc;

use crate::check::Explore;
use crate::details::{place, Area, Clock, DetailId, Details, DetailsEffect, DetailsEvent, Fit, Opening, Origin, Owner, Read, ReadKey, Reads, Shown, CASCADE, GAP, HEADER, REACH};
use crate::layout::PlacementId;
use crate::machine::{Ignored, Machine, Outcome};
use crate::session::RecordingId;

fn shown(branch: u64) -> Shown {
    Shown { recording: RecordingId("one campaign".into()), revision: "r1".into(), branch }
}

fn opening(shown: &Shown, subject: &str, fit: Fit, pauses: bool, playing: bool) -> Opening {
    Opening {
        endpoint: "flow:others".into(),
        subject: subject.into(),
        title: format!("{subject} partners"),
        from: Origin::Widget { placement: PlacementId(3), key: 7 },
        source: Some(Area::new(100.0, 100.0, 40.0, 20.0)),
        size: (300.0, 200.0),
        fit,
        shown: shown.clone(),
        hour: 24,
        stamp: 5,
        parent: None,
        pauses,
        playing,
        clock: Default::default(),
    }
}

pub fn sendable(shown: &Shown) -> Vec<DetailsEvent> {
    vec![
        DetailsEvent::Open(opening(shown, "L", Fit::Anchored, false, false)),
        DetailsEvent::Open(opening(shown, "B", Fit::Centred, true, true)),
        DetailsEvent::Raise(DetailId(1)),
        DetailsEvent::Drag { id: DetailId(1), dx: 12.0, dy: -4.0 },
        DetailsEvent::Resize { id: DetailId(1), rect: Area::new(100.0, 100.0, 500.0, 400.0) },
        DetailsEvent::Home(DetailId(1)),
        DetailsEvent::Close(DetailId(1)),
        DetailsEvent::Escape,
        DetailsEvent::Viewport(Area::new(0.0, 40.0, 1280.0, 700.0)),
    ]
}

fn viewport() -> Area {
    Area::new(0.0, 0.0, 1280.0, 800.0)
}

fn ready() -> Details {
    let mut details = Details::default();
    details.step(DetailsEvent::Shown(Some(shown(1))));
    details.step(DetailsEvent::Viewport(viewport()));
    details
}

fn opened(details: &mut Details, opening: Opening) -> DetailId {
    match details.step(DetailsEvent::Open(opening)).effects().last() {
        Some(DetailsEffect::Focus(id)) => *id,
        other => panic!("an opening focuses its window: {other:?}"),
    }
}

#[test]
fn detail_windows_keep_one_order_a_reachable_header_and_a_lease_only_while_pausing_windows_are_open() {
    Explore::<Details> {
        seed: 0xd1_0d_e7a1,
        cases: 512,
        start: ready,
        decode: |details, choice, pick| {
            let id = details.windows().get(pick as usize % details.windows().len().max(1)).map_or(DetailId(u64::from(pick % 4)), |window| window.id);
            let fit = [Fit::Anchored, Fit::Centred, Fit::Popup][pick as usize % 3];
            match choice % 12 {
                0 | 1 => DetailsEvent::Open(Opening {
                    clock: if pick % 3 == 0 { Clock::Playhead } else { Clock::Fixed },
                    ..opening(&shown(u64::from(pick % 5 == 0) + 1), ["A", "B", "C"][pick as usize / 3 % 3], fit, pick % 2 == 0, pick % 4 < 2)
                }),
                2 => DetailsEvent::Raise(id),
                3 => DetailsEvent::Drag { id, dx: [f32::NAN, -5000.0, 30.0, 0.0][pick as usize % 4], dy: [9000.0, -12.0, 0.0][pick as usize % 3] },
                4 => DetailsEvent::Home(id),
                5 => DetailsEvent::Close(id),
                6 => DetailsEvent::Escape,
                7 => DetailsEvent::Viewport([Area::new(0.0, 0.0, 640.0, 360.0), viewport(), Area::new(0.0, 0.0, 0.0, 10.0)][pick as usize % 3]),
                8 => DetailsEvent::Shown(Some(Shown { revision: ["r1", "r2"][pick as usize / 3 % 2].into(), ..shown(u64::from(pick % 3)) })),
                9 => DetailsEvent::Resize { id, rect: [Area::new(-400.0, 900.0, 3000.0, 2000.0), Area::new(200.0, 100.0, 560.0, 700.0), Area::new(0.0, 0.0, f32::NAN, 10.0)][pick as usize % 3] },
                10 => DetailsEvent::Playhead([24, 30, 99][pick as usize % 3]),
                _ => DetailsEvent::Transport,
            }
        },
        users: |details| details.windows().iter().map(|window| DetailsEvent::Close(window.id)).collect(),
        holds: |details| {
            let view = details.viewport().unwrap_or(viewport());
            for window in details.windows() {
                assert!(window.rect.y >= view.y && window.rect.y <= (view.bottom() - HEADER).max(view.y), "the header stays inside: {window:?}");
                assert!(window.rect.right() >= view.x + REACH.min(window.rect.w) - 0.01 && window.rect.x <= view.right(), "a grip stays reachable: {window:?}");
                assert!(window.parent.is_none_or(|parent| details.window(parent).is_some()), "no orphan child");
            }
            assert!(!details.leased() || details.windows().iter().any(|window| window.pauses), "a lease needs an open pausing window");
            let mut ids: Vec<_> = details.windows().iter().map(|window| window.id).collect();
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), details.windows().len(), "one entry per window");
        },
    }
    .run();
}

#[test]
fn a_following_popup_moves_with_the_playhead_and_a_fixed_one_keeps_its_hour() {
    let mut details = ready();
    let moving = opened(&mut details, Opening { clock: Clock::Playhead, ..opening(&shown(1), "A", Fit::Anchored, false, false) });
    let kept = opened(&mut details, opening(&shown(1), "B", Fit::Anchored, false, false));
    assert!(details.step(DetailsEvent::Playhead(30)).applied());
    assert_eq!((details.window(moving).unwrap().hour, details.window(kept).unwrap().hour), (30, 24));
    assert_eq!(details.step(DetailsEvent::Playhead(30)), Outcome::Ignored(Ignored::Unchanged), "the same hour moves nothing");
}

#[test]
fn a_small_panel_opens_below_its_mark_flips_above_at_the_bottom_and_stays_inside_the_viewport() {
    let view = viewport();
    let below = place((300.0, 200.0), Fit::Anchored, Some(Area::new(100.0, 100.0, 40.0, 20.0)), None, view);
    assert_eq!(below, Area::new(100.0, 120.0 + GAP, 300.0, 200.0));
    let flipped = place((300.0, 200.0), Fit::Anchored, Some(Area::new(100.0, 700.0, 40.0, 20.0)), None, view);
    assert_eq!(flipped, Area::new(100.0, 700.0 - GAP - 200.0, 300.0, 200.0));
    let right = place((300.0, 200.0), Fit::Anchored, Some(Area::new(1200.0, 100.0, 60.0, 20.0)), None, view);
    assert_eq!(right.right(), 1260.0, "a mark near the right edge aligns the panel's right edge with it");
    let huge = place((5000.0, 5000.0), Fit::Anchored, Some(Area::new(10.0, 10.0, 5.0, 5.0)), None, view);
    assert_eq!(huge, view, "header and body are clamped into the viewport");
    let centred = place((600.0, 400.0), Fit::Centred, Some(Area::new(10.0, 10.0, 5.0, 5.0)), None, view);
    assert_eq!(centred, Area::new(340.0, 200.0, 600.0, 400.0), "a battle-sized panel is centred whatever its source");
    let child = place((300.0, 200.0), Fit::Anchored, None, Some(Area::new(50.0, 60.0, 300.0, 200.0)), view);
    assert_eq!((child.x, child.y), (50.0 + CASCADE, 60.0 + CASCADE));
}

#[test]
fn a_resized_window_takes_its_new_rect_as_home_inside_the_viewport() {
    let mut details = ready();
    let id = opened(&mut details, opening(&shown(1), "B", Fit::Centred, true, false));
    let narrower = Area::new(360.0, 45.0, 560.0, 709.0);
    assert_eq!(details.step(DetailsEvent::Resize { id, rect: narrower }), Outcome::none());
    assert_eq!((details.window(id).unwrap().rect, details.window(id).unwrap().home), (narrower, narrower));
    assert_eq!(details.step(DetailsEvent::Resize { id, rect: narrower }), Outcome::Ignored(Ignored::Unchanged));
    details.step(DetailsEvent::Resize { id, rect: Area::new(-50.0, -50.0, 5000.0, 5000.0) });
    assert_eq!(details.window(id).unwrap().rect, viewport(), "a window larger than the app fills it");
    assert_eq!(details.step(DetailsEvent::Resize { id: DetailId(99), rect: narrower }), Outcome::Ignored(Ignored::Stale));
}

#[test]
fn raise_drag_and_escape_keep_one_order_and_focus_returns_to_the_source() {
    let mut details = ready();
    let first = opened(&mut details, opening(&shown(1), "A", Fit::Anchored, false, false));
    let second = opened(&mut details, opening(&shown(1), "B", Fit::Anchored, false, false));
    assert_eq!(details.top().map(|window| window.id), Some(second));
    assert_eq!(details.step(DetailsEvent::Raise(first)).effects(), [DetailsEffect::Focus(first)]);
    let order: Vec<_> = details.windows().iter().map(|window| window.id).collect();
    assert_eq!(order, [second, first], "raising moves a window to the top of the one order");
    let before = details.window(first).unwrap().rect;
    details.step(DetailsEvent::Drag { id: first, dx: 40.0, dy: 30.0 });
    assert_eq!(details.window(first).unwrap().rect, Area { x: before.x + 40.0, y: before.y + 30.0, ..before });
    details.step(DetailsEvent::Drag { id: first, dx: 0.0, dy: -5000.0 });
    assert_eq!(details.window(first).unwrap().rect.y, 0.0, "the title bar can't be dragged off the top");
    details.step(DetailsEvent::Home(first));
    assert_eq!(details.window(first).unwrap().rect, before);
    let menu = Opening { parent: Some(first), from: Origin::Detail { id: first, key: 9 }, ..opening(&shown(1), "menu", Fit::Popup, false, false) };
    let menu = opened(&mut details, menu);
    details.step(DetailsEvent::Raise(second));
    assert_eq!(
        details.step(DetailsEvent::Escape).effects(),
        [DetailsEffect::Closed { ids: vec![menu], back: Origin::Detail { id: first, key: 9 } }],
        "Escape closes the top popup before the top window"
    );
    assert_eq!(details.step(DetailsEvent::Escape).effects(), [DetailsEffect::Closed { ids: vec![second], back: Origin::Widget { placement: PlacementId(3), key: 7 } }]);
    let child = opened(&mut details, Opening { parent: Some(first), ..opening(&shown(1), "child", Fit::Anchored, false, false) });
    assert_eq!(details.step(DetailsEvent::Close(first)).effects(), [DetailsEffect::Closed { ids: vec![first, child], back: Origin::Widget { placement: PlacementId(3), key: 7 } }], "closing a parent closes its children");
    assert_eq!(details.step(DetailsEvent::Escape), Outcome::Ignored(Ignored::NotNow));
}

#[test]
fn an_opening_from_another_history_is_stale_and_a_history_change_closes_every_window() {
    let mut details = ready();
    assert_eq!(details.step(DetailsEvent::Open(opening(&shown(2), "A", Fit::Anchored, false, false))), Outcome::Ignored(Ignored::Stale), "a late callback from another branch is refused");
    let a = opened(&mut details, opening(&shown(1), "A", Fit::Anchored, false, false));
    assert_eq!(opened(&mut details, opening(&shown(1), "A", Fit::Anchored, false, false)), a, "the same subject at the same hour raises the open window");
    assert_eq!(details.windows().len(), 1);
    assert_eq!(details.step(DetailsEvent::Shown(Some(shown(2)))).effects(), [DetailsEffect::Closed { ids: vec![a], back: Origin::Widget { placement: PlacementId(3), key: 7 } }]);
    assert!(details.windows().is_empty());
    let mut none = Details::default();
    assert!(matches!(none.step(DetailsEvent::Open(opening(&shown(1), "A", Fit::Anchored, false, false))), Outcome::Refused(_)));
}

#[test]
fn the_newest_revision_of_the_shown_history_keeps_every_window_and_its_lease() {
    let mut details = ready();
    let a = opened(&mut details, opening(&shown(1), "A", Fit::Centred, true, true));
    assert!(details.leased());
    let newer = Shown { revision: "r2".into(), ..shown(1) };
    assert_eq!(details.step(DetailsEvent::Shown(Some(newer.clone()))), Outcome::none(), "the recorder rewrote the recording and the app reopened it: the same history, so no window closes");
    assert_eq!((details.windows().iter().map(|window| window.id).collect::<Vec<_>>(), details.leased()), (vec![a], true));
    assert_eq!(details.step(DetailsEvent::Open(opening(&shown(1), "B", Fit::Anchored, false, false))), Outcome::Ignored(Ignored::Stale), "an opening asked of the older revision is late");
    assert!(matches!(details.step(DetailsEvent::Open(opening(&newer, "B", Fit::Anchored, false, false))).effects().last(), Some(DetailsEffect::Focus(_))));
}

#[test]
fn the_pause_lease_resumes_only_a_pause_the_host_still_owns() {
    let mut details = ready();
    let battle = details.step(DetailsEvent::Open(opening(&shown(1), "one", Fit::Centred, true, true))).effects();
    assert_eq!(battle.first(), Some(&DetailsEffect::Pause), "the first battle viewer pauses a playing campaign");
    let one = details.top().unwrap().id;
    let two = opened(&mut details, opening(&shown(1), "two", Fit::Centred, true, false));
    assert!(details.leased());
    assert_eq!(details.step(DetailsEvent::Close(one)).effects(), [DetailsEffect::Closed { ids: vec![one], back: Origin::Widget { placement: PlacementId(3), key: 7 } }], "dismissing one battle can't resume under another");
    assert!(details.step(DetailsEvent::Close(two)).effects().contains(&DetailsEffect::Resume), "the last owned close resumes");
    details.step(DetailsEvent::Open(opening(&shown(1), "three", Fit::Centred, true, true)));
    let three = details.top().unwrap().id;
    details.step(DetailsEvent::Transport);
    assert!(!details.leased(), "an explicit transport change wins");
    assert!(!details.step(DetailsEvent::Close(three)).effects().contains(&DetailsEffect::Resume));
    let paused = details.step(DetailsEvent::Open(opening(&shown(1), "four", Fit::Centred, true, false))).effects();
    assert!(!paused.contains(&DetailsEffect::Pause), "a paused campaign gives no lease");
}

fn key(owner: Owner, hours: (i32, i32)) -> ReadKey {
    ReadKey { owner, descriptor: "naval-battle-details".into(), parameters: "battle=4".into(), hours }
}

#[test]
fn dated_reads_coalesce_to_the_newest_request_and_a_late_reply_never_lands_on_another_row() {
    let mut reads: Reads<u32> = Reads::default();
    let window = Owner::Detail(DetailId(1));
    let old = reads.want(key(window.clone(), (0, 10))).expect("a first read is dispatched");
    assert_eq!(reads.want(key(window.clone(), (0, 10))), None, "an in-flight read is not asked twice");
    let new = reads.want(key(window.clone(), (0, 20))).expect("a newer window is dispatched");
    assert!(!reads.arrived(old, Read::Ready(Arc::new(1))), "the superseded request is retired");
    assert!(reads.arrived(new, Read::Empty));
    assert_eq!(reads.get(&key(window.clone(), (0, 20))), Some(&Read::Empty), "known empty is kept apart from missing");
    let failed = reads.want(key(window.clone(), (0, 30))).unwrap();
    assert!(reads.arrived(failed, Read::Failed("busy".into())));
    assert!(reads.want(key(window.clone(), (0, 30))).is_some(), "a retryable failure is asked again");
    reads.release(&window);
    assert_eq!(reads.held(), 0, "closing releases the window's reads");

    let row = |key: u64| Owner::Hover { placement: PlacementId(2), key };
    let first = reads.want(key(row(1), (12, 12))).unwrap();
    reads.hover(Some(&row(2)));
    let second = reads.want(key(row(2), (12, 12))).unwrap();
    assert!(!reads.arrived(first, Read::Ready(Arc::new(7))), "a late reply for the row left behind is dropped");
    assert!(reads.arrived(second, Read::Missing("not recorded".into())));
    assert_eq!(reads.get(&key(row(1), (12, 12))), None);
}
