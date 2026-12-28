use crate::tell::{Lines, Tell, answer, bit, list, maybe, yes};
use replay_data::rows::{Recorded, tables};
use replay_derive::directed_war_derive::ReceiverWars;
use replay_derive::directed_wars::{Owner, OwnerLookup};
use replay_derive::naval_mine_levels::Levels;
use replay_derive::naval_region_control::{ControlContext, Snapshot, World, control, family, raw_roster, regional_rows, share};
use replay_derive::naval_repairs::Sources;
use replay_derive::visibility::*;
use replay_derive::transport_subject_access;
use replay_frame::frame::DecodedFrame;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

pub type Links = BTreeMap<u32, u32>;

pub fn links_of(frame: &DecodedFrame) -> Result<Links, String> {
    let rows = frame.complete::<tables::CountryLinks>().map_err(|error| error.to_string())?;
    Ok(rows.iter().map(|row| (row.id, row.canonical_slot)).collect())
}

pub fn slots_of(links: &Links) -> Vec<u32> {
    let mut slots: BTreeSet<u32> = links.values().copied().collect();
    slots.insert(0);
    slots.insert(slots.last().copied().unwrap_or(0) + 1);
    slots.into_iter().collect()
}

pub fn raws_of(links: &Links) -> Vec<u32> {
    let mut raws: BTreeSet<u32> = links.keys().copied().collect();
    raws.insert(0);
    raws.insert(999_999);
    raws.into_iter().collect()
}

pub fn some<T: Copy>(all: &[T], every: usize, hour: i32) -> Vec<T> {
    let from = hour.rem_euclid(every as i32) as usize;
    all.iter().skip(from).step_by(every).copied().collect()
}

fn facts(asked: impl IntoIterator<Item = (u32, Result<bool, String>)>) -> String {
    let (mut held, mut refused) = (Vec::new(), Vec::new());
    for (id, answer) in asked {
        match answer {
            Ok(true) => held.push(id.to_string()),
            Ok(false) => {}
            Err(why) => refused.push(format!("{id}!{why}")),
        }
    }
    format!("{}|{}", list(held), list(refused))
}

fn told<T>(held: Result<T, &'static str>) -> Result<T, String> {
    held.map_err(str::to_owned)
}

pub fn tell(tell: &mut Tell, at: &str, frame: &DecodedFrame) {
    let hour = frame.hour;
    let links = match links_of(frame) {
        Ok(links) => links,
        Err(why) => {
            tell.topic(at, "links", |out| out.say(format!("!{why}")));
            return;
        }
    };
    let (slots, raws) = (slots_of(&links), raws_of(&links));
    tell.topic(at, "links", |out| {
        for (raw, slot) in &links {
            out.say(format!("{raw}>{slot}"));
        }
        let references = raw_references(&links);
        for slot in &slots {
            out.say(format!("{slot}: {} {}", list(references.get(slot).into_iter().flatten()), bit(references.contains_key(slot))));
        }
        for &raw in &raws {
            out.say(format!("{raw} {} {}", maybe(links.get(&raw)), answer(&map_intel_slot(&links, raw))));
        }
    });
    tell.topic(at, "families", |out| families(out, frame, &links, &slots));
    tell.topic(at, "relations", |out| relations(out, frame, &links, &slots));
    tell.topic(at, "access", |out| access(out, frame, &links, &slots));
    tell.topic(at, "intel", |out| intel(out, frame, &links, &some(&slots, 5, hour), &slots, &raws));
    tell.topic(at, "shared", |out| shared(out, frame, &links, &slots, &raws));
    tell.topic(at, "wars", |out| wars(out, frame, &slots, &raws));
    tell.topic(at, "transport", |out| transport(out, frame, &links, &slots));
    tell.topic(at, "mines", |out| mines(out, frame, &links, &raws));
    tell.topic(at, "repairs", |out| repairs(out, frame, &links));
    tell.topic(at, "control", |out| supremacy(out, frame, &links, &some(&slots, 60, hour)));
}

