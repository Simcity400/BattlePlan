use std::sync::Arc;

use crate::model::RowKey;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionHold {
    pub option: Arc<str>,
    pub why: Arc<str>,
    pub open: Vec<RowKey>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HeldOption {
    pub option: Arc<str>,
    pub why: Arc<str>,
}

impl OptionHold {
    pub fn new(option: &str, why: &str, open: Vec<RowKey>) -> Self {
        Self { option: option.into(), why: why.into(), open }
    }

    pub fn held(&self, open_here: impl Fn(&RowKey) -> bool) -> Option<HeldOption> {
        (!self.open.iter().any(open_here)).then(|| HeldOption { option: Arc::clone(&self.option), why: Arc::clone(&self.why) })
    }
}
