use super::{
    Composition, GameWindowError, Prepared, Service, Wanted,
    compose::set_text_by_name,
    facts::{Art, Facts, View, Window},
};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};
use viewer_native_gui::native_gui::Assets;

pub(crate) const POPUP: &str = "default_info_popup_window";
const TITLE: &str = "title";
const DESCRIPTION: &str = "description";
const OK: &str = "ok_button";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Refused {
    pub title: String,
    pub why: String,
}

pub struct RefusalWindow;

pub const REFUSAL: RefusalWindow = RefusalWindow;

impl Window for RefusalWindow {
    fn compose(&self, service: &Service, art: &Art, facts: &Facts, view: &View, cancel: &AtomicBool) -> Result<Composition, GameWindowError> {
        let refused = facts.get::<Refused>()?;
        let tooltips = BTreeMap::new();
        service
            .made_from_layers(
                Wanted::Panel,
                art.window_key(POPUP),
                &art.layers,
                art.params(POPUP, facts, view, &[OK], &tooltips),
                cancel,
                |_| Ok(Prepared { assets: Assets::default(), state: (), fingerprint: Some(facts.fingerprint()) }),
                |root, _, _, _, instance, _, _| {
                    set_text_by_name(instance, root, TITLE, refused.title.clone());
                    set_text_by_name(instance, root, DESCRIPTION, refused.why.clone());
                },
                |plan, _, _, _, _, _, _| {
                    plan.title = Some(refused.title.clone());
                    plan.text(TITLE, "Title", Ok(refused.title.clone()));
                    plan.text(DESCRIPTION, "Refused", Ok(refused.why.clone()));
                    Ok(())
                },
            )?
            .panel()
    }
}
