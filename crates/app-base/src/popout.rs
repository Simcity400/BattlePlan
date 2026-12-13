use app_state::app::AppEvent;
use app_state::layout::PlacementId;
use app_state::map::{MapEvent, MapSurface, MapView, PopOutEvent, Shows};
use widget_data::Body;
use widget_data::body::{Action, Choice, Failure, Retry};

pub const DECORATED: bool = false;
pub const NO_FORMAT: &str = "The graphics adapter can’t draw the map in the pop-out window.";
pub const NO_PLACING: &str = "This desktop doesn’t let BattlePlan move windows between monitors.";
pub const ONE_MONITOR: &str = "Only one monitor is connected.";

pub struct PopOutFrame {
    pub size: [u32; 2],
    pub pixels_per_point: f32,
    pub focused: bool,
    pub visible: bool,
    pub maximised: bool,
    pub events: Vec<egui::Event>,
}

#[derive(Default)]
pub struct PopOutOutput {
    pub platform: Option<egui::PlatformOutput>,
    pub drawn: bool,
}

pub fn plate(at: MapSurface) -> (&'static str, Option<&'static str>) {
    match at {
        MapSurface::PopOut => (crate::map::IN_POPOUT, Some(crate::map::BRING_BACK)),
        MapSurface::Widget(_) => (crate::map::IN_TILE, Some(crate::map::SHOW_HERE)),
        MapSurface::Battle => (crate::map::IN_BATTLE, None),
        MapSurface::Page => ("", None),
    }
}

pub fn plate_act(at: MapSurface, here: Option<PlacementId>) -> Option<AppEvent> {
    match (at, here) {
        (MapSurface::PopOut, _) => Some(AppEvent::PopOut(PopOutEvent::Close)),
        (MapSurface::Widget(_), Some(here)) => Some(AppEvent::MapHere(here)),
        _ => None,
    }
}

pub fn busy_over(place: Option<MapSurface>, loading: bool) -> Option<MapSurface> {
    match place {
        Some(place @ (MapSurface::Page | MapSurface::Widget(_) | MapSurface::PopOut)) if loading => Some(place),
        _ => None,
    }
}

pub fn tile_sample(sample: playback_clock::Sample, time: Option<app_state::layout::TimeMode>, last: Option<i32>) -> playback_clock::Sample {
    use app_state::layout::TimeMode;
    let held = |hour: i32| playback_clock::Sample {
        position: f64::from(hour),
        playing: false,
        hours_per_second: 0.0,
        generation: 0,
        ..sample
    };
    match (time, last) {
        (Some(TimeMode::Pin(hour)), _) => held(hour),
        (Some(TimeMode::Campaign), Some(last)) => held(last),
        (Some(TimeMode::Range { to, .. }), _) => held(to),
        _ => sample,
    }
}

pub fn tile_body(shows: Shows, map: &MapView, closed: bool, game_set: bool) -> Body {
    match shows {
        Shows::Plate { at } => match plate(at) {
            (title, Some(action)) => Body::Choose { choice: Choice::Row { prompt: Some(title.to_owned()), action } },
            (title, None) => Body::Unavailable { message: title.to_owned() },
        },
        Shows::Live => match map {
            MapView::Failed { why, .. } if !closed => match crate::map::recovery(game_set, why) {
                crate::map::Recovery::Folders => Body::Choose { choice: Choice::Row { prompt: Some(crate::map::COULD_NOT_OPEN.to_owned()), action: crate::map::OPEN_FOLDER_SETTINGS } },
                crate::map::Recovery::Retry => Body::Failed { failure: Failure { reason: Some(crate::map::COULD_NOT_OPEN.to_owned()), detail: why.clone() }, retry: Retry::Render },
            },
            _ => Body::Picture,
        },
        Shows::Nothing => Body::Waiting,
    }
}

