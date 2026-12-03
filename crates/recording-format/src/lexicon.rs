use std::collections::HashMap;

use crate::bits::Out;
use crate::envelope::{SectionKind, open_section, section};
use crate::ids::StringId;
use crate::refused::Refused;

#[derive(Clone, Debug, Default)]
pub struct LexiconWriter {
    index: HashMap<Box<str>, StringId>,
    count: u32,
    pending: Vec<Box<str>>,
}

impl LexiconWriter {
    pub fn new() -> LexiconWriter {
        LexiconWriter::default()
    }

    pub(crate) fn resumed(lexicon: &Lexicon) -> LexiconWriter {
        let mut index = HashMap::with_capacity(lexicon.strings.len());
        for (at, text) in lexicon.strings.iter().enumerate() {
            index.entry(text.clone()).or_insert(StringId(at as u32));
        }
        LexiconWriter { index, count: lexicon.strings.len() as u32, pending: Vec::new() }
    }

    pub fn id(&mut self, text: &str) -> StringId {
        if let Some(&id) = self.index.get(text) {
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

    pub fn take_block(&mut self) -> Option<Vec<u8>> {
        if self.pending.is_empty() {
            return None;
        }
        let first = self.count - self.pending.len() as u32;
        let mut out = Out::new();
        out.varint(u64::from(first));
        out.varint(self.pending.len() as u64);
        for text in self.pending.drain(..) {
            out.blob(text.as_bytes());
        }
        Some(section(SectionKind::Lexicon, &out.bytes))
    }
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

    pub(crate) fn whole_block(&self) -> Option<Vec<u8>> {
        if self.strings.is_empty() {
            return None;
        }
        let mut out = Out::new();
        out.varint(0);
        out.varint(self.strings.len() as u64);
        for text in &self.strings {
            out.blob(text.as_bytes());
        }
        Some(section(SectionKind::Lexicon, &out.bytes))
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
