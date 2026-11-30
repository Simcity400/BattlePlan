use crate::check::Explore;
use crate::frame::{Frames, FramesEffect, FramesEvent, Place, Popover, UNDO_SECONDS};
use crate::layout::{LayoutId, PageId};
use crate::layout::{Change, PlacementId, TimeMode};
use crate::machine::{Ignored, Machine, Outcome};

use super::pages::{catalogue, view};

fn place(page: u32) -> Place {
    Place { page: PageId(format!("p{page}")), layout: LayoutId(1), draft: None }
}

fn placement(id: u32, zoom: u16) -> crate::layout::Placement {
    let mut placement = catalogue().placement(&view("bars"), PlacementId(id), None).unwrap();
    placement.zoom = zoom;
    placement
}

#[test]
fn widget_frames_keep_one_popover_and_a_timed_undo_and_never_stick() {
    Explore::<Frames> {
        seed: 0xf2a3_e5e5,
        cases: 512,
        start: || Frames::new(place(0)),
        decode: |_, choice, pick| {
            let id = PlacementId(pick % 3);
            let popover = [Popover::Settings, Popover::Countries, Popover::Time, Popover::View][pick as usize / 3 % 4];
            match choice % 11 {
                10 => FramesEvent::Shown(place(pick % 2)),
                0 | 1 => FramesEvent::Open(id, popover),
                2 => FramesEvent::Close,
                9 => FramesEvent::Chosen(id, Change::Countries(crate::layout::Countries::Tags(vec!["GER".into()]))),
                3 => FramesEvent::Set(id, [Change::Time(TimeMode::Follow), Change::Zoom(120), Change::Time(TimeMode::Pin(3))][pick as usize / 12 % 3].clone()),
                4 => FramesEvent::Reset { current: placement(id.0, [100, 150][pick as usize / 12 % 2]), default: placement(id.0, 100) },
                5 => FramesEvent::Undo,
                6 | 7 => FramesEvent::Tick([0.016, 2.5, 7.0, f64::NAN][pick as usize % 4]),
                _ => FramesEvent::Gone(id),
            }
        },
        users: |_| vec![FramesEvent::Close],
        holds: |frames| {
            if let Frames::Undoable { left, .. } = frames {
                assert!(*left > 0.0 && *left <= UNDO_SECONDS);
            }
        },
    }
    .run();
}

#[test]
fn a_reset_can_be_undone_for_six_seconds_of_ticks() {
    let mut frames = Frames::new(place(0));
    let before = placement(1, 150);
    let reset = frames.step(FramesEvent::Reset { current: before.clone(), default: placement(1, 100) }).effects();
    assert_eq!(reset, [FramesEffect::Change(PlacementId(1), Change::Settings(placement(1, 100)))]);
    frames.step(FramesEvent::Tick(UNDO_SECONDS - 0.5));
    assert_eq!(frames.step(FramesEvent::Undo).effects(), [FramesEffect::Change(PlacementId(1), Change::Settings(before.clone()))]);
    frames.step(FramesEvent::Reset { current: before, default: placement(1, 100) });
    frames.step(FramesEvent::Tick(UNDO_SECONDS));
    assert_eq!(frames.step(FramesEvent::Undo), Outcome::Ignored(Ignored::NotNow), "the undo lapses with its six seconds");
}

#[test]
fn choosing_follow_or_the_whole_campaign_closes_the_time_popover() {
    let mut frames = Frames::new(place(0));
    frames.step(FramesEvent::Open(PlacementId(2), Popover::Time));
    frames.step(FramesEvent::Set(PlacementId(2), Change::Time(TimeMode::Pin(4))));
    assert_eq!(frames.kind(), "open");
    frames.step(FramesEvent::Set(PlacementId(2), Change::Time(TimeMode::Campaign)));
    assert_eq!(frames, Frames::new(place(0)));
}

#[test]
fn an_undo_or_a_popover_ends_when_its_page_or_layout_is_no_longer_shown() {
    let mut frames = Frames::new(place(0));
    frames.step(FramesEvent::Reset { current: placement(1, 150), default: placement(1, 100) });
    assert!(frames.step(FramesEvent::Shown(place(1))).applied());
    assert_eq!(frames.step(FramesEvent::Undo), Outcome::Ignored(Ignored::NotNow), "the undo was made on another page");
    frames.step(FramesEvent::Open(PlacementId(1), Popover::Settings));
    frames.step(FramesEvent::Shown(Place { layout: LayoutId(2), ..place(1) }));
    assert_eq!(frames.kind(), "resting", "another layout of the same page ends the popover too");
}
