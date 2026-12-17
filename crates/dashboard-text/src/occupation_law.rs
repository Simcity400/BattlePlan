
use content_reader_politics::occupation_laws::Law;

pub enum GroupLaw<'a> {
    Missing,
    Law(Option<&'a [u8]>),
    Unknown(String),
}

pub struct LawInputs<'a> {
    pub state: Option<&'a [u8]>,
    pub key_resolved: bool,
    pub overrides_missing: Option<String>,
    pub group: GroupLaw<'a>,
    pub default: Option<(bool, &'a [u8])>,
    pub fallback: Result<&'a [u8], String>,
}

impl LawInputs<'_> {
}

pub fn law_for(input: LawInputs<'_>, valid: impl FnOnce(&str) -> Result<bool, String>) -> Result<String, String> {
    let token = |bytes: &[u8]| std::str::from_utf8(bytes).map(str::to_owned).map_err(|_| "This occupation law's name could not be read from the recording".to_owned());
    if !input.key_resolved {
        return Err("This state's occupation law is not known because its controller or occupied country is not known".into());
    }
    if matches!(input.group, GroupLaw::Missing) {
        return token(input.fallback?);
    }
    if let Some(bytes) = input.state {
        return token(bytes);
    }
    if let Some(reason) = input.overrides_missing {
        return Err(format!("The occupation-law overrides are incomplete ({reason}); this state's override may not have been recorded"));
    }
    match input.group {
        GroupLaw::Law(Some(bytes)) => return token(bytes),
        GroupLaw::Unknown(reason) => return Err(reason),
        GroupLaw::Law(None) | GroupLaw::Missing => {}
    }
    let candidate = match input.default {
        Some((true, bytes)) => token(bytes)?,
        Some((false, _)) => token(input.fallback.clone()?)?,
        None => return Err("The occupier's default law is missing".into()),
    };
    if valid(&candidate)? { Ok(candidate) } else { token(input.fallback?) }
}

pub fn admitted(world: &crate::triggers::World<'_>, law: &Law, controller: u32, occupied: u32) -> Result<bool, String> {
    use crate::scripted_text::{EventObject, EventScope, EventScopes, Link};
    let mut occupier_scope = EventScope::of(EventObject::Country(controller));
    occupier_scope.from = Link::Scope(1);
    let mut occupied_scope = EventScope::of(EventObject::Country(occupied));
    occupied_scope.root = Link::Scope(0);
    let graph = std::rc::Rc::new(std::cell::RefCell::new(EventScopes::new(vec![occupier_scope, occupied_scope])));
    let evaluator = crate::triggers::Evaluator::new(world, None).with_event_scopes(graph);
    let scope = evaluator.event_scopes(0).map_err(|why| why.to_string())?;
    evaluator
        .evaluate(&law.visible, scope)
        .and(|| if controller == occupied { crate::triggers::Eval::True } else { evaluator.evaluate(&law.available, scope) })
        .decided()
}
