use crate::tell::{Lines, Tell, answer, answered, bit, digest, list, made, maybe, text};
use crate::world::{links_of, slots_of, some};
use localisation_lookup::Lookup;
use replay_country_names::country_names::{CountryName, CountryNames, Operands};
use replay_country_names::equipment_countries::{self, Prepared};
use replay_country_names::flag_chain::{self, Chain};
use replay_country_names::{original_or_own_reference, original_or_own_tag, original_rows, reserved_zero_tag};
use replay_data::rows::{Recorded, tables};
use replay_frame::frame::DecodedFrame;
use replay_looks::{FlagInputs, Look};
use std::collections::BTreeMap;

pub struct Texts;

impl Lookup for Texts {
    fn defines(&self, key: &str) -> bool {
        digest(key) % 3 != 0 || key.len() == 3
    }
    fn withheld(&self, key: &str) -> Option<&str> {
        (digest(key) % 41 == 0).then_some("held back")
    }
    fn is_empty(&self) -> bool {
        false
    }
    fn localise(&self, key: &[u8]) -> Result<String, String> {
        let key = String::from_utf8_lossy(key);
        match digest(&key) {
            number if number % 43 == 0 => Err(format!("no text of {key}")),
            number if number % 37 == 0 => Ok(format!("[scripted {key}]")),
            _ => Ok(format!("{key}!")),
        }
    }
    fn localise_texts(&self, key: &[u8], texts: &[(&str, &str)], deferred: &[&str]) -> Result<Result<String, String>, usize> {
        let word = digest(&String::from_utf8_lossy(key));
        if let Some(at) = deferred.iter().position(|name| made(word, digest(name)) % 3 == 0) {
            return Err(at);
        }
        Ok(self.localise(key).map(|text| format!("{text}{}", list(texts.iter().map(|(name, value)| format!("({name}={value})"))))))
    }
}

fn parts(held: &Result<Operands, String>) -> String {
    match held {
        Ok(held) => {
            let (overlord, words) = held.parts();
            format!("{} {}", maybe(overlord), words.join("|"))
        }
        Err(why) => format!("!{why}"),
    }
}

fn chain_told(chain: &Chain) -> String {
    let key = chain.art_key();
    let back = key.as_deref().and_then(Chain::from_art_key);
    format!("{} {} {} {}", chain.candidates.join("|"), maybe(chain.refusal.as_ref()), maybe(key), maybe(back.map(|chain| chain.candidates.len())))
}

pub fn tell(tell: &mut Tell, at: &str, frame: &DecodedFrame) {
    let links = links_of(frame).unwrap_or_default();
    let slots = slots_of(&links);
    let names = replay_country_names::read(frame, &Texts);
    tell.topic(at, "names", |out| named(out, &names, &slots));
    tell.topic(at, "selected", |out| {
        for start in [0, 1, 5, 11] {
            let chosen: Vec<u32> = slots.iter().copied().skip(start * 7).step_by(31).chain((start == 0).then_some(0)).collect();
            let held = replay_country_names::read_selected(frame, &Texts, chosen.iter().copied());
            out.say(format!("{} {}", maybe(held.reserved_built()), list(slots.iter().filter(|&&slot| held.operands(slot).is_some()))));
            for slot in chosen {
                out.say(format!("{slot} {}", answer(&held.name(slot))));
            }
        }
    });
    tell.topic(at, "originals", |out| originals(out, frame, &slots));
    tell.topic(at, "looks", |out| looks(out, frame, &names));
    tell.topic(at, "models", |out| models(out, frame, &links));
}

fn named(out: &mut Lines, names: &CountryNames<'_>, slots: &[u32]) {
    out.say(maybe(names.reserved_built()));
    for &slot in slots {
        out.say(format!("{slot} {}", names.operands(slot).map_or_else(|| "-".to_owned(), parts)));
        out.say(format!("{} | {} | {} | {}", answer(&names.name(slot)), answer(&names.name_with(slot, "_DEF")), answer(&names.name_with(slot, "_ADJ")), answer(&names.name_with(slot, "_long"))));
        out.say(match names.resolve_name(slot) {
            Ok(CountryName::Plain(name)) => format!("plain {name}"),
            Ok(CountryName::Scripted { key, text }) => format!("scripted {key} {text}"),
            Err(why) => format!("!{why}"),
        });
        out.say(answered(&names.ruling_group(slot)));
        if let Some(Ok(held)) = names.operands(slot) {
            let odd = |key: &str| digest(key) % 5 == 0;
            out.say(format!("{} {}", maybe(held.name_key("_Def", odd)), maybe(held.name_key("", odd))));
        }
    }
}

fn originals(out: &mut Lines, frame: &DecodedFrame, slots: &[u32]) {
    out.say(answer(&reserved_zero_tag(frame)));
    for &slot in slots {
        out.say(format!(
            "{slot} {} {} {}",
            answer(&original_or_own_tag(frame, slot)),
            answer(&original_or_own_reference(frame, slot)),
            answer(&original_rows(frame, slot).map(|(country, appearance)| format!("{}/{}/{}", country.id, text(&country.tag), text(&appearance.cosmetic_tag))))
        ));
    }
}

