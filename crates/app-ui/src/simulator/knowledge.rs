use egui::Id;
use naval_setup::catalogue::{Named, Technology};
use naval_setup::setup::{Nation, OWN_BONUSES, Track};
use naval_setup::wording;
use scene_style::TypeRole;
use std::collections::BTreeSet;

use super::{Desk, forces, parts};
use crate::components::{Availability, Kind, Size};
use crate::icons::Icon;
use crate::menu::{Menu, build};

pub(crate) const ADD_BONUS: &str = "Add A Bonus";
pub const NOT_CHOSEN: &str = "Not Chosen";
pub(crate) const CLEAR_RESEARCH: &str = "Clear";

fn matches(held: &Named, wanted: &str) -> bool {
    wanted.is_empty() || held.name.to_lowercase().contains(wanted) || held.detail.iter().any(|line| line.label.to_lowercase().contains(wanted))
}

pub fn research(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize, width: f32) {
    let Some(at) = forces::nations(m, desk, side) else { return };
    let id = Id::new(("simulator research", side, at));
    let known = &desk.setup.sides[side].nations[at].technologies;
    let mut years: Vec<Option<i32>> = desk.catalogue.technologies.iter().map(|held| held.year).collect();
    years.sort_unstable_by_key(|year| (year.is_none(), *year));
    years.dedup();
    let mut wanted = String::new();
    parts::padded(m, |m| {
        m.row(m.kit.c.button_gap, |m| {
            m.boxed(build::grow(build::column(0.0)), |m| wanted = parts::searched(m, id.with("find"), "Search Research"));
            let options: Vec<(Option<i32>, String)> = years.iter().flatten().map(|year| (Some(*year), format!("Everything Up To {year}"))).collect();
            let marks = build::Marks { shown: Some("Research Up To"), ..Default::default() };
            let width = m.kit.c.simulator_select_width;
            if let Some(Some(until)) = m.select_marked(id.with("until"), "Research Up To", &None, &options, width, &marks) {
                let all: Vec<String> = desk.catalogue.technologies.iter().filter(|held| held.year.is_none_or(|year| year <= until)).map(|held| held.item.key.clone()).collect();
                desk.change(None, |setup| {
                    if let Some(nation) = forces::nation(setup, side, at) {
                        nation.technologies.extend(all);
                    }
                });
            }
            if m.button_as(id.with("clear"), Kind::Quiet, Size::Small, None, CLEAR_RESEARCH, true).clicked() {
                let all: Vec<&str> = desk.catalogue.technologies.iter().map(|held| held.item.key.as_str()).collect();
                desk.change(None, |setup| {
                    if let Some(nation) = forces::nation(setup, side, at) {
                        nation.technologies.retain(|key| !all.contains(&key.as_str()));
                    }
                });
            }
        });
    });
    for year in years {
        let here: Vec<&Technology> = desk.catalogue.technologies.iter().filter(|held| held.year == year && matches(&held.item, &wanted)).collect();
        if here.is_empty() {
            continue;
        }
        crate::settings_page::hairline(m, true);
        let title = year.map_or_else(|| "Any Year".to_owned(), |year| year.to_string());
        let done = here.iter().filter(|held| known.contains(&held.item.key)).count();
        parts::section(m, &title, &format!("{done} Of {}", here.len()));
        let least = m.kit.c.simulator_choice_min_width;
        parts::grid(m, width, least, here, |m, held| {
            let on = known.contains(&held.item.key);
            if let Some(to) = parts::choice(m, id.with(held.item.key.as_str()), &held.item, Icon::Flask, on) {
                let key = held.item.key.clone();
                desk.change(None, |setup| {
                    if let Some(nation) = forces::nation(setup, side, at) {
                        if to {
                            nation.technologies.insert(key);
                        } else {
                            nation.technologies.remove(&key);
                        }
                    }
                });
            }
        });
    }
}