fn families(out: &mut Lines, frame: &DecodedFrame, links: &Links, slots: &[u32]) {
    let held = match Families::read(frame, links) {
        Ok(held) => held,
        Err(why) => {
            out.say(format!("!{why}"));
            Families::default()
        }
    };
    let factions: BTreeSet<u64> = held.members().map(|member| member.1).collect();
    out.say(list(held.members().map(|(slot, faction)| format!("{slot}:{faction}"))));
    for &a in slots {
        let with = |asked: &dyn Fn(u32) -> bool| list(slots.iter().filter(|&&b| asked(b)));
        out.say(format!("{a} faction {} partners {}", maybe(held.faction(a)), list(held.partners(a))));
        out.say(format!("family {} same {} shared {}", with(&|b| held.family(a, b)), with(&|b| held.same_faction(a, b)), with(&|b| held.counter_shared(a, b))));
        out.say(list(factions.iter().map(|&faction| bit(held.member_of_faction(a, faction)))));
    }
    match held.with_attaches(frame, links) {
        Ok(held) => {
            for &a in slots {
                out.say(format!("fog {}", list(slots.iter().filter(|&&b| held.allied_for_fog(a, b)))));
            }
        }
        Err(why) => out.say(format!("!{why}")),
    }
}

fn relations(out: &mut Lines, frame: &DecodedFrame, links: &Links, slots: &[u32]) {
    let held = match Relations::read(frame, links) {
        Ok(held) => held,
        Err(why) => {
            out.say(format!("!{why}"));
            return;
        }
    };
    for &a in slots {
        let with = |asked: &dyn Fn(u32) -> bool| list(slots.iter().filter(|&&b| asked(b)));
        out.say(format!("{a} enemies {} war {}", list(held.enemies(a)), with(&|b| held.at_war(a, b))));
        out.say(format!("same {} shared {} fog {}", with(&|b| held.same_faction(a, b)), with(&|b| held.shared(a, b)), with(&|b| held.allied_for_fog(a, b))));
    }
}

fn access(out: &mut Lines, frame: &DecodedFrame, links: &Links, slots: &[u32]) {
    let held = match AccessLinks::read(frame, links) {
        Ok(held) => held,
        Err(why) => {
            out.say(format!("!{why}"));
            return;
        }
    };
    let relations = Relations::read(frame, links).unwrap_or_default();
    for &a in slots {
        let with = |asked: &dyn Fn(u32) -> bool| list(slots.iter().filter(|&&b| asked(b)));
        out.say(format!("{a} military {} docking {} port {}", with(&|b| held.military(a, b)), with(&|b| held.docking(a, b)), with(&|b| relations.known_port(&held, a, b))));
    }
    let (Ok(provinces), Ok(states)) = (frame.complete::<tables::Provinces>(), frame.complete::<tables::States>()) else {
        out.say("no provinces");
        return;
    };
    let owners: BTreeMap<u32, u32> = states.iter().filter_map(|state| Some((state.id, *links.get(&state.owner)?))).collect();
    for viewer in some(slots, 90, frame.hour) {
        out.say(format!(
            "{viewer} enters {}",
            list(provinces.iter().filter(|row| {
                let province = ProvinceAccess { lake: row.id % 97 == 0, sea: row.id % 11 == 0, state_owner: owners.get(&row.state).copied(), controller: links.get(&row.controller).copied() };
                relations.province_access(&held, viewer, province)
            }).map(|row| row.id))
        ));
    }
}

fn intel(out: &mut Lines, frame: &DecodedFrame, links: &Links, owners: &[u32], slots: &[u32], raws: &[u32]) {
    let held = Intel { rows: frame.complete::<tables::CountryIntel>().map_err(|_| "CountryIntel"), raws: raw_references(links) };
    for (name, branch) in [("army", IntelBranch::Army), ("navy", IntelBranch::Navy), ("air", IntelBranch::Air)] {
        for &owner in owners {
            let known = slots.iter().filter_map(|&target| match held.channel(owner, target, branch) {
                Ok(0) => None,
                other => Some(format!("{target}={}", answer(&other))),
            });
            out.say(format!("{name} {owner} {}", list(known)));
        }
        let known = raws.iter().filter_map(|&raw| match held.zero_channel(frame, raw, links.get(&raw).copied().unwrap_or(0), branch) {
            Ok(0) => None,
            other => Some(format!("{raw}={}", answer(&other))),
        });
        out.say(format!("{name} zero {}", list(known)));
    }
}

