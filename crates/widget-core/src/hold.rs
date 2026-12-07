use std::sync::Arc;

use crate::model::{Codec, CodecError, Reader, RowKey, Writer};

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

impl Codec for OptionHold {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.option);
        w.str(&self.why);
        w.list(&self.open, |w, key| key.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Self { option: r.str()?, why: r.str()?, open: r.list(RowKey::decode)? })
    }
}
