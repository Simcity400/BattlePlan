use egui::Id;
use naval_setup::catalogue::{Named, Technology};
use naval_setup::setup::{Nation, OWN_BONUSES, Track};
use naval_setup::wording;
use scene_style::TypeRole;
use std::collections::BTreeSet;
use taffy::prelude::*;

use super::{Desk, forces, parts};
use crate::components::{Availability, Kind, Size};
use crate::icons::Icon;
use crate::menu::{Menu, build};

pub const NO_GRAND_DOCTRINE: &str = "No Grand Doctrine";
pub const ADD_BONUS: &str = "Add A Bonus";
pub const NOT_CHOSEN: &str = "Not Chosen";
pub const CLEAR_RESEARCH: &str = "Clear";

pub fn item(m: &mut Menu<'_>, id: Id, first: bool, held: &Named, on: bool) -> Option<bool> {
    if !first {
        crate::settings_page::hairline(m, true);
    }
    let c = m.kit.c;
    let style = Style { min_size: taffy::Size { width: auto(), height: length(c.simulator_row_height) }, padding: build::pad(c.settings_row_pad_x, m.kit.space(scene_style::SpaceRole::Xs)), ..build::row(c.simulator_gap) };
    m.boxed(style, |m| {
        parts::picture(m, held.icon.as_deref(), &held.name, c.simulator_row_height, c.simulator_icon_size);
        m.boxed(build::grow(build::column(0.0)), |m| {
            m.label(&held.name, TypeRole::Body, c.overlay_ink, false);
            m.lines(&parts::told(held).replace('\n', ", "), TypeRole::Label, c.quiet_ink, wording::SHORT_NOTE);
        });
        m.switch(id, on, &held.name, Availability::Open).to
    })
}

fn matches(held: &Named, wanted: &str) -> bool {
    wanted.is_empty() || held.name.to_lowercase().contains(wanted) || held.detail.iter().any(|line| line.label.to_lowercase().contains(wanted))
}

pub fn research(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize) {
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
        parts::caption(m, &title);
        for (row, held) in here.into_iter().enumerate() {
            let on = known.contains(&held.item.key);
            if let Some(to) = item(m, id.with(held.item.key.as_str()), row == 0, &held.item, on) {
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
        }
    }
}

pub fn doctrine(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize) {
    let Some(at) = forces::nations(m, desk, side) else { return };
    let id = Id::new(("simulator doctrine", side, at));
    let held = desk.setup.sides[side].nations[at].doctrine.clone();
    let mut options = vec![(None, NO_GRAND_DOCTRINE.to_owned())];
    options.extend(desk.catalogue.grand_doctrines.iter().map(|grand| (Some(grand.item.key.clone()), grand.item.name.clone())));
    let grand = desk.catalogue.grand_doctrines.iter().find(|grand| Some(&grand.item.key) == held.grand.as_ref());
    parts::line(m, true, "Grand Doctrine", |m| {
        parts::picture(m, grand.and_then(|grand| grand.item.icon.as_deref()), "doctrine", m.kit.c.simulator_row_height, m.kit.c.simulator_icon_size);
        if let Some(to) = parts::select(m, id.with("grand"), "Grand Doctrine", &held.grand, &options) {
            let tracks = desk.catalogue.grand_doctrines.iter().find(|grand| Some(&grand.item.key) == to.as_ref()).map(|grand| grand.tracks.clone());
            desk.change(None, |setup| {
                if let Some(nation) = forces::nation(setup, side, at) {
                    nation.doctrine.grand = to;
                    if let Some(tracks) = tracks {
                        nation.doctrine.tracks.retain(|track, _| tracks.contains(track));
                    }
                }
            });
        }
    });
    if let Some(grand) = grand {
        parts::padded(m, |m| parts::effects(m, &grand.item.detail, usize::MAX));
    }
    for track in &desk.catalogue.tracks {
        if grand.is_some_and(|grand| !grand.tracks.contains(&track.key)) {
            continue;
        }
        self::track(m, desk, (side, at), track, held.tracks.get(&track.key), id);
    }
}

fn track(m: &mut Menu<'_>, desk: &mut Desk<'_>, (side, at): (usize, usize), track: &Named, held: Option<&Track>, id: Id) {
    let choices: Vec<_> = desk.catalogue.subdoctrines.iter().filter(|sub| sub.track == track.key).collect();
    let mut options = vec![(None, NOT_CHOSEN.to_owned())];
    options.extend(choices.iter().map(|sub| (Some(sub.item.key.clone()), sub.item.name.clone())));
    let chosen = choices.iter().find(|sub| held.is_some_and(|held| held.subdoctrine == sub.item.key));
    let current = held.map(|held| held.subdoctrine.clone());
    let id = id.with(track.key.as_str());
    parts::line(m, false, &track.name, |m| {
        parts::picture(m, chosen.and_then(|sub| sub.item.icon.as_deref()), "doctrine", m.kit.c.simulator_row_height, m.kit.c.simulator_icon_size);
        if let Some(to) = parts::select(m, id.with("sub"), &track.name, &current, &options) {
            let rewards = to.as_ref().and_then(|key| choices.iter().find(|sub| sub.item.key == *key)).map_or(0, |sub| sub.rewards.len());
            desk.change(None, |setup| {
                if let Some(nation) = forces::nation(setup, side, at) {
                    match to {
                        Some(subdoctrine) => nation.doctrine.tracks.insert(track.key.clone(), Track { subdoctrine, rewards: rewards as u8 }),
                        None => nation.doctrine.tracks.remove(&track.key),
                    };
                }
            });
        }
    });
    let (Some(held), Some(chosen)) = (held, chosen) else { return };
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
        parts::effects(m, &chosen.item.detail, usize::MAX);
        for (number, reward) in chosen.rewards.iter().enumerate() {
            let earned = number < usize::from(held.rewards);
            m.dimmed(!earned, |m| {
                let ink = if earned { m.kit.c.overlay_ink } else { m.kit.c.quiet_ink };
                m.text(&reward.name, TypeRole::Label, ink);
                if earned {
                    parts::effects(m, &reward.detail, usize::MAX);
                }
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

pub fn spirits(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize) {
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
    for (on, spirit) in held {
        if let Some(to) = item(m, id.with(spirit.item.key.as_str()), false, &spirit.item, on) {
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
    }
}
