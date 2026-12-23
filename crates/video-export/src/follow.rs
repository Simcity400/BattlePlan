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

pub(crate) fn largest_land(provinces: &Provinces, controller: &BTreeMap<u32, u32>, country: u32) -> BTreeSet<u32> {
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
