use std::sync::atomic::AtomicBool;

use dashboard_base::Source;
use dashboard_base::products::LoadContext;
use dataset::{Identities, Identity};
use scene_marks::Color;
use widget_core::model::Paint;
use widget_core::{Art, TextValue};

use crate::products::styles::{CountryFactsReply, country_facts_with_chains};
use dashboard_text::flag_choices::Chain;

fn text(index: i32, from: &[String]) -> Option<&str> {
    usize::try_from(index).ok().and_then(|i| from.get(i)).map(String::as_str)
}

const NO_NAME: &str = "The recording holds no name for this country at this hour";

fn identity(reply: &CountryFactsReply, tag: &str, run: [i32; 5], chains: &[Chain]) -> Identity {
    let [_, name, colour, reason, flag] = run;
    let why = text(reason, &reply.reasons).unwrap_or(NO_NAME);
    let name = match text(name, &reply.names) {
        Some(name) => TextValue::from_option(Some(name), dataset::rows::reason(why)),
        None => TextValue::NotRecorded(dataset::rows::reason(why)),
    };
    let paint = u32::try_from(colour).ok().map_or(Paint::Role(scene_style::ColourRole::Missing), |rgb| {
        let [_, r, g, b] = rgb.to_be_bytes();
        Paint::Recorded(Color::rgba(r, g, b, u8::MAX))
    });
    let art = usize::try_from(flag).ok().and_then(|i| chains.get(i)).and_then(Chain::art_key).map(|key| Art::new(key, tag));
    Identity { name, paint, art }
}

pub fn identities(source: &Source, load: &LoadContext, branch: u64) -> Identities {
    let (reply, chains) = match source.in_scope(|| country_facts_with_chains(source, branch, load, &AtomicBool::new(false))) {
        Ok(held) => held,
        Err(error) => return Identities::unavailable(format!("Country identities are not known: {error}")),
    };
    let mut out = Identities::default();
    for &[first, last] in &reply.known {
        out.known(first, last);
    }
    for country in &reply.countries {
        for &run in &country.runs {
            out.push(&country.tag, run[0], identity(&reply, &country.tag, run, &chains));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::products::country_flags::CountryFlagChoice;
    use crate::products::styles::{CountryFactRuns, CountryFactsReply};

    #[test]
    fn a_rows_art_is_the_recorded_flag_chain_whatever_is_installed() {
        let not_installed = Some("no flag file is installed".to_owned());
        let reply = CountryFactsReply {
            branch_id: "1".into(),
            known: vec![[0, 9]],
            names: vec!["Zedland".into()],
            reasons: Vec::new(),
            flags: vec![CountryFlagChoice { keys: [None, None, None], reasons: [not_installed.clone(), not_installed.clone(), not_installed], searched: Default::default() }],
            countries: vec![CountryFactRuns { tag: "ZZA".into(), runs: vec![[0, 0, 0x10_20_30, -1, 0]] }],
            warnings: Vec::new(),
        };
        let chains = [dashboard_text::flag_choices::Chain { candidates: vec!["ZZA_red".into(), "ZZA".into()], refusal: None }];
        let identity = super::identity(&reply, "ZZA", reply.countries[0].runs[0], &chains);
        let key = identity.art.map(|art| art.handle.to_string());
        assert_eq!(key.as_deref(), Some("flag-chain/1/ZZA_red;ZZA"), "the row carries what the recording says the flag is, not the file an installation gave");
        assert_eq!(key.as_deref().and_then(dashboard_text::flag_choices::Chain::from_art_key).as_ref(), Some(&chains[0]), "the loader rebuilds the chain from the key alone");
    }
}
