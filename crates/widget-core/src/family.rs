use std::fmt::Debug;
use std::hash::Hash;
use std::sync::Arc;

use scene_marks::{Point, Rect};

use crate::body::Action;
use crate::ctx::Ctx;
use crate::frame::FrameControl;
use crate::out::Out;
use crate::tooltip::Tooltip;

pub trait Family {
    type Model: crate::model::Model;
    type State: Clone + Default + PartialEq + Debug;
    type Layout;
    type Target: Clone + Eq + Hash + Debug;
    type Hover: Clone + Default + PartialEq + Debug;

    const FADES_IN_PLAY: bool = true;

    const OWN_CRUMBS: bool = false;

    fn played(state: &mut Self::State, hour: Option<i32>) -> bool {
        let _ = (state, hour);
        false
    }

    fn layout(model: &Self::Model, next: Option<&Self::Model>, state: &Self::State, body: Rect, cx: &Ctx<'_>) -> Self::Layout;

    fn relayout(
        model: &Self::Model,
        next: Option<&Self::Model>,
        state: &Self::State,
        body: Rect,
        cx: &Ctx<'_>,
        previous: Previous<'_, Self>,
    ) -> Self::Layout {
        let _ = previous;
        Self::layout(model, next, state, body, cx)
    }

    fn marks(model: &Self::Model, layout: &Self::Layout, state: &Self::State, cx: &Ctx<'_>, out: &mut Out<Self::Target>);

    fn reduce(
        model: &Self::Model,
        layout: &Self::Layout,
        state: &Self::State,
        input: &Input<Self::Target>,
        cx: &Ctx<'_>,
    ) -> (Self::State, Vec<Intent>);

    fn pointed(model: &Self::Model, state: &Self::State, layout: &Self::Layout) -> Option<Self::Target>;

    fn hover(state: &Self::State) -> Self::Hover {
        let _ = state;
        Self::Hover::default()
    }

    fn hovered(state: &Self::State, hover: Self::Hover) -> Self::State {
        let _ = hover;
        state.clone()
    }

    fn rest(model: &Self::Model, layout: &Self::Layout, hover: &Self::Hover, rest: &Rest<Self::Target>) -> Self::Hover {
        let _ = (model, layout, rest);
        hover.clone()
    }

    fn settle(model: &Self::Model, layout: &Self::Layout, state: &Self::State) -> Self::State {
        let _ = (model, layout);
        state.clone()
    }

    fn drawn(model: &Self::Model, layout: &Self::Layout) -> Vec<crate::fact::Drawn>;

    fn tooltip(model: &Self::Model, layout: &Self::Layout, target: &Self::Target, posed: Option<Rect>) -> Option<Tooltip>;

    fn pinned(state: &Self::State, target: &Self::Target) -> bool {
        let _ = (state, target);
        false
    }

    fn back(model: Option<&Self::Model>, state: &Self::State) -> Option<crate::frame::Drill> {
        let _ = (model, state);
        None
    }

    fn total(model: &Self::Model, state: &Self::State) -> Option<crate::frame::Total> {
        let _ = (model, state);
        None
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
    Pin,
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

#[derive(Clone, Debug, PartialEq)]
pub enum Input<T> {
    Move { at: Point, over: Option<Hit<T>> },
    Leave,
    Press { at: Point, over: Option<Hit<T>>, button: Button },
    Release { at: Point, over: Option<Hit<T>>, button: Button },
    Wheel { at: Point, delta: Point },
    Key { nav: Nav, mods: Mods, time_ms: u64 },
    Focus { on: bool },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Endpoint(pub Arc<str>);

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DetailSubject(pub Arc<str>);

#[derive(Clone, Debug)]
pub struct Open {
    pub endpoint: Endpoint,
    pub subject: DetailSubject,
    pub source: Option<Rect>,
    pub facts: Option<Arc<Tooltip>>,
    pub hour: Option<i32>,
}

impl Open {
    pub fn new(endpoint: impl Into<Arc<str>>, subject: impl Into<Arc<str>>) -> Self {
        Open { endpoint: Endpoint(endpoint.into()), subject: DetailSubject(subject.into()), source: None, facts: None, hour: None }
    }

    pub fn at(self, hour: i32) -> Self {
        Open { hour: Some(hour), ..self }
    }

    pub fn with_facts(self, facts: Tooltip) -> Self {
        Open { facts: Some(Arc::new(facts)), ..self }
    }

    pub fn from(self, source: Rect) -> Self {
        Open { source: Some(source), ..self }
    }
}

impl PartialEq for Open {
    fn eq(&self, other: &Self) -> bool {
        self.endpoint == other.endpoint && self.subject == other.subject
    }
}

impl Eq for Open {}

impl Hash for Open {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.endpoint.hash(state);
        self.subject.hash(state);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Intent {
    Control(FrameControl),
    State(Action),
    OpenDetail(Open),
    Seek { hour: i32 },
    ShowCountry { tag: Arc<str> },
    Copy { text: String },
    Menu { at: Option<(i32, i32)>, subject: Option<Arc<str>>, hour: Option<i32> },
    Announce(String),
    Drill(crate::drill::Into),
    Rows { option: &'static str, keys: Vec<Arc<str>> },
}
