use crate::FORMAT_VERSION;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewKey {
    product: String,
    params: BTreeMap<String, String>,
}

impl ViewKey {
    pub fn new(product: impl Into<String>) -> Self {
        Self { product: product.into(), params: BTreeMap::new() }
    }

    pub fn param(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.params.insert(name.into(), value.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheKey {
    recording: Vec<u8>,
    branch: u32,
    view: ViewKey,
    schema: u32,
    content: Option<(Vec<u8>, String)>,
}

impl CacheKey {
    pub fn new(recording: impl Into<Vec<u8>>, branch: u32, view: ViewKey, schema: u32) -> Self {
        Self { recording: recording.into(), branch, view, schema, content: None }
    }

    pub fn with_content(mut self, content: impl Into<Vec<u8>>, language: impl Into<String>) -> Self {
        self.content = Some((content.into(), language.into()));
        self
    }

    pub fn canonical(&self) -> Vec<u8> {
        let mut out = b"battleplan-timeline-key".to_vec();
        out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        field(&mut out, 1, &self.recording);
        field(&mut out, 2, &self.branch.to_le_bytes());
        field(&mut out, 3, self.view.product.as_bytes());
        field(&mut out, 4, &(self.view.params.len() as u32).to_le_bytes());
        for (name, value) in &self.view.params {
            field(&mut out, 5, name.as_bytes());
            field(&mut out, 6, value.as_bytes());
        }
        field(&mut out, 7, &self.schema.to_le_bytes());
        match &self.content {
            Some((content, language)) => {
                field(&mut out, 8, content);
                field(&mut out, 9, language.as_bytes());
            }
            None => field(&mut out, 10, &[]),
        }
        out
    }

    pub fn file_name(&self) -> String {
        format!("{}.bptl", hex(blake3::hash(&self.canonical()).as_bytes()))
    }

    pub(crate) fn stream_file_name(&self) -> String {
        format!("{}.bptl", hex(blake3::Hasher::new().update(&self.canonical()).update(b"stream").finalize().as_bytes()))
    }

    pub fn recording_dir(&self) -> String {
        hex(blake3::hash(&self.recording).as_bytes())
    }
}

fn field(out: &mut Vec<u8>, tag: u8, bytes: &[u8]) {
    out.push(tag);
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn hex(bytes: &[u8]) -> String {
    bytes[..16].iter().map(|byte| format!("{byte:02x}")).collect()
}
