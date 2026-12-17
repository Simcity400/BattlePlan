
use super::{CameraDefines, gates};
use content_reader_regions::regions::StrategicRegion;
use std::collections::BTreeMap;
use viewer_gpu::province_schedule::Schedule;

#[derive(Clone, Debug, Default)]
pub struct RegionProvinces(BTreeMap<u32, Box<[u32]>>);

impl RegionProvinces {
    pub fn new(regions: &BTreeMap<u32, StrategicRegion>, defined: impl Fn(u32) -> bool) -> Self {
        Self(
            regions
                .iter()
                .map(|(&id, region)| {
                    let provinces = region.provinces.iter().copied().filter(|&province| defined(province));
                    (id, provinces.collect())
                })
                .collect(),
        )
    }

    pub(super) fn contains(&self, region: u32) -> bool {
        self.0.contains_key(&region)
    }

    pub(super) fn listed(&self, region: u32, schedule: &Schedule) -> bool {
        self.0
            .get(&region)
            .is_some_and(|provinces| provinces.iter().any(|&province| schedule.listed(province)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Member {
    pub(super) active: bool,
    pub(super) alpha: f32,
}

impl Member {
    const CREATED: Self = Self {
        active: true,
        alpha: 1.0,
    };
    const ABSENT: Self = Self {
        active: false,
        alpha: 0.0,
    };

    fn set(&mut self, fade: f32) {
        if fade > 0.0 {
            *self = Self {
                active: true,
                alpha: fade,
            };
        } else {
            self.active = false;
        }
    }
}

fn run(members: &mut [Member; 2], height: f32, defines: &CameraDefines) {
    let (fade, far, _) = gates(height, defines);
    members[1].set(fade);
    if far {
        members[0].set(fade);
    }
}

pub(super) fn created(height: f32, defines: &CameraDefines) -> [Member; 2] {
    let mut members = [Member::CREATED; 2];
    run(&mut members, height, defines);
    members
}

#[derive(Default)]
pub(super) struct Fades(BTreeMap<u32, [Member; 2]>, Born);

type Born = BTreeMap<u32, Option<f32>>;

impl Fades {
    pub(super) fn members(&self, region: u32) -> [Member; 2] {
        self.0.get(&region).copied().unwrap_or([Member::ABSENT; 2])
    }

    pub(super) fn stamp(&mut self, time: f32) {
        for born in self.1.values_mut() {
            if born.is_none_or(|at| at > time) {
                *born = Some(time);
            }
        }
    }

    pub(super) fn born(&self, region: u32) -> Option<f32> {
        self.1.get(&region).copied().flatten()
    }

    pub(super) fn produce(
        &mut self,
        regions: impl IntoIterator<Item = u32>,
        height: f32,
        defines: &CameraDefines,
        listed: impl Fn(u32) -> bool,
    ) {
        for region in regions.into_iter().filter(|&region| listed(region)) {
            self.1.entry(region).or_insert(None);
            run(
                self.0.entry(region).or_insert([Member::CREATED; 2]),
                height,
                defines,
            );
        }
    }

    pub(super) fn remove(&mut self, region: u32) {
        self.0.remove(&region);
        self.1.remove(&region);
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
        self.1.clear();
    }
}
