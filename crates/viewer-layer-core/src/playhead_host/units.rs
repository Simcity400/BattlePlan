use playhead::{Timeline, pages::Pages};
use replay_columnar::state::Kind;
use std::sync::Arc;

pub struct Units {
    pub name: String,
    pub pages: Arc<dyn Pages>,
    pub timeline: Timeline,
    pub kinds: Arc<Vec<Vec<Kind>>>,
}