pub fn tile_act(placement: PlacementId, shows: Shows, intent: &widget_data::Intent) -> Option<AppEvent> {
    match (shows, intent) {
        (Shows::Plate { at }, widget_data::Intent::State(Action::Choose(label))) if plate(at).1 == Some(*label) => plate_act(at, Some(placement)),
        (Shows::Live, widget_data::Intent::State(Action::Retry(_))) => Some(AppEvent::Map(MapSurface::Widget(placement), MapEvent::Retry)),
        (Shows::Live, widget_data::Intent::State(Action::Choose(label))) if *label == crate::map::OPEN_FOLDER_SETTINGS => Some(AppEvent::Go(app_state::app::Location::Settings(app_state::app::Section::Folders))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_state::map::{Camera, Showing};

    fn failed() -> MapView {
        let showing = Showing { recording: app_state::session::RecordingId("r".into()), path: "r.battleplan".into(), branch: 1, revision: "rev".into(), joins: Default::default() };
        MapView::Failed { camera: Camera::default(), showing, why: "No adapter.".into() }
    }

    #[test]
    fn the_late_picture_dots_are_drawn_over_whichever_place_has_the_map_and_never_over_a_plate() {
        for place in [MapSurface::Page, MapSurface::Widget(PlacementId(2)), MapSurface::PopOut] {
            assert_eq!(busy_over(Some(place), true), Some(place), "a late map in {place:?} shows the dots there");
            assert_eq!(busy_over(Some(place), false), None, "up to three late frames keep the picture with no mark");
        }
        assert_eq!(busy_over(None, true), None, "with no place on screen nothing is drawn");
    }

    #[test]
    fn a_pinned_or_campaign_map_tile_holds_its_own_hour_and_a_following_one_plays_the_clock() {
        use app_state::layout::TimeMode;
        let sample = playback_clock::Sample { branch: 1, position: 40.5, playing: true, hours_per_second: 24.0, generation: 3 };
        assert_eq!(tile_sample(sample, Some(TimeMode::Follow), Some(200)), sample);
        let pinned = tile_sample(sample, Some(TimeMode::Pin(12)), Some(200));
        assert_eq!((pinned.hour(), pinned.playing, pinned.branch), (12, false, 1));
        let scrubbed = playback_clock::Sample { generation: 9, position: 99.0, ..sample };
        assert_eq!(tile_sample(scrubbed, Some(TimeMode::Pin(12)), Some(200)), pinned, "scrubbing the main timeline does not churn a pinned tile's seek generation");
        let ended = tile_sample(sample, Some(TimeMode::Campaign), Some(200));
        assert_eq!((ended.hour(), ended.playing), (200, false));
    }

    #[test]
    fn a_map_tile_plate_names_where_the_map_is_with_one_control_and_its_control_moves_the_one_map() {
        let (tile, other) = (PlacementId(3), PlacementId(4));
        let closed = MapView::Closed { camera: Camera::default(), showing: None };
        let popped = tile_body(Shows::Plate { at: MapSurface::PopOut }, &closed, false, true);
        assert_eq!(popped, Body::Choose { choice: Choice::Row { prompt: Some(crate::map::IN_POPOUT.into()), action: crate::map::BRING_BACK } });
        let text = popped.text(&widget_data::body::Subject { subject: "campaign map".into(), things: "rows".into(), loading_label: None, pinned: false });
        assert_eq!((text.title.as_deref(), text.detail.as_deref(), text.actions.as_slice()), (Some(crate::map::IN_POPOUT), None, &[Action::Choose(crate::map::BRING_BACK)][..]), "the plate names where the map is and offers one control, no sentence");
        let bring = widget_data::Intent::State(Action::Choose(crate::map::BRING_BACK));
        assert_eq!(tile_act(tile, Shows::Plate { at: MapSurface::PopOut }, &bring), Some(AppEvent::PopOut(PopOutEvent::Close)), "bringing the map back closes the pop-out");
        let elsewhere = Shows::Plate { at: MapSurface::Widget(other) };
        assert_eq!(tile_body(elsewhere, &closed, false, true), Body::Choose { choice: Choice::Row { prompt: Some(crate::map::IN_TILE.into()), action: crate::map::SHOW_HERE } });
        assert_eq!(tile_act(tile, elsewhere, &widget_data::Intent::State(Action::Choose(crate::map::SHOW_HERE))), Some(AppEvent::MapHere(tile)), "Show map here moves the map to this tile");
        assert_eq!(tile_act(tile, elsewhere, &bring), None, "a control the plate does not show does nothing");
        assert_eq!(tile_body(Shows::Plate { at: MapSurface::Battle }, &closed, false, true), Body::Unavailable { message: crate::map::IN_BATTLE.into() }, "the battle window gives the map back when it closes, so its plate has no control");
        assert_eq!(tile_body(Shows::Live, &failed(), false, true).retry(), Some(Retry::Render));
        assert_eq!(tile_act(tile, Shows::Live, &widget_data::Intent::State(Action::Retry(Retry::Render))), Some(AppEvent::Map(MapSurface::Widget(tile), MapEvent::Retry)), "Try again on the live tile makes the one map again");
        assert_eq!(tile_body(Shows::Live, &closed, false, true), Body::Picture);
    }

    #[test]
    fn a_map_that_cannot_open_offers_the_recovery_its_cause_needs_and_the_tile_offers_the_same() {
        use crate::map::{Recovery, recovery};
        use dashboard_core::config::{MISSING_GAME, MISSING_USER};
        for (game_set, why, wanted) in [(false, "No adapter.", Recovery::Folders), (true, MISSING_GAME, Recovery::Folders), (true, MISSING_USER, Recovery::Folders), (true, crate::map::DEVICE_LOST, Recovery::Retry), (true, "No adapter.", Recovery::Retry)] {
            assert_eq!(recovery(game_set, why), wanted, "{why} with a game folder set: {game_set}");
        }
        let tile = PlacementId(3);
        let failed_with = |why: &str| match failed() {
            MapView::Failed { camera, showing, .. } => MapView::Failed { camera, showing, why: why.into() },
            other => other,
        };
        assert_eq!(tile_body(Shows::Live, &failed_with(MISSING_GAME), false, true), Body::Choose { choice: Choice::Row { prompt: Some(crate::map::COULD_NOT_OPEN.into()), action: crate::map::OPEN_FOLDER_SETTINGS } }, "a wrong game folder offers the folder settings on the tile");
        assert_eq!(tile_act(tile, Shows::Live, &widget_data::Intent::State(Action::Choose(crate::map::OPEN_FOLDER_SETTINGS))), Some(AppEvent::Go(app_state::app::Location::Settings(app_state::app::Section::Folders))), "and its control opens them");
        assert_eq!(tile_body(Shows::Live, &failed_with(crate::map::DEVICE_LOST), false, true).retry(), Some(Retry::Render), "a lost device offers Try Again");
    }
}
