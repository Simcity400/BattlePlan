use std::fmt::Debug;
use std::hash::Hash;

use scene_marks::{Point, Rect};

use crate::ctx::Ctx;
use crate::out::Out;
use crate::tooltip::Tooltip;

pub trait Family {
    type Model: crate::model::Model;
    type State: Clone + Default + PartialEq + Debug;
    type Layout;
    type Target: Clone + Eq + Hash + Debug + 'static;

    const FADES_IN_PLAY: bool = true;

    fn played(state: &mut Self::State, hour: Option<i32>) -> bool {
        let _ = (state, hour);
        false
    }

    fn expanded(state: &mut Self::State, on: bool) -> bool {
        let _ = (state, on);
        false
    }

    fn changed_level(_before: &Self::State, _after: &Self::State) -> bool {
        false
    }

    fn running(state: &mut Self::State, on: bool) -> bool {
        let _ = (state, on);
        false
    }

    fn layout(model: &Self::Model, next: Option<&Self::Model>, state: &Self::State, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, Self>>) -> Self::Layout;

    fn marks(model: &Self::Model, layout: &Self::Layout, state: &Self::State, cx: &Ctx<'_>, out: &mut Out<Self::Target>);

    fn natural(model: &Self::Model, layout: &Self::Layout, state: &Self::State) -> Option<crate::natural::Natural> {
        let _ = (model, layout, state);
        Some(crate::natural::Natural::FILLS)
    }

    fn reduce(
        model: &Self::Model,
        layout: &Self::Layout,
        state: &Self::State,
        input: &Input<Self::Target>,
        cx: &Ctx<'_>,
    ) -> (Self::State, Vec<Intent>);

    fn wheels(layout: &Self::Layout, at: Point) -> bool {
        let _ = (layout, at);
        false
    }

    fn pointed(model: &Self::Model, state: &Self::State, layout: &Self::Layout) -> Option<Self::Target>;

    fn list(state: &mut Self::State) -> Option<&mut crate::list::ListState<Self::Target>> {
        let _ = state;
        None
    }

    fn rest(model: &Self::Model, layout: &Self::Layout, state: &mut Self::State, rest: &Rest<Self::Target>) -> bool {
        let _ = (model, layout);
        let Some(list) = Self::list(state) else { return false };
        let hover = rest.over.as_ref().map(|h| h.target.clone());
        let changed = list.hover != hover;
        if changed {
            list.hover = hover;
        }
        changed
    }

    fn settle(model: &Self::Model, layout: &Self::Layout, state: &Self::State) -> Self::State {
        let _ = (model, layout);
        state.clone()
    }

    fn scroll(state: &mut Self::State) -> Option<&mut crate::list::Scroll> {
        Self::list(state).map(|l| &mut l.scroll)
    }

    fn scroll_x(state: &mut Self::State) -> Option<&mut f32> {
        let _ = state;
        None
    }

    fn drawn(model: &Self::Model, layout: &Self::Layout) -> Vec<crate::fact::Drawn>;

    fn unshown(model: &Self::Model, layout: &Self::Layout, shown: &dyn Fn(&crate::Art) -> bool) -> Vec<crate::fact::Drawn> {
        let _ = (model, layout, shown);
        Vec::new()
    }

    fn outlives_art(model: &Self::Model, layout: &Self::Layout, cx: &Ctx<'_>) -> bool {
        let _ = (model, layout, cx);
        false
    }

    fn tooltip(model: &Self::Model, layout: &Self::Layout, target: &Self::Target, posed: Option<Rect>) -> Option<Tooltip>;

    fn rows_in(model: &Self::Model, layout: &Self::Layout, room: Rect) -> Option<u32> {
        let _ = (model, layout, room);
        None
    }

    fn back(model: Option<&Self::Model>, state: &Self::State) -> Option<crate::frame::Drill> {
        let _ = (model, state);
        None
    }

    fn body_heading(_model: &Self::Model) -> Option<&str> {
        None
    }

    fn body_total(_layout: &Self::Layout) -> Option<Rect> {
        None
    }

    fn back_disc(_layout: &Self::Layout) -> Option<Rect> {
        None
    }

    fn foot(model: &Self::Model, state: &Self::State, cx: &Ctx<'_>) -> crate::frame::Foot {
        let _ = (model, state, cx);
        crate::frame::Foot::default()
    }

    fn in_view(model: &Self::Model, state: &Self::State, layout: &Self::Layout) -> Option<crate::frame::Foot> {
        let _ = (model, state, layout);
        None
    }

    fn stops(model: &Self::Model, layout: &Self::Layout) -> Vec<(Self::Target, Rect)> {
        let _ = (model, layout);
        Vec::new()
    }

    fn empty(model: &Self::Model, layout: &Self::Layout) -> bool {
        let _ = (model, layout);
        false
    }

    fn drillable(model: &Self::Model) -> Option<&crate::drill::Drillable> {
        let _ = model;
        None
    }

    fn moved(model: &Self::Model) -> Option<&str> {
        Self::drillable(model).and_then(|d| d.moved.as_deref())
    }

    fn kept(model: &Self::Model) -> Option<(i32, &crate::drill::Kept)> {
        let _ = model;
        None
    }

    fn leave(state: &Self::State) -> Self::State {
        state.clone()
    }

    fn drawn_view(model: &Self::Model, layout: &Self::Layout) -> Option<crate::frame::ViewDrawn> {
        let _ = (model, layout);
        None
    }

    fn other_views_refused(model: &Self::Model, state: &Self::State, body: Rect, cx: &Ctx<'_>) -> Vec<(&'static str, &'static str)> {
        let _ = (model, state, body, cx);
        Vec::new()
    }

    fn held_options(model: &Self::Model, state: &Self::State) -> Vec<crate::hold::HeldOption> {
        let _ = (model, state);
        Vec::new()
    }

    fn root_of(model: Option<&Self::Model>, state: &Self::State) -> Vec<String> {
        let _ = (model, state);
        Vec::new()
    }

    fn rooted(state: &Self::State, root: &[String]) -> Self::State {
        let _ = root;
        state.clone()
    }

    fn holding(state: &Self::State, drill: &[String]) -> Option<Self::State> {
        let _ = (state, drill);
        None
    }

    fn retime(model: &Self::Model, layout: &Self::Layout, hour: i32) -> Option<<Self::Model as crate::model::Model>::Delta> {
        let _ = (model, layout, hour);
        None
    }
}

pub struct Previous<'a, F: Family + ?Sized> {
    pub model: &'a F::Model,
    pub next: Option<&'a F::Model>,
    pub state: &'a F::State,
    pub body: Rect,
    pub layout: F::Layout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    Primary,
    Secondary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Nav {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Activate,
    Menu,
    Escape,
    Char(char),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit<T> {
    pub target: T,
    pub rect: Rect,
    pub local: Point,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rest<T> {
    pub at: Point,
    pub over: Option<Hit<T>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Step {
    #[default]
    Free,
    Notches(i32),
    Pages(i32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Input<T> {
    Move { at: Point, over: Option<Hit<T>> },
    Leave,
    Press { at: Point, over: Option<Hit<T>>, button: Button },
    Release { at: Point, over: Option<Hit<T>>, button: Button },
    Wheel { at: Point, delta: Point, step: Step },
    Key { nav: Nav, mods: Mods, time_ms: u64 },
    Focus { on: bool },
}

pub use widget_data::family::{DetailSubject, Endpoint, Intent, Open};