fn shared(out: &mut Lines, frame: &DecodedFrame, links: &Links, slots: &[u32], raws: &[u32]) {
    out.say(answer(&reserved(frame).and_then(reserved_faction)));
    for a in some(raws, 17, frame.hour) {
        out.say(format!("{a} is {}", facts(raws.iter().map(|&b| (b, told(map_intel_equal(links, a, b)))))));
    }
    out.say(format!("reverse {}", facts(slots.iter().map(|&target| (target, told(reverse_zero_shared(frame, links, target)))))));
    out.say(format!("forward {}", facts(slots.iter().map(|&owner| (owner, told(forward_zero_shared(frame, links, owner)))))));
    for receiver in some(raws, 23, frame.hour) {
        for military in [false, true] {
            out.say(format!("{receiver} {} hears of {}", bit(military), facts(raws.iter().map(|&target| (target, told(event_shared(frame, links, receiver, target, military)))))));
        }
    }
    let zero = ZeroVisibility::read_tables(frame, links);
    out.say(format!("stale {} {} {}", bit(zero.reverse_stale_at(frame.hour)), bit(zero.reverse_stale_at(frame.hour + 1)), bit(zero.reverse_stale_at(frame.hour + 24))));
    out.say(format!("all forward {}", facts(slots.iter().map(|&owner| (owner, told(zero.forward_shared(owner)))))));
    out.say(format!("all reverse {}", facts(slots.iter().map(|&target| (target, told(zero.reverse_shared(target)))))));
    if let Ok(rows) = frame.complete::<tables::CountryCounterInputs>() {
        for row in rows {
            let Recorded::Value(Some(subject)) = &row.zero_subject else { continue };
            let targets = some(slots, 40, frame.hour);
            out.say(format!("{} subject {}", row.country, facts(targets.iter().map(|&target| (target, told(map_intel_subject(subject, links, Ok(target))))))));
            out.say(yes(&map_intel_subject(subject, links, Err("nobody"))));
            let slot_of = |raw: u32| links.get(&raw).copied().ok_or_else(|| format!("no {raw}"));
            out.say(facts(targets.iter().map(|&target| (target, transport_subject_access::matches(subject, Ok(target), slot_of)))));
            out.say(yes(&transport_subject_access::matches(subject, Err("nobody".to_owned()), slot_of)));
        }
    }
}

fn wars(out: &mut Lines, frame: &DecodedFrame, slots: &[u32], raws: &[u32]) {
    for &slot in slots {
        out.say(format!("{slot} {}", answer(&ReceiverWars::read(frame, slot).map(|held| list(held.targets())))));
    }
    let lookup = OwnerLookup::new(frame);
    for raw in some(raws, 9, frame.hour) {
        match lookup.owner(raw) {
            Err(why) => out.say(format!("{raw} !{why}")),
            Ok(owner) => {
                out.say(format!("{raw} is {}", owner.slot()));
                out.say(format!("active {}", facts(raws.iter().map(|&target| (target, owner.pointer_active(target))))));
                out.say(format!("slots {}", facts(slots.iter().map(|&target| (target, owner.pointer_active_slot(target))))));
                out.say(format!("same {}", facts(raws.iter().map(|&target| (target, owner.same_country(target))))));
                out.say(format!("war {}", facts(raws.iter().map(|&target| (target, owner.at_war(target))))));
            }
        }
    }
    for raw in some(raws, 97, frame.hour) {
        out.say(match Owner::new(frame, raw) {
            Err(why) => format!("{raw} !{why}"),
            Ok(owner) => format!("{raw} alone {} {}", owner.slot(), facts(slots.iter().map(|&target| (target, owner.pointer_active_slot(target))))),
        });
    }
}

