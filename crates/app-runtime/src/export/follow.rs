use std::collections::{BTreeMap, BTreeSet};

use app_state::export::{CameraSpec, FollowTarget, UnitRef};
use replay_data::rows::{TableId, tables};
use replay_frame::frame::DecodedFrame;
use video_export::follow::{self, Bounds, Provinces, Seen, Stretch, Target};
use viewer::embed::reader_frames::{Framed, Frames};

use super::{Control, Stopped};

pub const TABLES: [TableId; 8] = [
    TableId::Provinces,
    TableId::CountryLinks,
    TableId::Countries,
    TableId::WarRelations,
    TableId::Divisions,
    TableId::OrdersGroups,
    TableId::OrdersGroupMembers,
    TableId::ArmyGroupMembers,
];

pub const NO_COUNTRY: &str = app_state::export::CHOOSE_A_COUNTRY;
pub const NEVER_SEEN: &str = "The followed target is not in the recording anywhere in this range";
pub const NO_PROVINCES: &str = "The map's province links did not load, so Follow cannot frame its target";

#[derive(Clone, Debug, PartialEq)]
pub struct Followed {
    pub targets: Vec<Bounds>,
    pub held: Vec<Stretch>,
    pub fronts: Vec<(i32, i32)>,
}

fn date(hour: i32) -> String {
    widget_core::date::format_date_time(hour)
}

struct Hour<'a> {
    frame: &'a DecodedFrame,
    hour: i32,
}

impl Hour<'_> {
    fn links(&self) -> Result<BTreeMap<u32, u32>, String> {
        let links = self.frame.complete::<tables::CountryLinks>().map_err(|why| format!("Not recorded · CountryLinks · {} · {why}", date(self.hour)))?;
        let countries = self.frame.complete::<tables::Countries>().map_err(|why| format!("Not recorded · Countries · {} · {why}", date(self.hour)))?;
        Ok(countries.iter().map(|row| (row.id, row.canonical_slot)).chain(links.iter().map(|row| (row.id, row.canonical_slot))).collect())
    }

    fn bind_country(&self, camera: &mut CameraSpec) -> Result<(), Stopped> {
        if camera.country_slot.is_some() || camera.follow == FollowTarget::Unit {
            return Ok(());
        }
        let tag = camera.country.as_deref().ok_or_else(|| Stopped::failed(NO_COUNTRY))?;
        let Ok(countries) = self.frame.complete::<tables::Countries>() else { return Ok(()) };
        let mut matches = countries.iter().filter(|row| row.tag == tag.as_bytes()).map(|row| row.canonical_slot);
        if let Some(slot) = matches.next() {
            if matches.any(|other| other != slot) {
                return Err(Stopped::failed(format!("{tag} names more than one country · {}", date(self.hour))));
            }
            camera.country_slot = Some(slot);
        }
        Ok(())
    }

    fn land(&self, provinces: &Provinces, camera: &CameraSpec, target: Target, control: &Control) -> Result<(Bounds, bool), String> {
        let links = self.links()?;
        let slot = camera.country_slot.ok_or_else(|| format!("{} is not a country · {}", camera.country.as_deref().unwrap_or_default(), date(self.hour)))?;
        let rows = self.frame.complete::<tables::Provinces>().map_err(|why| format!("Not recorded · Provinces · {} · {why}", date(self.hour)))?;
        let controller = rows.iter()
            .take_while(|_| !control.cancelled())
            .filter_map(|row| links.get(&row.controller).map(|slot| (row.id, *slot)))
            .collect();
        if control.cancelled() {
            return Err(super::CANCELLED.to_owned());
        }
        let enemies: BTreeSet<u32> = match target {
            Target::Territory => BTreeSet::new(),
            Target::Front => {
                let wars = self.frame.complete::<tables::WarRelations>().map_err(|why| format!("Not recorded · WarRelations · {} · {why}", date(self.hour)))?;
                wars.iter()
                    .filter(|war| war.cancel == 0)
                    .filter_map(|war| Some((*links.get(&war.first_country)?, *links.get(&war.second_country)?)))
                    .filter_map(|(a, b)| if a == slot { Some(b) } else if b == slot { Some(a) } else { None })
                    .collect()
            }
        };
        let tag = camera.country.clone().unwrap_or_else(|| format!("country {slot}"));
        follow::framed(target, provinces, &controller, slot, &enemies).ok_or_else(|| format!("{tag} controls no land · {}", date(self.hour)))
    }

    fn division_points(&self, provinces: &Provinces, ids: &BTreeSet<u64>) -> Result<Vec<Bounds>, String> {
        let divisions = self.frame.complete::<tables::Divisions>().map_err(|why| format!("Not recorded · Divisions · {} · {why}", date(self.hour)))?;
        Ok(divisions.iter().filter(|row| ids.contains(&row.id)).filter_map(|row| provinces.bounds.get(&row.province).map(|bounds| Bounds::point(bounds.center()))).collect())
    }

    fn unit(&self, provinces: &Provinces, unit: UnitRef) -> Result<Bounds, String> {
        match unit {
            UnitRef::Division(id) => {
                let points = self.division_points(provinces, &BTreeSet::from([id]))?;
                points.first().copied().ok_or_else(|| format!("Not in the recording · {}", date(self.hour)))
            }
            UnitRef::Army(id) => {
                let groups = self.frame.complete::<tables::OrdersGroups>().map_err(|why| format!("Not recorded · OrdersGroups · {} · {why}", date(self.hour)))?;
                let group = groups.iter().find(|row| row.handle == id).ok_or_else(|| format!("Dissolved · {}", date(self.hour)))?;
                let mut armies = BTreeSet::from([id]);
                if group.is_army_group != 0 {
                    let children = self.frame.complete::<tables::ArmyGroupMembers>().map_err(|why| format!("Not recorded · ArmyGroupMembers · {} · {why}", date(self.hour)))?;
                    armies.extend(children.iter().filter(|row| row.group == id).map(|row| row.child));
                }
                let members = self.frame.complete::<tables::OrdersGroupMembers>().map_err(|why| format!("Not recorded · OrdersGroupMembers · {} · {why}", date(self.hour)))?;
                let units: BTreeSet<u64> = members.iter().filter(|row| armies.contains(&row.group)).map(|row| row.unit).collect();
                let name = match &group.name {
                    replay_data::rows::Recorded::Value(Some(name)) => String::from_utf8_lossy(name).into_owned(),
                    _ => format!("army {id}"),
                };
                Bounds::of(self.division_points(provinces, &units)?).ok_or_else(|| format!("No divisions in {name} · {}", date(self.hour)))
            }
        }
    }
}