pub fn doctrine(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize, width: f32) {
    let Some(at) = forces::nations(m, desk, side) else { return };
    let id = Id::new(("simulator doctrine", side, at));
    let held = desk.setup.sides[side].nations[at].doctrine.clone();
    let grand = desk.catalogue.grand_doctrines.iter().find(|grand| Some(&grand.item.key) == held.grand.as_ref());
    let least = m.kit.c.simulator_choice_min_width;
    parts::section(m, "Grand Doctrine", grand.map_or(NOT_CHOSEN, |grand| grand.item.name.as_str()));
    parts::grid(m, width, least, &desk.catalogue.grand_doctrines, |m, choice| {
        let on = held.grand.as_ref() == Some(&choice.item.key);
        if let Some(to) = parts::choice(m, id.with(("grand", choice.item.key.as_str())), &choice.item, Icon::Medal, on) {
            let (key, tracks) = (choice.item.key.clone(), choice.tracks.clone());
            desk.change(None, |setup| {
                if let Some(nation) = forces::nation(setup, side, at) {
                    nation.doctrine.grand = to.then_some(key);
                    if to {
                        nation.doctrine.tracks.retain(|track, _| tracks.contains(track));
                    }
                }
            });
        }
    });
    if let Some(grand) = grand {
        parts::effect_grid(m, &grand.item.detail, width);
    }
    for track in &desk.catalogue.tracks {
        if grand.is_some_and(|grand| !grand.tracks.contains(&track.key)) {
            continue;
        }
        self::track(m, desk, (side, at), track, held.tracks.get(&track.key), id, width);
    }
}

fn track(m: &mut Menu<'_>, desk: &mut Desk<'_>, (side, at): (usize, usize), track: &Named, held: Option<&Track>, id: Id, width: f32) {
    let choices: Vec<_> = desk.catalogue.subdoctrines.iter().filter(|sub| sub.track == track.key).collect();
    let chosen = choices.iter().find(|sub| held.is_some_and(|held| held.subdoctrine == sub.item.key));
    let id = id.with(track.key.as_str());
    crate::settings_page::hairline(m, true);
    parts::section(m, &track.name, chosen.map_or(NOT_CHOSEN, |sub| sub.item.name.as_str()));
    let least = m.kit.c.simulator_choice_min_width;
    parts::grid(m, width, least, &choices, |m, sub| {
        let on = chosen.is_some_and(|chosen| chosen.item.key == sub.item.key);
        if let Some(to) = parts::choice(m, id.with(("sub", sub.item.key.as_str())), &sub.item, Icon::Medal, on) {
            let taken = to.then(|| Track { subdoctrine: sub.item.key.clone(), rewards: sub.rewards.len() as u8 });
            desk.change(None, |setup| {
                if let Some(nation) = forces::nation(setup, side, at) {
                    match taken {
                        Some(taken) => nation.doctrine.tracks.insert(track.key.clone(), taken),
                        None => nation.doctrine.tracks.remove(&track.key),
                    };
                }
            });
        }
    });
    let (Some(held), Some(chosen)) = (held, chosen) else { return };
    parts::effect_grid(m, &chosen.item.detail, width);
    parts::padded(m, |m| {
        m.labelled_part("Mastery Rewards", |m| {
            let span = wording::Span { low: 0.0, high: chosen.rewards.len() as f64, step: 1.0 };
            if let Some(to) = parts::slider(m, id.with("rewards"), "Mastery Rewards", f64::from(held.rewards), span, "") {
                desk.change(Some(id), |setup| {
                    if let Some(track) = forces::nation(setup, side, at).and_then(|nation| nation.doctrine.tracks.get_mut(&track.key)) {
                        track.rewards = to as u8;
                    }
                });
            }
        });
        for (number, reward) in chosen.rewards.iter().enumerate() {
            let earned = number < usize::from(held.rewards);
            m.dimmed(!earned, |m| {
                m.row(m.kit.menu.gap, |m| {
                    let ink = if earned { m.kit.c.overlay_ink } else { m.kit.c.quiet_ink };
                    m.text(&reward.name, if earned { TypeRole::LabelStrong } else { TypeRole::Label }, ink);
                    parts::quiet_label(m, &parts::told(reward).replace('\n', " · "));
                });
            });
        }
    });
}

