use std::sync::Arc;

use crate::frame::Drill;
use crate::model::{Codec, CodecError, Reader, Writer};

pub const LABEL: &str = "n:";
pub const COUNTRY: &str = "t:";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Into {
    pub ids: Vec<Arc<str>>,
    pub name: Arc<str>,
    pub title: Arc<str>,
    pub view: Option<Sibling>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sibling {
    pub view: Arc<str>,
    pub options: Vec<(Arc<str>, Arc<str>)>,
    pub hour: Option<i32>,
}

impl Sibling {
    pub fn new(view: &str, options: &[(&str, &str)]) -> Sibling {
        Sibling { view: Arc::from(view), options: options.iter().map(|(name, value)| (Arc::from(*name), Arc::from(*value))).collect(), hour: None }
    }

    pub fn at(self, hour: i32) -> Sibling {
        Sibling { hour: Some(hour), ..self }
    }
}

impl Codec for Sibling {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.view);
        w.list(&self.options, |w, (name, value)| {
            w.str(name);
            w.str(value);
        });
        w.opt(&self.hour, |w, hour| w.i64(i64::from(*hour)));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Sibling { view: r.str()?, options: r.list(|r| Ok((r.str()?, r.str()?)))?, hour: r.opt(Reader::i64)?.and_then(|hour| i32::try_from(hour).ok()) })
    }
}