fn seen(frame: &DecodedFrame, hour: i32, camera: &mut CameraSpec, provinces: &Provinces, control: &Control) -> Result<(Seen, bool), Stopped> {
    let at = Hour { frame, hour };
    at.bind_country(camera)?;
    let result = match camera.follow {
        FollowTarget::Front => at.land(provinces, camera, Target::Front, control),
        FollowTarget::Territory => at.land(provinces, camera, Target::Territory, control),
        FollowTarget::Unit => match camera.unit {
            Some(unit) => at.unit(provinces, unit).map(|bounds| (bounds, false)),
            None => Err(app_state::export::CHOOSE_A_UNIT.to_owned()),
        },
    };
    control.check()?;
    Ok(match result {
        Ok((bounds, front)) => (Seen::At(bounds), front),
        Err(why) => (Seen::Missing(why), false),
    })
}

pub fn followed(frames: &Frames, branch: u64, hours: &[i32], camera: &CameraSpec, provinces: &Provinces, control: &Control) -> Result<Followed, Stopped> {
    let mut camera = camera.clone();
    let mut seen_hours = Vec::with_capacity(hours.len());
    let mut fronts = Vec::with_capacity(hours.len());
    for &hour in hours {
        let sample = control.read(frames.generation(), || frames.at(branch, hour, &TABLES, None))?;
        let (seen, front) = match sample {
            Framed::Frame(frame) => seen(&frame, hour, &mut camera, provinces, control)?,
            Framed::Gap(why) | Framed::Refused(why) => (Seen::Missing(format!("Not recorded · {} · {why}", date(hour))), false),
            Framed::NotReady => (Seen::Missing(format!("Not recorded · {}", date(hour))), false),
        };
        seen_hours.push(seen);
        fronts.push(front);
    }
    control.check()?;
    let held = follow::hold(0, &seen_hours).ok_or_else(|| control.stopped(NEVER_SEEN))?;
    let stretches = held.held.iter().map(|stretch| Stretch { first: hours[stretch.first as usize], last: hours[stretch.last as usize], reason: stretch.reason.clone() }).collect();
    let fronts = follow::spans(0, &fronts).into_iter().map(|(first, last)| (hours[first as usize], hours[last as usize])).collect();
    Ok(Followed { targets: held.targets, held: stretches, fronts })
}

