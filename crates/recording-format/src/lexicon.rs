use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::bits::Out;
use crate::envelope::{SectionKind, open_section, section};
use crate::ids::StringId;
use crate::refused::Refused;

#[derive(Clone, Debug, Default)]
pub struct LexiconWriter {
    base: Option<Arc<HashMap<Box<str>, StringId>>>,
    index: HashMap<Box<str>, StringId>,
    count: u32,
    pending: Vec<Box<str>>,
    shared: Option<Arc<Mutex<LexiconWriter>>>,
}

impl LexiconWriter {
    pub fn new() -> LexiconWriter {
        LexiconWriter::default()
    }

    pub fn resumed(lexicon: &Lexicon) -> LexiconWriter {
        Self::resumed_with_extra(lexicon, &[])
    }

    pub(crate) fn resumed_with_extra(lexicon: &Lexicon, extra: &[Box<str>]) -> LexiconWriter {
        let mut base = HashMap::with_capacity(lexicon.strings.len() + extra.len());
        for (at, text) in lexicon.strings.iter().enumerate() {
            base.entry(text.clone()).or_insert(StringId(at as u32));
        }
        let base_len = lexicon.strings.len() as u32;
        for (offset, text) in extra.iter().enumerate() {
            base.entry(text.clone()).or_insert(StringId(base_len + offset as u32));
        }
        LexiconWriter { base: Some(Arc::new(base)), index: HashMap::new(), count: base_len + extra.len() as u32, pending: Vec::new(), shared: None }
    }

    pub(crate) fn shared_view(parent: Arc<Mutex<LexiconWriter>>) -> LexiconWriter {
        let (base, count) = {
            let guard = parent.lock().unwrap_or_else(PoisonError::into_inner);
            (guard.base.clone(), guard.count)
        };
        LexiconWriter { base, index: HashMap::new(), count, pending: Vec::new(), shared: Some(parent) }
    }

    pub(crate) fn known_id(&self, text: &str) -> Option<StringId> {
        self.base.as_deref().and_then(|base| base.get(text)).or_else(|| self.index.get(text)).copied()
    }

    pub fn id(&mut self, text: &str) -> StringId {
        if let Some(id) = self.known_id(text) {
            return id;
        }
        if let Some(shared) = &self.shared {
            let id = shared.lock().unwrap_or_else(PoisonError::into_inner).id(text);
            self.index.insert(text.into(), id);
            self.count = self.count.max(id.0 + 1);
            return id;
        }
        let id = StringId(self.count);
        self.count += 1;
        self.index.insert(text.into(), id);
        self.pending.push(text.into());
        id
    }

    pub fn len(&self) -> u32 {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn take_pending(&mut self) -> Vec<Box<str>> {
        std::mem::take(&mut self.pending)
    }

    pub(crate) fn encode_block(first: u32, strings: &[Box<str>]) -> Option<Vec<u8>> {
        if strings.is_empty() {
            return None;
        }
        let mut out = Out::new();
        out.varint(u64::from(first));
        out.varint(strings.len() as u64);
        for text in strings {
            out.blob(text.as_bytes());
        }
        Some(section(SectionKind::Lexicon, &out.bytes))
    }

    pub fn take_block(&mut self) -> Option<Vec<u8>> {
        if self.pending.is_empty() {
            return None;
        }
        let first = self.count - self.pending.len() as u32;
        let pending = std::mem::take(&mut self.pending);
        Self::encode_block(first, &pending)
    }
}

pub(crate) fn merged_block(earlier: &[u8], later: &[u8]) -> Result<Vec<u8>, Refused> {
    let mut first: Option<usize> = None;
    let mut strings: Vec<Box<str>> = Vec::new();
    for raw in [earlier, later] {
        let mut bytes = open_section(SectionKind::Lexicon, raw)?;
        let start = bytes.count()?;
        if first.is_some_and(|first| first + strings.len() != start) {
            return Err(Refused::damaged("a lexicon block", format!("starts at string {start}, not where the one before it ends")));
        }
        first.get_or_insert(start);
        for _ in 0..bytes.count()? {
            let text = std::str::from_utf8(bytes.blob()?).map_err(|_| Refused::damaged("a lexicon block", "holds text that is not UTF-8"))?;
            strings.push(text.into());
        }
        bytes.finish("a lexicon block")?;
    }
    let first = u32::try_from(first.unwrap_or(0)).map_err(|_| Refused::damaged("a lexicon block", "starts past the last string id"))?;
    Ok(LexiconWriter::encode_block(first, &strings).unwrap_or_default())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lexicon {
    strings: Vec<Box<str>>,
}

impl Lexicon {
    pub fn get(&self, id: StringId) -> Option<&str> {
        self.strings.get(id.0 as usize).map(|text| &**text)
    }

    pub fn len(&self) -> usize {
        self.strings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }

    pub fn add_block(&mut self, raw: &[u8]) -> Result<(), Refused> {
        let mut bytes = open_section(SectionKind::Lexicon, raw)?;
        let first = bytes.count()?;
        if first != self.strings.len() {
            return Err(Refused::damaged("a lexicon block", format!("starts at string {first}, not {}", self.strings.len())));
        }
        let count = bytes.count()?;
        self.strings.reserve(count.min(bytes.remaining()));
        for _ in 0..count {
            let text = std::str::from_utf8(bytes.blob()?).map_err(|_| Refused::damaged("a lexicon block", "holds text that is not UTF-8"))?;
            self.strings.push(text.into());
        }
        bytes.finish("a lexicon block")
    }
}
