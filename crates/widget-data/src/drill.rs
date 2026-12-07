use std::sync::Arc;

use crate::frame::Drill;
use crate::model::{Codec, CodecError, Reader, Writer};

pub const LABEL: &str = "n:";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Into {
    pub ids: Vec<Arc<str>>,
    pub name: Arc<str>,
    pub title: Arc<str>,
}

impl Codec for Into {
    fn encode(&self, w: &mut Writer) {
        w.list(&self.ids, |w, id| w.str(id));
        w.str(&self.name);
        w.str(&self.title);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Into { ids: r.list(Reader::str)?, name: r.str()?, title: r.str()? })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Drillable {
    pub trail: Vec<Into>,
    pub parts: Vec<(Arc<str>, Into)>,
    pub share: Option<Arc<str>>,
    pub held: Vec<crate::hold::HeldOption>,
}

impl Drillable {
    pub fn part(&self, key: &str) -> Option<&Into> {
        self.parts.iter().find(|(k, _)| &**k == key).map(|(_, into)| into)
    }

    pub fn reached(&self) -> usize {
        self.trail.iter().map(|step| step.ids.len()).sum()
    }
}

impl Codec for Drillable {
    fn encode(&self, w: &mut Writer) {
        w.list(&self.trail, |w, step| step.encode(w));
        w.list(&self.parts, |w, (key, into)| {
            w.str(key);
            into.encode(w);
        });
        w.opt(&self.share, |w, s| w.str(s));
        w.list(&self.held, |w, held| {
            w.str(&held.option);
            w.str(&held.why);
        });
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let trail = r.list(Into::decode)?;
        let parts = r.list(|r| Ok((r.str()?, Into::decode(r)?)))?;
        Ok(Drillable { trail, parts, share: r.opt(Reader::str)?, held: r.list(|r| Ok(crate::hold::HeldOption { option: r.str()?, why: r.str()? }))? })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Drilling {
    pub root: Vec<Arc<str>>,
    pub label: Option<Arc<str>>,
    pub steps: Vec<Into>,
}

impl Drilling {
    pub fn path(&self) -> Vec<Arc<str>> {
        self.root.iter().cloned().chain(self.steps.iter().flat_map(|s| s.ids.iter().cloned())).collect()
    }

    pub fn is_rooted(&self) -> bool {
        !self.root.is_empty()
    }

    pub fn drill(&mut self, into: Into) {
        self.steps.push(into);
    }

    pub fn back(&mut self) -> bool {
        self.steps.pop().is_some()
    }

    pub fn keep(&mut self, reached: usize) {
        let mut ids = self.root.len();
        let kept = self.steps.iter().take_while(|s| {
            ids += s.ids.len();
            ids <= reached
        });
        let n = kept.count();
        self.steps.truncate(n);
    }

    pub fn rooted(root: &[String]) -> Drilling {
        let label = root.iter().find_map(|t| t.strip_prefix(LABEL)).map(Arc::from);
        Drilling { root: root.iter().filter(|t| !t.starts_with(LABEL)).map(|t| Arc::from(t.as_str())).collect(), label, steps: Vec::new() }
    }

    pub fn root_of(&self, shown: Option<&Drillable>) -> Vec<String> {
        let mut out: Vec<String> = self.path().iter().map(|id| id.to_string()).collect();
        let name = shown.and_then(|d| d.trail.last()).map(|s| s.name.clone()).or_else(|| self.steps.last().map(|s| s.name.clone())).or_else(|| self.label.clone());
        out.extend(name.map(|n| format!("{LABEL}{n}")));
        out
    }

    pub fn frame(&self, shown: Option<&Drillable>) -> Option<Drill> {
        let below: Vec<&Into> = match shown {
            Some(d) => {
                let mut ids = 0;
                d.trail.iter().filter(|s| {
                    ids += s.ids.len();
                    ids > self.root.len()
                }).collect()
            }
            None => self.steps.iter().collect(),
        };
        let last = below.last()?;
        let parent = below.iter().rev().nth(1).map(|s| s.title.to_string());
        Some(Drill { title: Some(last.title.to_string()), suffix: String::new(), parent, path: below.iter().map(|s| s.name.to_string()).collect() })
    }

    pub fn root_title(&self, shown: Option<&Drillable>) -> Option<String> {
        if self.root.is_empty() {
            return None;
        }
        let mut ids = 0;
        shown?.trail.iter().take_while(|s| {
            ids += s.ids.len();
            ids <= self.root.len()
        }).last().map(|s| s.title.to_string())
    }
}