pub const UNIT_TABLES: [TableId; 7] = [TableId::CountryLinks, TableId::Countries, TableId::Divisions, TableId::DivisionStatus, TableId::OrdersGroups, TableId::UnitLeaders, TableId::Characters];
pub const UNIT_SAMPLES: i32 = 160;

fn text(name: &replay_data::rows::Recorded<Option<Vec<u8>>>) -> Option<String> {
    match name {
        replay_data::rows::Recorded::Value(Some(name)) if !name.is_empty() => Some(String::from_utf8_lossy(name).into_owned()),
        _ => None,
    }
}

pub fn unit_hours(from: i32, to: i32) -> Vec<i32> {
    let step = ((to - from) / UNIT_SAMPLES).max(1);
    let mut hours: Vec<i32> = (from..to).step_by(step as usize).collect();
    hours.push(to);
    hours
}

pub fn units(frames: &Frames, branch: u64, hours: &[i32], slot: u32) -> Vec<app_base::ui_types::UnitChoice> {
    use app_base::ui_types::UnitChoice;
    let mut armies: BTreeMap<u64, (UnitChoice, i32)> = BTreeMap::new();
    let mut divisions: BTreeMap<u64, (UnitChoice, i32)> = BTreeMap::new();
    let last = hours.last().copied().unwrap_or_default();
    for &hour in hours {
        let Framed::Frame(frame) = frames.at(branch, hour, &UNIT_TABLES, None) else { continue };
        let at = Hour { frame: &frame, hour };
        let Ok(links) = at.links() else { continue };
        let ours = |country: u32| links.get(&country) == Some(&slot);
        let leaders: BTreeMap<u32, u32> = frame.complete::<tables::UnitLeaders>().map(|rows| rows.iter().map(|row| (row.id, row.character_id)).collect()).unwrap_or_default();
        let characters: BTreeMap<u32, String> = frame.complete::<tables::Characters>().map(|rows| rows.iter().filter(|row| !row.name.is_empty()).map(|row| (row.id, String::from_utf8_lossy(&row.name).into_owned())).collect()).unwrap_or_default();
        if let Ok(groups) = frame.complete::<tables::OrdersGroups>() {
            for row in groups.iter().filter(|row| ours(row.country)) {
                let commander = u32::try_from(row.leader).ok().and_then(|leader| leaders.get(&leader)).and_then(|character| characters.get(character)).cloned();
                let name = text(&row.name).unwrap_or_else(|| format!("Army {}", row.handle));
                let choice = UnitChoice { unit: UnitRef::Army(row.handle), name, commander, group: row.is_army_group != 0, ended: None };
                armies.insert(row.handle, (choice, hour));
            }
        }
        let names: BTreeMap<u64, String> = frame.complete::<tables::DivisionStatus>().map(|rows| rows.iter().filter_map(|row| text(&row.name).map(|name| (row.division, name))).collect()).unwrap_or_default();
        if let Ok(rows) = frame.complete::<tables::Divisions>() {
            for row in rows.iter().filter(|row| ours(row.logical_owner)) {
                let name = names.get(&row.id).cloned().unwrap_or_else(|| format!("Division {}", row.id));
                divisions.insert(row.id, (UnitChoice { unit: UnitRef::Division(row.id), name, commander: None, group: false, ended: None }, hour));
            }
        }
    }
    let ended = |(mut choice, seen): (UnitChoice, i32)| {
        if seen < last {
            choice.ended = Some(format!("Not seen after {}", widget_core::date::format_date_time(seen)));
        }
        choice
    };
    armies.into_values().map(ended).chain(divisions.into_values().map(ended)).collect()
}