fn bonuses(m: &mut Menu<'_>, desk: &mut Desk<'_>, (side, at): (usize, usize), nation: &Nation, id: Id) {
    let catalogue = desk.catalogue;
    let mut set = |spirit: &str, name: &str, value: Option<i64>| {
        desk.change(None, |setup| {
            let Some(nation) = forces::nation(setup, side, at) else { return };
            let held = nation.bonuses.entry(spirit.to_owned()).or_default();
            match value {
                Some(value) => held.insert(name.to_owned(), value),
                None => held.remove(name),
            };
            nation.bonuses.retain(|_, held| !held.is_empty());
        });
    };
    for (spirit, values) in &nation.bonuses {
        parts::caption(m, catalogue.named(spirit));
        for (name, value) in values {
            let label = catalogue.label(name);
            parts::line(m, false, label, |m| {
                let id = id.with((spirit.as_str(), name.as_str()));
                if let Some(to) = super::advanced::typed(m, id, label, *value) {
                    set(spirit, name, Some(to));
                }
                if m.icon_button(id.with("remove"), Icon::Close, &format!("Remove {label}"), false, Availability::Open).clicked() {
                    set(spirit, name, None);
                }
            });
        }
        crate::settings_page::hairline(m, true);
    }
    let mut options: Vec<(Option<String>, String)> = catalogue.bonuses.iter().map(|name| (Some(name.clone()), catalogue.label(name).to_owned())).collect();
    options.sort_by(|a, b| a.1.cmp(&b.1));
    let marks = build::Marks { shown: Some(ADD_BONUS), find: Some("Search Bonuses"), ..Default::default() };
    parts::padded(m, |m| {
        m.row(m.kit.c.button_gap, |m| {
            if let Some(Some(name)) = m.select_marked(id.with("add"), ADD_BONUS, &None, &options, m.kit.c.simulator_select_width, &marks) {
                set(OWN_BONUSES, &name, Some(wording::of_shares(wording::USUAL_BONUS)));
            }
        });
    });
    crate::settings_page::hairline(m, true);
}

pub fn spirits(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize, width: f32) {
    let Some(at) = forces::nations(m, desk, side) else { return };
    let id = Id::new(("simulator spirits", side, at));
    let nation = &desk.setup.sides[side].nations[at];
    bonuses(m, desk, (side, at), nation, id.with("bonuses"));
    let mut wanted = String::new();
    parts::padded(m, |m| wanted = parts::searched(m, id.with("find"), "Search Spirits, Laws And Advisors"));
    let mut held: Vec<_> = desk
        .catalogue
        .spirits
        .iter()
        .map(|spirit| (nation.holds(&spirit.item.key), spirit))
        .filter(|(on, spirit)| *on || !wanted.is_empty() || spirit.countries.is_empty() || spirit.countries.contains(&nation.tag))
        .filter(|(_, spirit)| matches(&spirit.item, &wanted))
        .collect();
    held.sort_by_key(|(on, _)| !on);
    let mut listed = BTreeSet::new();
    held.retain(|(on, spirit)| listed.insert((&spirit.item.name, parts::told(&spirit.item))) || *on);
    let active = held.iter().filter(|(on, _)| *on).count();
    for (title, wanted) in [("Active", true), ("Available", false)] {
        let here: Vec<_> = held.iter().filter(|(on, _)| *on == wanted).collect();
        if here.is_empty() {
            continue;
        }
        if !wanted && active > 0 {
            crate::settings_page::hairline(m, true);
        }
        parts::section(m, title, &wording::count(here.len() as u32));
        let least = m.kit.c.simulator_choice_min_width;
        parts::grid(m, width, least, here, |m, (on, spirit)| {
            if let Some(to) = parts::choice(m, id.with(spirit.item.key.as_str()), &spirit.item, Icon::Flag, *on) {
                let key = spirit.item.key.clone();
                desk.change(None, |setup| {
                    if let Some(nation) = forces::nation(setup, side, at) {
                        if to {
                            nation.ideas.insert(key);
                        } else {
                            nation.ideas.remove(&key);
                            nation.bonuses.remove(&key);
                        }
                    }
                });
            }
        });
    }
}