fn transport(out: &mut Lines, frame: &DecodedFrame, links: &Links, slots: &[u32]) {
    let rows = match frame.complete::<tables::RelationLinks>() {
        Ok(rows) => rows,
        Err(why) => {
            out.say(format!("!{why}"));
            return;
        }
    };
    for (&raw, &slot) in links {
        let mut said = Vec::new();
        for &target in slots {
            match transport_subject_access::current(rows, raw, slot, target, frame.hour) {
                Ok(None) => {}
                Ok(Some(held)) => said.push(format!("{target}:{}{}:{}", bit(held.complete_owner), maybe(held.target_raw), held.subject.is_some())),
                Err(why) => said.push(format!("{target}!{why}")),
            }
        }
        out.say(format!("{raw} {}", list(said)));
    }
}

fn mines(out: &mut Lines, frame: &DecodedFrame, links: &Links, raws: &[u32]) {
    let held = match Levels::read(frame, links) {
        Ok(held) => held,
        Err(why) => {
            out.say(format!("!{why}"));
            return;
        }
    };
    for &raw in raws {
        let known = (0..=330).filter_map(|region| match held.amount(raw, region) {
            Ok(0) => None,
            other => Some(format!("{region}={}", answer(&other))),
        });
        out.say(format!("{raw} {}", list(known)));
    }
}

fn repairs(out: &mut Lines, frame: &DecodedFrame, links: &Links) {
    let relations = Relations::read(frame, links);
    let held = Sources::new(frame, links, relations.as_ref().map_err(|why| *why));
    let bases = match frame.complete::<tables::NavalBases>() {
        Ok(bases) => bases,
        Err(why) => {
            out.say(format!("!{why}"));
            return;
        }
    };
    for base in bases {
        out.say(match held.capacity(base) {
            Ok(held) => format!("{} {} of {} {}", base.province, held.used, held.level, maybe(held.colour)),
            Err(why) => format!("{} !{why}", base.province),
        });
        out.say(match held.selected(base) {
            Ok(held) => list(held.iter().map(|one| format!("{}:{}", one.ordinal, one.ship))),
            Err(why) => format!("!{why}"),
        });
        out.say(yes(&replay_derive::naval_repairs::country_list_contains(&base.countries, base.country, |raw| links.get(&raw).copied())));
    }
}

fn supremacy(out: &mut Lines, frame: &DecodedFrame, links: &Links, viewers: &[u32]) {
    let regions: BTreeSet<u32> = frame.complete::<tables::NavalSupremacy>().map(|rows| rows.iter().map(|row| row.region).collect()).unwrap_or_else(|_| BTreeSet::from([1]));
    let world = World::new(frame, links);
    for &viewer in viewers {
        for kind in 0..4 {
            out.say(format!("{viewer} roster {kind} {}", answer(&raw_roster(frame, viewer, kind).map(list))));
        }
        let (factions, subjects) = (OnceLock::new(), OnceLock::new());
        out.say(format!("family {}", facts(slots_of(links).iter().map(|&source| (source, family(frame, links, source, viewer, &factions, &subjects))))));
        let mut context = ControlContext::shared(&world, viewer);
        for &region in &regions {
            out.say(format!("{region} rows {}", answer(&regional_rows(frame, region).map(|rows| list(rows.iter().map(|row| row.country))))));
            out.say(match context.sums(region) {
                Ok((friendly, enemy)) => format!("sums {friendly} {enemy} {} {}", answer(&control(friendly, enemy, 100_000, 50_000)), answer(&share(friendly, enemy))),
                Err(why) => format!("sums !{why}"),
            });
            for minimum in [0, 100_000, 5_000_000] {
                out.say(match context.share(region, minimum) {
                    Ok((friendly, enemy)) => format!("share {friendly} {enemy}"),
                    Err(why) => format!("share !{why}"),
                });
            }
            out.say(match Snapshot::read(frame, viewer, region, 100_000, links) {
                Ok(held) => format!(
                    "all {} {} {} {} {} {} control {} share {}",
                    held.rows.len(),
                    held.friendly,
                    held.enemy,
                    held.ratio_friendly,
                    held.ratio_enemy,
                    held.raw_enemy,
                    answer(&held.control(100_000, 70_000)),
                    answer(&held.share())
                ),
                Err(why) => format!("all !{why}"),
            });
        }
    }
}