fn looks(out: &mut Lines, frame: &DecodedFrame, names: &CountryNames<'_>) {
    let (Ok(countries), Ok(appearances), Ok(politics), Ok(parties)) = (
        frame.complete::<tables::Countries>(),
        frame.complete::<tables::CountryAppearance>(),
        frame.complete::<tables::Politics>(),
        frame.complete::<tables::PoliticalParties>(),
    ) else {
        out.say("no countries");
        return;
    };
    let appearances: BTreeMap<u32, _> = appearances.iter().map(|row| (row.country, row)).collect();
    let politics: BTreeMap<u32, _> = politics.iter().map(|row| (row.country, row)).collect();
    let parties: BTreeMap<(u32, u32), _> = parties.iter().map(|row| ((row.country, row.party), row)).collect();
    for country in countries {
        let appearance = appearances.get(&country.id).copied().filter(|_| country.id % 41 != 0);
        let ruling = politics.get(&country.id).map(|row| row.ruling_party).filter(|_| country.id % 43 != 0);
        let token = ruling.flatten().and_then(|party| parties.get(&(country.id, party))).map(|row| row.token.as_slice());
        let chain = flag_chain::Operands::of(country.id, &country.tag, appearance.map(|row| (row.cosmetic_tag.as_slice(), &row.original_tag_reference, &row.original_tag)), ruling, token).chain();
        out.say(format!("{} {}", country.id, chain_told(&chain)));
        let mut link = Some(country.canonical_slot);
        let mut chain = Vec::new();
        while let Some(slot) = link.filter(|slot| !chain.iter().any(|(held, _)| held == slot)) {
            let held = names.operands(slot).cloned().unwrap_or_else(|| Err("nobody".to_owned()));
            link = held.as_ref().ok().and_then(|held| held.overlord);
            chain.push((slot, held));
        }
        let look = Look {
            slot: country.canonical_slot,
            id: country.id,
            colour: (country.id % 3 != 0).then_some([country.id as u8, 0, 200]),
            chain,
            built: (country.id % 5 == 0).then_some(3),
            flag: FlagInputs {
                appearance: appearance.map(|row| (row.cosmetic_tag.clone(), row.original_tag_reference.clone(), if country.id % 7 == 0 { Recorded::NotRecorded } else { row.original_tag.clone() })),
                ruling,
                group: token.map(<[u8]>::to_vec),
            },
        };
        let bytes = look.encode();
        out.say(text(&bytes));
        out.say(bit(Look::decode(&bytes).is_ok_and(|held| held == look)));
        for cut in [0, 1, bytes.len() / 3, bytes.len() / 2, bytes.len() - 1] {
            out.say(format!("{cut} {}", answer(&Look::decode(&bytes[..cut]).map(|held| held.id))));
        }
        let mut other = bytes.clone();
        let place = made(u64::from(country.id), 9) as usize % bytes.len();
        other[place] ^= 1 << (country.id % 8);
        out.say(format!("changed {}", answer(&Look::decode(&other).map(|held| text(&held.encode())))));
        other = bytes;
        other.push(0);
        out.say(format!("longer {}", answer(&Look::decode(&other).map(|held| held.id))));
    }
}

fn models(out: &mut Lines, frame: &DecodedFrame, links: &crate::world::Links) {
    match equipment_countries::read(frame) {
        Err(why) => out.say(format!("!{why}")),
        Ok(held) => {
            for (slot, one) in &held {
                out.say(format!(
                    "{slot} {} {} {} {} {} {}",
                    one.tag,
                    one.cosmetic,
                    maybe(one.graphical_culture.as_ref()),
                    maybe(one.original_tag.as_ref()),
                    maybe(one.original_graphical_culture.as_ref()),
                    one.ruling_ideology.as_ref().map_or_else(|| "?".to_owned(), |held| maybe(held.as_ref()))
                ));
            }
        }
    }
    let of_state = |state: u32| if state % 29 == 0 { Err(format!("state {state} lies nowhere")) } else { Ok((state % 31 != 0).then(|| format!("continent {}", state % 7))) };
    match Prepared::read(frame, of_state) {
        Err(why) => out.say(format!("!{why}")),
        Ok(held) => {
            let raws: Vec<u32> = links.keys().copied().chain([0, 999_999]).collect();
            for raw in some(&raws, 2, frame.hour) {
                let context = match held.context(raw) {
                    Ok(None) => "-".to_owned(),
                    Ok(Some(one)) => format!("{} [{}] {}", one.country_tag, one.faction_tags.join(" "), answered(&one.capital_continent)),
                    Err(why) => format!("!{why}"),
                };
                out.say(format!("{raw} {} {} {} {context}", maybe(held.slot(raw)), maybe(held.capital_state(raw)), maybe(held.capital_continent_token(raw))));
            }
        }
    }
}
