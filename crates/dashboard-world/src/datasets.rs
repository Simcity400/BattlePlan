use std::sync::atomic::AtomicBool;

use dashboard_base::Source;
use dashboard_base::products::{BranchParams, LoadContext, Product};
use dataset::{Identities, Identity};
use scene_marks::Color;
use widget_core::model::Paint;
use widget_core::{Art, TextValue};

use crate::products::styles::{CountryFacts, CountryFactsReply};

fn text(index: i32, from: &[String]) -> Option<&str> {
    usize::try_from(index).ok().and_then(|i| from.get(i)).map(String::as_str)
}

const NO_NAME: &str = "The recording holds no name for this country at this hour";

fn identity(reply: &CountryFactsReply, tag: &str, run: [i32; 5]) -> Identity {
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
    let art = usize::try_from(flag).ok().and_then(|i| reply.flags.get(i)).and_then(|choice| choice.keys.iter().rev().flatten().next()).map(|key| Art::new(key.as_str(), tag));
    Identity { name, paint, art }
}

pub fn identities(source: &Source, load: &LoadContext, branch: u64) -> Identities {
    let params = BranchParams { branch_id: branch.to_string() };
    let reply = match source.in_scope(|| CountryFacts::load(source, &params, load, &AtomicBool::new(false))) {
        Ok(reply) => reply,
        Err(error) => return Identities::unavailable(format!("Country identities are not known: {error}")),
    };
    let mut out = Identities::default();
    for &[first, last] in &reply.known {
        out.known(first, last);
    }
    for country in &reply.countries {
        for &run in &country.runs {
            out.push(&country.tag, run[0], identity(&reply, &country.tag, run));
        }
    }
    out
}