impl Codec for Into {
    fn encode(&self, w: &mut Writer) {
        w.list(&self.ids, |w, id| w.str(id));
        w.str(&self.name);
        w.str(&self.title);
        w.opt(&self.view, |w, view| view.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Into { ids: r.list(Reader::str)?, name: r.str()?, title: r.str()?, view: r.opt(Sibling::decode)? })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Drillable {
    pub trail: Vec<Into>,
    pub parts: Vec<(Arc<str>, Into)>,
    pub share: Option<Arc<str>>,
    pub held: Vec<crate::hold::HeldOption>,
    pub moved: Option<Arc<str>>,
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
        w.opt(&self.moved, |w, s| w.str(s));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let trail = r.list(Into::decode)?;
        let parts = r.list(|r| Ok((r.str()?, Into::decode(r)?)))?;
        Ok(Drillable { trail, parts, share: r.opt(Reader::str)?, held: r.list(|r| Ok(crate::hold::HeldOption { option: r.str()?, why: r.str()? }))?, moved: r.opt(Reader::str)? })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Kept {
    pub opened: Vec<Arc<str>>,
    pub colours: Vec<(Arc<str>, u8)>,
}

impl Kept {
    pub fn is_empty(&self) -> bool {
        self.opened.is_empty() && self.colours.is_empty()
    }

    pub fn colour(&self, id: &str) -> Option<u8> {
        self.colours.iter().find(|(k, _)| &**k == id).map(|(_, c)| *c)
    }

    pub fn was_open(&self, id: &str) -> bool {
        self.opened.iter().any(|k| &**k == id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Drilling {
    pub root: Vec<Arc<str>>,
    pub label: Option<Arc<str>>,
    pub steps: Vec<Into>,
    pub kept: Kept,
}

impl Drilling {
    pub fn path(&self) -> Vec<Arc<str>> {
        self.root.iter().cloned().chain(self.steps.iter().flat_map(|s| s.ids.iter().cloned())).collect()
    }

    pub fn country(&self) -> Option<&str> {
        self.root.iter().chain(self.steps.iter().flat_map(|step| &step.ids)).find_map(|id| id.strip_prefix(COUNTRY))
    }

    pub fn is_rooted(&self) -> bool {
        !self.root.is_empty()
    }

    pub fn drill(&mut self, into: Into) {
        self.steps.push(into);
        self.kept = Kept::default();
    }

    pub fn back(&mut self, shown: Option<&Drillable>) -> bool {
        let depth = self.levels(shown).map_or(self.steps.len(), |below| below.len()).saturating_sub(1);
        self.back_to(shown, depth)
    }

    pub fn back_to(&mut self, shown: Option<&Drillable>, depth: usize) -> bool {
        self.kept = Kept::default();
        if let Some(below) = self.levels(shown).filter(|below| depth < below.len()) {
            self.steps = below[..depth].iter().map(|&step| step.clone()).collect();
            return true;
        }
        if let Some(reached) = shown.map(Drillable::reached) {
            self.keep(reached);
        }
        let before = self.steps.len();
        self.steps.truncate(depth.min(before.saturating_sub(1)));
        self.steps.len() < before
    }

    fn levels<'d>(&self, shown: Option<&'d Drillable>) -> Option<Vec<&'d Into>> {
        let shown = shown?;
        if shown.reached() != self.path().len() {
            return None;
        }
        let mut ids = 0;
        Some(shown.trail.iter().filter(|s| {
            ids += s.ids.len();
            ids > self.root.len()
        }).collect())
    }

    pub fn keep(&mut self, reached: usize) {
        let mut ids = self.root.len();
        let kept = self.steps.iter().take_while(|s| {
            ids += s.ids.len();
            ids <= reached
        });
        let n = kept.count();
        if n < self.steps.len() {
            self.kept = Kept::default();
        }
        self.steps.truncate(n);
    }

    pub fn rooted(root: &[String]) -> Drilling {
        let label = root.iter().filter_map(|t| t.strip_prefix(LABEL)).next_back().map(Arc::from);
        Drilling { root: root.iter().filter(|t| !t.starts_with(LABEL)).map(|t| Arc::from(t.as_str())).collect(), label, steps: Vec::new(), kept: Kept::default() }
    }

    pub fn holding(&self, drill: &[String]) -> Drilling {
        let held = Drilling::rooted(drill);
        let below = held.root.strip_prefix(self.root.as_slice()).unwrap_or_default();
        let name = held.label.clone().unwrap_or_default();
        let steps = (!below.is_empty()).then(|| Into { ids: below.to_vec(), name: Arc::clone(&name), title: name, view: None }).into_iter().collect();
        Drilling { root: self.root.clone(), label: self.label.clone(), steps, kept: Kept::default() }
    }

    pub fn root_of(&self, shown: Option<&Drillable>) -> Vec<String> {
        let mut out: Vec<String> = self.path().iter().map(|id| id.to_string()).collect();
        let names: Vec<&str> = match shown.filter(|d| !d.trail.is_empty()) {
            Some(d) => d.trail.iter().map(|s| &*s.name).collect(),
            None => self.label.iter().map(|l| &**l).chain(self.steps.iter().map(|s| &*s.name)).collect(),
        };
        out.extend(names.into_iter().filter(|n| !n.is_empty()).map(|n| format!("{LABEL}{n}")));
        out
    }

    pub fn frame(&self, shown: Option<&Drillable>) -> Option<Drill> {
        let trail: Vec<&Into> = shown.map_or_else(Vec::new, |d| {
            let mut ids = 0;
            d.trail.iter().filter(|s| {
                ids += s.ids.len();
                ids > self.root.len()
            }).collect()
        });
        let below: Vec<&Into> = if trail.is_empty() { self.steps.iter().collect() } else { trail };
        let last = below.last()?;
        let parent = below.iter().rev().nth(1).map(|s| s.title.to_string());
        Some(Drill { title: Some(last.title.to_string()), suffix: String::new(), parent, path: below.iter().map(|s| s.name.to_string()).collect() })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{Drillable, Drilling, Into};

    fn level(ids: &[&str], name: &str) -> Into {
        Into { ids: ids.iter().map(|id| Arc::from(*id)).collect(), name: Arc::from(name), title: Arc::from(format!("{name} Produced")), view: None }
    }

    fn light_hull_new_ships() -> (Drilling, Drillable) {
        let mut drilling = Drilling::default();
        drilling.drill(level(&["c:screen", "y:light", "p:new"], "New Ships"));
        let shown = Drillable { trail: vec![level(&["c:screen"], "Screen Ships"), level(&["y:light"], "Light Hull"), level(&["p:new"], "New Ships")], ..Drillable::default() };
        (drilling, shown)
    }

    #[test]
    fn a_step_into_another_view_keeps_its_title_and_back_when_that_view_draws_no_trail() {
        let mut drilling = Drilling::default();
        drilling.drill(level(&["h:1200"], "1 Jan 1938"));
        let drill = drilling.frame(Some(&Drillable::default())).expect("the carried step still frames the widget");
        assert_eq!(drill.title.as_deref(), Some("1 Jan 1938 Produced"));
        assert_eq!(drill.path, ["1 Jan 1938"]);
        assert_eq!(Drilling::default().frame(Some(&Drillable::default())), None, "an undrilled widget has no drill frame");
    }

    #[test]
    fn back_from_a_part_entered_through_an_open_parent_returns_to_that_parent() {
        let (mut drilling, shown) = light_hull_new_ships();
        assert!(drilling.back(Some(&shown)));
        assert_eq!(drilling.path(), [Arc::from("c:screen"), Arc::from("y:light")]);
        assert_eq!(drilling.frame(None).and_then(|d| d.title), Some("Light Hull Produced".to_owned()));
    }

    #[test]
    fn a_crumb_returns_to_its_own_level_even_inside_one_drill() {
        let (mut drilling, shown) = light_hull_new_ships();
        assert!(drilling.back_to(Some(&shown), 2));
        assert_eq!(drilling.path(), [Arc::from("c:screen"), Arc::from("y:light")]);
        let (mut drilling, shown) = light_hull_new_ships();
        assert!(drilling.back_to(Some(&shown), 1));
        assert_eq!(drilling.path(), [Arc::from("c:screen")]);
    }

    #[test]
    fn a_root_names_every_level_so_one_purpose_under_two_types_stays_apart() {
        let (drilling, shown) = light_hull_new_ships();
        assert_eq!(drilling.root_of(Some(&shown)), ["c:screen", "y:light", "p:new", "n:Screen Ships", "n:Light Hull", "n:New Ships"]);
        let rooted = Drilling::rooted(&drilling.root_of(Some(&shown)));
        assert_eq!(rooted.label.as_deref(), Some("New Ships"), "the root's own name is its deepest level's");
    }

    #[test]
    fn a_rooted_widget_steps_back_only_below_its_root() {
        let mut drilling = Drilling::rooted(&["c:screen".to_owned()]);
        drilling.drill(level(&["y:light", "p:new"], "New Ships"));
        let shown = Drillable { trail: vec![level(&["c:screen"], "Screen Ships"), level(&["y:light"], "Light Hull"), level(&["p:new"], "New Ships")], ..Drillable::default() };
        assert!(drilling.back(Some(&shown)));
        assert_eq!(drilling.path(), [Arc::from("c:screen"), Arc::from("y:light")]);
        assert!(drilling.back(Some(&Drillable { trail: shown.trail[..2].to_vec(), ..Drillable::default() })));
        assert_eq!(drilling.path(), [Arc::from("c:screen")]);
    }
}
