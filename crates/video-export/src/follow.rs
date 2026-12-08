use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Land,
    Strait,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl Bounds {
    pub fn point(at: [f32; 2]) -> Self {
        Bounds { min: at, max: at }
    }

    pub fn union(self, other: Bounds) -> Self {
        Bounds { min: [self.min[0].min(other.min[0]), self.min[1].min(other.min[1])], max: [self.max[0].max(other.max[0]), self.max[1].max(other.max[1])] }
    }

    pub fn center(self) -> [f32; 2] {
        [(self.min[0] + self.max[0]) * 0.5, (self.min[1] + self.max[1]) * 0.5]
    }

    pub fn span(self) -> [f32; 2] {
        [self.max[0] - self.min[0], self.max[1] - self.min[1]]
    }

    pub fn of(points: impl IntoIterator<Item = Bounds>) -> Option<Self> {
        points.into_iter().reduce(Bounds::union)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Provinces {
    pub links: BTreeMap<u32, Vec<(u32, Link)>>,
    pub bounds: BTreeMap<u32, Bounds>,
}

impl Provinces {
    fn land(&self, province: u32) -> impl Iterator<Item = u32> + '_ {
        self.links.get(&province).into_iter().flatten().filter(|(_, link)| *link == Link::Land).map(|(other, _)| *other)
    }

    fn bounds_of(&self, provinces: impl IntoIterator<Item = u32>) -> Option<Bounds> {
        Bounds::of(provinces.into_iter().filter_map(|province| self.bounds.get(&province).copied()))
    }
}

pub fn largest_land(provinces: &Provinces, controller: &BTreeMap<u32, u32>, country: u32) -> BTreeSet<u32> {
    let held: BTreeSet<u32> = controller.iter().filter(|(_, owner)| **owner == country).map(|(province, _)| *province).collect();
    let mut seen = BTreeSet::new();
    let mut largest = BTreeSet::new();
    for &start in &held {
        if !seen.insert(start) {
            continue;
        }
        let mut piece = BTreeSet::from([start]);
        let mut open = vec![start];
        while let Some(at) = open.pop() {
            for next in provinces.land(at).filter(|next| held.contains(next)) {
                if seen.insert(next) {
                    piece.insert(next);
                    open.push(next);
                }
            }
        }
        if piece.len() > largest.len() {
            largest = piece;
        }
    }
    largest
}

pub fn territory(provinces: &Provinces, controller: &BTreeMap<u32, u32>, country: u32) -> Option<Bounds> {
    provinces.bounds_of(largest_land(provinces, controller, country))
}

pub fn front(provinces: &Provinces, controller: &BTreeMap<u32, u32>, country: u32, enemies: &BTreeSet<u32>) -> Option<Bounds> {
    let mut touching = BTreeSet::new();
    for province in controller.iter().filter(|(_, owner)| **owner == country).map(|(province, _)| *province) {
        for other in provinces.land(province) {
            if controller.get(&other).is_some_and(|enemy| enemies.contains(enemy)) {
                touching.insert(province);
                touching.insert(other);
            }
        }
    }
    provinces.bounds_of(touching)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Front,
    Territory,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    At(Bounds),
    Missing(String),
}

pub fn framed(target: Target, provinces: &Provinces, controller: &BTreeMap<u32, u32>, country: u32, enemies: &BTreeSet<u32>) -> Option<(Bounds, bool)> {
    let on_front = match target {
        Target::Front => front(provinces, controller, country, enemies),
        Target::Territory => None,
    };
    match on_front {
        Some(bounds) => Some((bounds, true)),
        None => territory(provinces, controller, country).map(|bounds| (bounds, false)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub first: i32,
    pub last: i32,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub targets: Vec<Bounds>,
    pub held: Vec<Stretch>,
}

pub fn hold(first_hour: i32, seen: &[Seen]) -> Option<Held> {
    let first_seen = seen.iter().find_map(|seen| match seen {
        Seen::At(bounds) => Some(*bounds),
        Seen::Missing(_) => None,
    })?;
    let mut targets = Vec::with_capacity(seen.len());
    let mut held: Vec<Stretch> = Vec::new();
    let mut last = first_seen;
    for (at, seen) in seen.iter().enumerate() {
        let hour = first_hour + at as i32;
        match seen {
            Seen::At(bounds) => last = *bounds,
            Seen::Missing(reason) => match held.last_mut() {
                Some(stretch) if stretch.last + 1 == hour && stretch.reason == *reason => stretch.last = hour,
                _ => held.push(Stretch { first: hour, last: hour, reason: reason.clone() }),
            },
        }
        targets.push(last);
    }
    Some(Held { targets, held })
}

pub fn spans(first_hour: i32, flags: &[bool]) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = Vec::new();
    for (at, &on) in flags.iter().enumerate() {
        let hour = first_hour + at as i32;
        match out.last_mut() {
            Some(span) if on && span.1 + 1 == hour => span.1 = hour,
            _ if on => out.push((hour, hour)),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f32, z: f32) -> Bounds {
        Bounds { min: [x, z], max: [x + 10.0, z + 10.0] }
    }

    fn map() -> Provinces {
        let mut provinces = Provinces::default();
        let mut link = |a: u32, b: u32, kind: Link| {
            provinces.links.entry(a).or_default().push((b, kind));
            provinces.links.entry(b).or_default().push((a, kind));
        };
        link(1, 2, Link::Land);
        link(2, 3, Link::Land);
        link(3, 4, Link::Land);
        link(4, 5, Link::Land);
        link(3, 6, Link::Strait);
        link(5, 7, Link::Land);
        provinces.bounds = BTreeMap::from([
            (1, square(0.0, 0.0)),
            (2, square(10.0, 0.0)),
            (3, square(20.0, 0.0)),
            (4, square(30.0, 0.0)),
            (5, square(40.0, 0.0)),
            (6, square(20.0, 40.0)),
            (7, square(50.0, 0.0)),
            (9, square(500.0, 500.0)),
        ]);
        provinces
    }

    const SPAIN: u32 = 365;
    const REPUBLIC: u32 = 366;
    const NEUTRAL: u32 = 400;

    #[test]
    fn territory_is_the_largest_connected_land_and_an_island_a_colony_or_a_strait_never_joins_it() {
        let controller = BTreeMap::from([(1, SPAIN), (2, SPAIN), (3, SPAIN), (6, SPAIN), (9, SPAIN), (4, REPUBLIC), (5, REPUBLIC)]);
        assert_eq!(largest_land(&map(), &controller, SPAIN), BTreeSet::from([1, 2, 3]), "6 is across a strait and 9 is a colony far away");
        assert_eq!(territory(&map(), &controller, SPAIN), Some(Bounds { min: [0.0, 0.0], max: [30.0, 10.0] }));
        assert_eq!(territory(&map(), &controller, NEUTRAL), None, "a country with no land has no territory");
    }

    #[test]
    fn the_front_is_the_enemy_held_neighbouring_pairs_and_no_front_frames_territory() {
        let controller = BTreeMap::from([(1, SPAIN), (2, SPAIN), (3, SPAIN), (4, REPUBLIC), (5, REPUBLIC), (6, REPUBLIC), (7, NEUTRAL)]);
        let enemies = BTreeSet::from([REPUBLIC]);
        assert_eq!(front(&map(), &controller, SPAIN, &enemies), Some(Bounds { min: [20.0, 0.0], max: [40.0, 10.0] }), "3 touches 4 by land; 6 is only across a strait");
        assert_eq!(framed(Target::Front, &map(), &controller, SPAIN, &enemies), Some((Bounds { min: [20.0, 0.0], max: [40.0, 10.0] }, true)));
        let at_peace = BTreeSet::new();
        assert_eq!(framed(Target::Front, &map(), &controller, SPAIN, &at_peace), Some((Bounds { min: [0.0, 0.0], max: [30.0, 10.0] }, false)), "outside any front, Front frames Territory");
        let neutral = BTreeSet::from([NEUTRAL]);
        assert_eq!(front(&map(), &controller, SPAIN, &neutral), None, "a country not touching the enemy has no front");
    }

    #[test]
    fn an_unreadable_hour_holds_the_last_framing_and_names_its_reason_over_its_stretch() {
        let (a, b) = (square(0.0, 0.0), square(100.0, 0.0));
        let unread = || Seen::Missing("Provinces not recorded".into());
        let held = hold(10, &[Seen::At(a), unread(), unread(), Seen::At(b), unread()]).unwrap();
        assert_eq!(held.targets, [a, a, a, b, b]);
        assert_eq!(held.held, [Stretch { first: 11, last: 12, reason: "Provinces not recorded".into() }, Stretch { first: 14, last: 14, reason: "Provinces not recorded".into() }]);
        assert_eq!(hold(0, &[unread(), unread()]), None, "nothing seen at all frames nothing");
    }

    fn division(first: i32, seen: &[Option<[f32; 2]>], reason: &str) -> Held {
        let seen: Vec<Seen> = seen.iter().map(|at| at.map_or_else(|| Seen::Missing(reason.to_owned()), |at| Seen::At(Bounds::point(at)))).collect();
        hold(first, &seen).unwrap()
    }

    #[test]
    fn a_destroyed_division_holds_its_last_framing_to_the_end_with_its_cause() {
        let held = division(0, &[Some([1.0, 1.0]), Some([2.0, 1.0]), None, None], "Destroyed · Guadalajara · 20 Mar 1937 · 16:00");
        assert_eq!(held.targets.last().copied(), Some(Bounds::point([2.0, 1.0])));
        assert_eq!(held.held, [Stretch { first: 2, last: 3, reason: "Destroyed · Guadalajara · 20 Mar 1937 · 16:00".into() }]);
    }

    #[test]
    fn a_division_not_yet_created_holds_the_first_framing_it_will_have_until_it_appears() {
        let held = division(100, &[None, None, Some([5.0, 5.0]), Some([6.0, 5.0])], "Created · 21 Sep 1936 · 16:00");
        assert_eq!(held.targets[..3], [Bounds::point([5.0, 5.0]); 3]);
        assert_eq!(held.held, [Stretch { first: 100, last: 101, reason: "Created · 21 Sep 1936 · 16:00".into() }]);
    }

    #[test]
    fn an_unrecorded_gap_holds_through_it_and_resumes_when_the_unit_is_seen_again() {
        let held = division(0, &[Some([1.0, 0.0]), None, None, Some([9.0, 0.0])], "Not recorded · 14 Apr 1939 · 01:00 to 04:00");
        assert_eq!(held.targets, [Bounds::point([1.0, 0.0]), Bounds::point([1.0, 0.0]), Bounds::point([1.0, 0.0]), Bounds::point([9.0, 0.0])]);
        assert_eq!(held.held.len(), 1, "hatched over the gap only");
    }

    #[test]
    fn an_army_is_framed_by_its_members_and_holds_when_it_has_none() {
        let members = |points: &[[f32; 2]]| Bounds::of(points.iter().map(|&point| Bounds::point(point)));
        let army = [members(&[[0.0, 0.0], [10.0, 4.0]]), members(&[[0.0, 0.0], [10.0, 4.0], [30.0, 8.0]]), members(&[])];
        let seen: Vec<Seen> = army.iter().map(|bounds| bounds.map_or_else(|| Seen::Missing("No divisions in Army 2 · 4 Jun 1937".into()), Seen::At)).collect();
        let held = hold(0, &seen).unwrap();
        assert_eq!(held.targets[1], Bounds { min: [0.0, 0.0], max: [30.0, 8.0] }, "a division joining widens the frame");
        assert_eq!(held.targets[2], held.targets[1], "an army with no divisions holds");
        assert_eq!(held.held[0].reason, "No divisions in Army 2 · 4 Jun 1937");
    }

    #[test]
    fn a_dissolved_army_and_a_unit_lost_across_a_load_hold_with_their_own_words() {
        for reason in ["Dissolved · 4 Jun 1937 · 06:00", "Not in this history after the load of 14 Apr 1939"] {
            let held = division(0, &[Some([3.0, 3.0]), None], reason);
            assert_eq!(held.targets, [Bounds::point([3.0, 3.0]); 2]);
            assert_eq!(held.held[0].reason, reason);
        }
    }

    #[test]
    fn a_front_band_spans_the_hours_with_a_front() {
        assert_eq!(spans(5, &[false, true, true, false, true]), [(6, 7), (9, 9)]);
    }
}