pub fn bands(followed: &Followed) -> Vec<app_base::ui_types::Band> {
    use app_base::ui_types::{Band, BandKind};
    let fronts = followed.fronts.iter().map(|&(first, last)| Band { first, last, kind: BandKind::Front, said: format!("Front · {} to {}", date(first), date(last)) });
    let held = followed.held.iter().map(|stretch| Band { first: stretch.first, last: stretch.last, kind: BandKind::Held, said: stretch.reason.clone() });
    fronts.chain(held).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use replay_data::rows::{ProvinceRow, TableRows};
    use replay_frame::frame::TableView;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn recording(name: &str) -> Vec<u8> {
        let path = std::env::temp_dir().join(format!("battleplan-follow-{name}-{}.battleplan", std::process::id()));
        dashboard_base::test_fixtures::fixture_loads_with(&path, b"follow", &[(0..3, 0)], &|hour, frame| {
            let TableView::Complete(TableRows::Countries(rows)) = &*frame.tables[TableId::Countries.index()] else { unreachable!() };
            let mut rows = rows.clone();
            for row in &mut rows {
                row.tag = match (hour, row.id) {
                    (0, 801) => b"ZZB",
                    (1, 701) => b"ZZC",
                    _ => b"ZZA",
                }.to_vec();
            }
            frame.tables[TableId::Countries.index()] = TableView::Complete(TableRows::Countries(rows)).into();
            let province = |id, controller| ProvinceRow { id, controller, ..Default::default() };
            let land = if hour == 0 { vec![province(1, 701), province(2, 801)] } else { vec![province(1, 801), province(2, 701)] };
            frame.tables[TableId::Provinces.index()] = TableView::Complete(TableRows::Provinces(land)).into();
        });
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        bytes
    }

    fn frames(file: Arc<dyn recording::ReadAt + Send + Sync>) -> (Frames, u64) {
        let reader = recording::Reader::open(file, recording::Limits::default()).unwrap();
        let branch = reader.branches().branches[0].id;
        (Frames::new(&reader, recording::Choices::default()), branch)
    }

    #[test]
    fn cancelling_a_map_read_stops_follow_before_the_next_sample() {
        struct CancelOnRead {
            bytes: Vec<u8>,
            control: Control,
            armed: AtomicBool,
        }

        impl recording::ReadAt for CancelOnRead {
            fn len(&self) -> std::io::Result<u64> {
                Ok(self.bytes.len() as u64)
            }

            fn read_at(&self, at: u64, out: &mut [u8]) -> std::io::Result<()> {
                if self.armed.swap(false, Ordering::AcqRel) {
                    self.control.cancel();
                }
                self.bytes.read_at(at, out)
            }
        }

        let file = Arc::new(CancelOnRead { bytes: recording("cancel"), control: Control::default(), armed: AtomicBool::new(false) });
        let (frames, branch) = frames(file.clone());
        let camera = CameraSpec { country_slot: Some(7), follow: FollowTarget::Territory, ..CameraSpec::default() };
        file.armed.store(true, Ordering::Release);
        let result = followed(&frames, branch, &[0, 1, 2], &camera, &Provinces::default(), &file.control);
        assert!(file.control.cancelled());
        assert_eq!(frames.asks(), 1, "cancelling the first read must stop the range scan");
        assert_eq!(frames.generation().load(), u64::MAX, "cancel the in-flight read as well");
        assert!(matches!(result, Err(Stopped::Cancelled)));

        let request = Control::default();
        request.stop.store(true, Ordering::Release);
        let result = followed(&frames, branch, &[0, 1, 2], &camera, &Provinces::default(), &request);
        assert!(matches!(result, Err(Stopped::Cancelled)));
        assert_eq!(frames.asks(), 1, "a stopped request must not start another read");
    }

    #[test]
    fn follow_keeps_the_selected_slot_through_a_rename_and_refuses_an_ambiguous_start() {
        let (frames, branch) = frames(Arc::new(recording("holder")));
        let a = Bounds::point([1.0, 0.0]);
        let b = Bounds::point([2.0, 0.0]);
        let provinces = Provinces { bounds: BTreeMap::from([(1, a), (2, b)]), ..Provinces::default() };
        let camera = CameraSpec { country: Some("ZZA".to_owned()), follow: FollowTarget::Territory, ..CameraSpec::default() };
        let control = Control::default();
        let shown = followed(&frames, branch, &[0, 1, 2], &camera, &provinces, &control).unwrap_or_else(|stop| panic!("{}", stop.why()));
        assert_eq!(shown.targets, [a, b, b], "the original country moved to province 2 and changed its tag");
        let why = followed(&frames, branch, &[2], &camera, &provinces, &control).unwrap_err().why();
        assert!(why.contains("ZZA") && why.contains("more than one"), "{why}");
        let chosen = CameraSpec { country_slot: Some(8), ..camera };
        let exact = followed(&frames, branch, &[2], &chosen, &provinces, &control).unwrap_or_else(|stop| panic!("{}", stop.why()));
        assert_eq!(exact.targets, [a], "a desktop selection already identifies one of the two countries");
    }
}
