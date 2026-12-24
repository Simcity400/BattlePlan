//! What the Rust app's save reader answers beside the whole save: the states at the start of the campaign, who holds
//! what, and the save read by the game's own table of countries. `further.blood` writes the same lines.
use crate::content::{Out, seal};
use content_reader_layers::ResolvedLayers;
use content_reader_parser::parser::Item;
use content_reader_save::{ActualCountry, CountryEmissionIdentity, Save, SaveDocument, economy, script_events};

const RAIDING: [&[u8]; 2] = [b"spotting_process", b"convoy_spotting_region"];
const PATROL: [&[u8]; 3] = [b"spotting_target", b"spotting_process", b"spotting_speed"];
const CACHES: [&[u8]; 2] = [b"radar", b"air_superiority"];

/// The countries as a game would have them that writes each tag for one country.
fn layout(countries: &[Item]) -> Vec<CountryEmissionIdentity> {
    let tag = |at: usize| countries[at].key.clone().unwrap_or_default();
    (0..countries.len())
        .map(|at| {
            let first = (0..at).find(|&other| tag(other) == tag(at)).unwrap_or(at) as u32 + 1;
            CountryEmissionIdentity { physical_slot: at as u32 + 1, own_id: first, actual: ActualCountry::Canonical(first), tag: tag(at) }
        })
        .collect()
}

pub fn further(mounted: &ResolvedLayers, text: &[u8], out: &mut Out) {
    let history = out.read("history", content_reader_save::read_partial_state_history(mounted));
    if let Some((membership, resources)) = &history {
        out.show("membership", membership);
        match resources { Ok(resources) => out.show("base resources", &resources.known), Err(why) => out.say("base resources", "", &format!("!{why}")) }
        for id in [0, 1, 42, 5000, 13_000, 99_999] { out.show("member", &(membership.state_is_excluded(id), membership.contains_province(id))); }
    }
    let Some(document) = out.read("document", SaveDocument::read(text)) else { return };
    out.show("document", &(document.date(), document.campaign_id(), document.version(), document.items().len()));
    out.found("repeated tags", "", document.has_repeated_country_tags().map(Some));
    out.found("raiding", "", document.mission_raiding_grid(RAIDING).map(Some));
    out.found("patrol", "", document.mission_patrol_inputs(PATROL).map(Some));
    out.found("spotting", "", document.mission_spotting_caches(CACHES).map(Some));
    let whole = document.parse();
    if let Ok(save) = &whole
        && let Some((membership, _)) = &history
    {
        out.found("state control", "", save.state_control_emissions(membership).map(Some));
        out.found("province control", "", save.province_control(membership).map(Some));
        loaded(save, out);
    }
    out.found("save", "", whole.map(Some));
    let Some(countries) = out.read("countries", document.original_country_items()) else { return };
    out.found("events", "", script_events::parse(document.items(), &countries.iter().collect::<Vec<_>>()).map(Some));
    let own = layout(countries);
    projected(&document, "projected", &own, out);
    // Tables that do not fit the save.
    let changed = |at: usize, change: &dyn Fn(&mut CountryEmissionIdentity)| { let mut other = own.clone(); change(&mut other[at]); other };
    projected(&document, "one fewer", &own[1..], out);
    projected(&document, "another slot", &changed(3, &|one| one.physical_slot += 1), out);
    projected(&document, "nobody", &changed(3, &|one| one.own_id = 0), out);
    projected(&document, "reserved", &changed(3, &|one| one.actual = ActualCountry::Reserved), out);
    projected(&document, "reserved for nobody", &changed(3, &|one| { one.actual = ActualCountry::Reserved; one.own_id = 0; }), out);
    projected(&document, "another tag", &changed(3, &|one| one.tag = b"QQQ".to_vec()), out);
    projected(&document, "the first again", &changed(3, &|one| one.actual = ActualCountry::Canonical(1)), out);
    projected(&document, "apart", &(1..).zip(&own).map(|(slot, one)| CountryEmissionIdentity { actual: ActualCountry::Canonical(slot), ..one.clone() }).collect::<Vec<_>>(), out);
}
fn projected(document: &SaveDocument, title: &str, layout: &[CountryEmissionIdentity], out: &mut Out) {
    out.found("representatives", title, document.representative_country_items(layout).map(Some));
    let Some(projection) = out.read(title, document.project(layout)) else { return };
    out.found("projected raiding", title, projection.mission_raiding_grid(RAIDING).map(Some));
    out.found("projected patrol", title, projection.mission_patrol_inputs(PATROL).map(Some));
    out.found("projected spotting", title, projection.mission_spotting_caches(CACHES).map(Some));
    match projection.parse() {
        Ok(save) => { out.show("emissions", &save.country_emissions); out.say("projected save", title, &seal(&save)); }
        Err(why) => out.say("projected save", title, &format!("!{why}")),
    }
}
fn loaded(save: &Save, out: &mut Out) {
    match &save.characters.manager {
        Some(manager) => out.show("loaded characters", &manager.loaded()),
        None => out.say("loaded characters", "", "none"),
    }
    for (country, own) in &save.economy.countries {
        let country = String::from_utf8_lossy(country).into_owned();
        if let Some(economy::Logistics::History(series)) = &own.logistics {
            for (index, history) in series {
                for window in &history.windows {
                    for (slot, fields) in [(0, 1), (0, 2), (1, 5), (3, 3), (100, 5)] { out.found("window", &format!("{country} {index}"), window.record(slot, fields).map(Some)); }
                }
            }
        }
    }
}
