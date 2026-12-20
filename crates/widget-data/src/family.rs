use std::hash::Hash;
use std::sync::Arc;

use scene_marks::Rect;

use crate::body::Action;
use crate::frame::FrameControl;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Endpoint(pub Arc<str>);

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DetailSubject(pub Arc<str>);

#[derive(Clone, Debug)]
pub struct Open {
    pub endpoint: Endpoint,
    pub subject: DetailSubject,
    pub source: Option<Rect>,
    pub hour: Option<i32>,
}

impl Open {
    pub fn new(endpoint: impl Into<Arc<str>>, subject: impl Into<Arc<str>>) -> Self {
        Open { endpoint: Endpoint(endpoint.into()), subject: DetailSubject(subject.into()), source: None, hour: None }
    }

    pub fn at(self, hour: i32) -> Self {
        Open { hour: Some(hour), ..self }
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
    Copy { text: String },
    IconMenu { at: (i32, i32) },
    Announce(String),
    Drill(crate::drill::Into),
    Rows { option: Arc<str>, keys: Vec<Arc<str>> },
    Collect { into: Arc<str>, option: Arc<str>, key: Arc<str> },
    ChooseColumns,
}

pub const TEMPLATE_COMPARISON_LIMIT: usize = 6;
