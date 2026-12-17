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
                crate::map::Recovery::Folders => Body::Choose { choice: Choice::Row { prompt: Some(crate::map::COULD_NOT_OPEN.to_owned()), action: crate::map::SET_UP_MAP } },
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
        (Shows::Live, widget_data::Intent::State(Action::Choose(label))) if *label == crate::map::SET_UP_MAP => Some(AppEvent::Go(app_state::app::Location::Settings(app_state::app::Section::Folders))),
        _ => None,
    }
}
