
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

use super::{camera::Camera, province_admission::Admission};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Update {
    InView,
    OffScreen,
}

const EMPTY: u32 = u32::MAX;

#[derive(Clone, Copy, Debug)]
struct WordSlot {
    key: u32,
    pos: u32,
    bits: u64,
}

impl WordSlot {
    const EMPTY: Self = Self {
        key: EMPTY,
        pos: 0,
        bits: 0,
    };
}

fn word_hash(key: u32) -> usize {
    let mut x = key;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x as usize
}

#[derive(Clone, Debug, Default)]
pub struct ProvinceSet {
    slots: Vec<WordSlot>,
    occupied: Vec<u32>,
}

impl PartialEq for ProvinceSet {
    fn eq(&self, other: &Self) -> bool {
        self.occupied.len() == other.occupied.len()
            && self.occupied.iter().all(|&slot| {
                let entry = self.slots[slot as usize];
                other.word_bits(entry.key) == entry.bits
            })
    }
}

impl Eq for ProvinceSet {}

impl ProvinceSet {
    fn find_slot(&self, key: u32) -> Option<usize> {
        if self.occupied.is_empty() {
            return None;
        }
        let mask = self.slots.len() - 1;
        let mut slot = word_hash(key) & mask;
        loop {
            let entry = self.slots[slot];
            if entry.key == key {
                return Some(slot);
            }
            if entry.key == EMPTY {
                return None;
            }
            slot = (slot + 1) & mask;
        }
    }

    fn word_bits(&self, key: u32) -> u64 {
        self.find_slot(key)
            .map_or(0, |slot| self.slots[slot].bits)
    }

    fn grow(&mut self) {
        let next_len = (self.slots.len() * 2).max(8);
        let mask = next_len - 1;
        let mut next = vec![WordSlot::EMPTY; next_len];
        for (pos, old_slot) in self.occupied.iter_mut().enumerate() {
            let mut entry = self.slots[*old_slot as usize];
            let mut slot = word_hash(entry.key) & mask;
            while next[slot].key != EMPTY {
                slot = (slot + 1) & mask;
            }
            entry.pos = pos as u32;
            next[slot] = entry;
            *old_slot = slot as u32;
        }
        self.slots = next;
    }

    pub fn insert(&mut self, id: u32) -> bool {
        let key = id >> 6;
        let bit = 1u64 << (id & 63);
        if self.slots.is_empty() {
            self.grow();
        }
        let mask = self.slots.len() - 1;
        let mut slot = word_hash(key) & mask;
        loop {
            let entry = &mut self.slots[slot];
            if entry.key == key {
                let fresh = entry.bits & bit == 0;
                entry.bits |= bit;
                return fresh;
            }
            if entry.key == EMPTY {
                break;
            }
            slot = (slot + 1) & mask;
        }
        if (self.occupied.len() + 1) * 2 > self.slots.len() {
            self.grow();
            let mask = self.slots.len() - 1;
            slot = word_hash(key) & mask;
            while self.slots[slot].key != EMPTY {
                slot = (slot + 1) & mask;
            }
        }
        let pos = self.occupied.len() as u32;
        self.slots[slot] = WordSlot {
            key,
            pos,
            bits: bit,
        };
        self.occupied.push(slot as u32);
        true
    }

    fn remove_word_bits(&mut self, key: u32, clear_bits: u64) {
        let Some(slot) = self.find_slot(key) else {
            return;
        };
        self.slots[slot].bits &= !clear_bits;
        if self.slots[slot].bits != 0 {
            return;
        }
        let pos = self.slots[slot].pos as usize;
        self.occupied.swap_remove(pos);
        if pos < self.occupied.len() {
            let moved_slot = self.occupied[pos] as usize;
            self.slots[moved_slot].pos = pos as u32;
        }
        let mask = self.slots.len() - 1;
        let mut hole = slot;
        let mut next = (hole + 1) & mask;
        while self.slots[next].key != EMPTY {
            let ideal = word_hash(self.slots[next].key) & mask;
            if (hole.wrapping_sub(ideal) & mask) < (next.wrapping_sub(ideal) & mask) {
                let moved = self.slots[next];
                self.slots[hole] = moved;
                self.occupied[moved.pos as usize] = hole as u32;
                hole = next;
            }
            next = (next + 1) & mask;
        }
        self.slots[hole] = WordSlot::EMPTY;
    }

    pub fn remove(&mut self, id: u32) {
        self.remove_word_bits(id >> 6, 1u64 << (id & 63));
    }

    pub fn remove_all(&mut self, other: &Self) {
        if self.occupied.is_empty() {
            return;
        }
        for &slot in &other.occupied {
            let entry = other.slots[slot as usize];
            self.remove_word_bits(entry.key, entry.bits);
        }
    }

    pub fn contains(&self, id: u32) -> bool {
        let bit = 1u64 << (id & 63);
        self.word_bits(id >> 6) & bit != 0
    }

    pub fn is_empty(&self) -> bool {
        self.occupied.is_empty()
    }

    pub fn len(&self) -> usize {
        self.occupied
            .iter()
            .map(|&slot| self.slots[slot as usize].bits.count_ones() as usize)
            .sum()
    }

    pub fn clear(&mut self) {
        if self.occupied.is_empty() {
            return;
        }
        if self.occupied.len() * 4 >= self.slots.len() {
            self.slots.fill(WordSlot::EMPTY);
        } else {
            for &slot in &self.occupied {
                self.slots[slot as usize] = WordSlot::EMPTY;
            }
        }
        self.occupied.clear();
    }

    pub fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.occupied.iter().flat_map(|&slot| {
            let entry = self.slots[slot as usize];
            let base = entry.key << 6;
            let mut bits = entry.bits;
            std::iter::from_fn(move || {
                (bits != 0).then(|| {
                    let bit = bits.trailing_zeros();
                    bits &= bits - 1;
                    base | bit
                })
            })
        })
    }

}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Schedule {
    phase: u32,
    clean: ProvinceSet,
    in_view: ProvinceSet,
    in_view_version: u64,
    in_view_matches_admitted: bool,
    in_view_matches_present: bool,
    off_screen: ProvinceSet,
    pending: bool,
    presented: Option<f32>,
    candidates: Vec<(u32, [f32; 4])>,
    admitted_against: super::camera::Hold,
    candidates_for: Option<(Camera, [u32; 2], u64, super::camera::Slack)>,
    admitted: ProvinceSet,
    non_admitted: Vec<u32>,
    non_admitted_buckets: Vec<Vec<u32>>,
    admitted_for: Option<(Camera, [u32; 2], u64)>,
    present_admitted: ProvinceSet,
    present_non_admitted: Vec<u32>,
    present_buckets: Vec<Vec<u32>>,
    present_for: Option<(Camera, [u32; 2], u64)>,
    selected: BTreeSet<u32>,
    forced: BTreeMap<u32, u8>,
}

pub type Shared = Arc<Mutex<Schedule>>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProvinceFrame {
    in_view: ProvinceSet,
    off_screen: ProvinceSet,
}

impl ProvinceFrame {
    pub fn updates_iter(&self) -> impl Iterator<Item = (u32, Update)> + '_ {
        self.in_view
            .iter()
            .map(|id| (id, Update::InView))
            .chain(self.off_screen.iter().map(|id| (id, Update::OffScreen)))
    }


    pub fn update(&self, province: u32) -> Option<Update> {
        if self.in_view.contains(province) {
            Some(Update::InView)
        } else if self.off_screen.contains(province) {
            Some(Update::OffScreen)
        } else {
            None
        }
    }
}

#[derive(Debug)]
pub struct FrameRestore {
    spent: Vec<(u32, u8)>,
}

impl Schedule {


    pub fn set_selected(&mut self, selected: BTreeSet<u32>) {
        let previous = std::mem::replace(&mut self.selected, selected);
        if self.pending {
            for &id in self.selected.difference(&previous) {
                self.forced.insert(id, 2);
                if self.listed(id) {
                    self.off_screen.remove(id);
                    if self.in_view.insert(id) {
                        self.in_view_version = self.in_view_version.wrapping_add(1);
                        self.in_view_matches_admitted = false;
                        self.in_view_matches_present = false;
                    }
                    self.clean.remove(id);
                }
            }
        }
    }
    pub fn advance_frame(
        &mut self,
        bounds: &BTreeMap<u32, [f32; 4]>,
        provinces: impl IntoIterator<Item = u32>,
        camera: Camera,
        viewport: [u32; 2],
        steady: bool,
    ) {
        if !self.pending() {
            self.advance_view(bounds, provinces, camera, viewport, steady);
        }
    }

    pub fn advance(
        &mut self,
        provinces: impl IntoIterator<Item = u32>,
        in_view: impl Fn(u32) -> bool,
        steady: bool,
    ) {
        self.advance_admitted(provinces.into_iter().map(|id| (id, in_view(id))), steady);
    }

    pub fn advance_frame_boxes(
        &mut self,
        provinces: &[(u32, Option<[f32; 4]>)],
        camera: Camera,
        viewport: [u32; 2],
        steady: bool,
        boxes: u64,
    ) {
        if self.pending {
            return;
        }
        let (against, slack) = self.admitted_against.at(camera, viewport);
        if self.candidates_for != Some((against, viewport, boxes, slack)) {
            let admission = Admission::held(against, viewport, slack);
            self.candidates.clear();
            for &(id, bounds) in provinces {
                if let Some(bounds) = bounds.filter(|&bounds| admission.admits(bounds)) {
                    self.candidates.push((id, bounds));
                }
            }
            self.candidates_for = Some((against, viewport, boxes, slack));
            self.admitted_for = None;
        }
        if self.admitted_for != Some((camera, viewport, boxes)) {
            let admission = Admission::new(camera, viewport);
            self.admitted.clear();
            for &(id, bounds) in &self.candidates {
                if admission.admits(bounds) {
                    self.admitted.insert(id);
                }
            }
            self.non_admitted.clear();
            self.clear_non_admitted_buckets();
            for &(id, _) in provinces {
                if !self.admitted.contains(id) {
                    self.non_admitted.push(id);
                    self.non_admitted_buckets[(id % 100) as usize].push(id);
                }
            }
            self.admitted_for = Some((camera, viewport, boxes));
            self.in_view_matches_admitted = false;
        }
        self.advance_cached(steady);
    }

    fn clear_non_admitted_buckets(&mut self) {
        if self.non_admitted_buckets.is_empty() {
            self.non_admitted_buckets.resize_with(100, Vec::new);
        } else {
            for bucket in &mut self.non_admitted_buckets {
                bucket.clear();
            }
        }
    }

    fn advance_cached(&mut self, steady: bool) {
        self.take_pending();
        self.phase = (self.phase + 1) % 100;
        if !self.in_view_matches_admitted {
            self.in_view.clone_from(&self.admitted);
            self.in_view_version = self.in_view_version.wrapping_add(1);
            self.in_view_matches_admitted = true;
            self.in_view_matches_present = false;
        }
        if !self.clean.is_empty() {
            if self.non_admitted.is_empty() {
                self.clean.clear();
            } else {
                self.clean.remove_all(&self.admitted);
            }
        }
        if !self.off_screen.is_empty() {
            self.off_screen.clear();
        }
        for &id in &self.selected {
            self.forced.insert(id, 2);
        }
        if steady {
            for i in 0..self.non_admitted.len() {
                let id = self.non_admitted[i];
                if self.dirty(id) {
                    if self.forced.contains_key(&id) {
                        self.in_view.insert(id);
                        self.in_view_matches_admitted = false;
                    } else {
                        self.off_screen.insert(id);
                        self.clean.insert(id);
                    }
                }
            }
        } else if !self.non_admitted.is_empty() {
            if !self.forced.is_empty() {
                let forced_ids: Vec<u32> = self.forced.keys().copied().collect();
                for id in forced_ids {
                    if !self.admitted.contains(id)
                        && self.dirty(id)
                        && self.non_admitted_buckets[(id % 100) as usize].contains(&id)
                    {
                        self.in_view.insert(id);
                        self.in_view_matches_admitted = false;
                    }
                }
            }
            let bucket_index = self.phase as usize;
            let len = self.non_admitted_buckets[bucket_index].len();
            for i in 0..len {
                let id = self.non_admitted_buckets[bucket_index][i];
                if self.dirty(id) && !self.forced.contains_key(&id) {
                    self.off_screen.insert(id);
                    self.clean.insert(id);
                }
            }
        }
        self.pending = true;
    }

    fn advance_admitted(&mut self, provinces: impl IntoIterator<Item = (u32, bool)>, steady: bool) {
        self.take_pending();
        self.phase = (self.phase + 1) % 100;
        self.in_view.clear();
        self.in_view_version = self.in_view_version.wrapping_add(1);
        self.in_view_matches_admitted = false;
        self.in_view_matches_present = false;
        self.off_screen.clear();
        for &id in &self.selected {
            self.forced.insert(id, 2);
        }
        for (id, admitted) in provinces {
            if admitted {
                self.in_view.insert(id);
                self.clean.remove(id);
            } else if self.dirty(id) {
                if self.forced.contains_key(&id) {
                    self.in_view.insert(id);
                } else if steady || id % 100 == self.phase {
                    self.off_screen.insert(id);
                    self.clean.insert(id);
                }
            }
        }
        self.pending = true;
    }

    pub(crate) fn advance_view(
        &mut self,
        bounds: &BTreeMap<u32, [f32; 4]>,
        provinces: impl IntoIterator<Item = u32>,
        camera: Camera,
        viewport: [u32; 2],
        steady: bool,
    ) {
        let admission = Admission::new(camera, viewport);
        self.advance(
            provinces,
            |id| admission.admits_province(bounds, id),
            steady,
        );
    }

    pub fn present(
        &mut self,
        bounds: &BTreeMap<u32, [f32; 4]>,
        camera: Camera,
        viewport: [u32; 2],
        time: f32,
    ) {
        if self.pending || self.presented == Some(time) {
            return;
        }
        let key = (std::ptr::from_ref(bounds) as usize as u64)
            ^ (bounds.len() as u64).rotate_left(32)
            ^ 0x9e37_79b9_7f4a_7c15;
        if self.present_for != Some((camera, viewport, key)) {
            let admission = Admission::new(camera, viewport);
            self.present_admitted.clear();
            self.present_non_admitted.clear();
            if self.present_buckets.is_empty() {
                self.present_buckets.resize_with(100, Vec::new);
            } else {
                for bucket in &mut self.present_buckets {
                    bucket.clear();
                }
            }
            for (&id, &bounds) in bounds {
                if admission.admits(bounds) {
                    self.present_admitted.insert(id);
                } else {
                    self.present_non_admitted.push(id);
                    self.present_buckets[(id % 100) as usize].push(id);
                }
            }
            self.present_for = Some((camera, viewport, key));
            self.in_view_matches_present = false;
        }
        self.take_pending();
        self.phase = (self.phase + 1) % 100;
        if !self.in_view_matches_present {
            self.in_view.clone_from(&self.present_admitted);
            self.in_view_version = self.in_view_version.wrapping_add(1);
            self.in_view_matches_present = true;
            self.in_view_matches_admitted = false;
        }
        if !self.clean.is_empty() {
            if self.present_non_admitted.is_empty() {
                self.clean.clear();
            } else {
                self.clean.remove_all(&self.present_admitted);
            }
        }
        if !self.off_screen.is_empty() {
            self.off_screen.clear();
        }
        for &id in &self.selected {
            self.forced.insert(id, 2);
        }
        if !self.present_non_admitted.is_empty() {
            if !self.forced.is_empty() {
                let forced_ids: Vec<u32> = self.forced.keys().copied().collect();
                for id in forced_ids {
                    if !self.present_admitted.contains(id)
                        && self.dirty(id)
                        && self.present_buckets[(id % 100) as usize].contains(&id)
                    {
                        self.in_view.insert(id);
                        self.in_view_matches_present = false;
                    }
                }
            }
            let bucket_index = self.phase as usize;
            let len = self.present_buckets[bucket_index].len();
            for i in 0..len {
                let id = self.present_buckets[bucket_index][i];
                if self.dirty(id) && !self.forced.contains_key(&id) {
                    self.off_screen.insert(id);
                    self.clean.insert(id);
                }
            }
        }
        self.pending = true;
        self.take_pending();
        self.presented = Some(time);
    }

    pub fn update(&self, province: u32) -> Option<Update> {
        if self.in_view.contains(province) {
            Some(Update::InView)
        } else if self.off_screen.contains(province) {
            Some(Update::OffScreen)
        } else {
            None
        }
    }

    pub fn updates(&self) -> impl Iterator<Item = (u32, Update)> + '_ {
        self.in_view
            .iter()
            .map(|id| (id, Update::InView))
            .chain(self.off_screen.iter().map(|id| (id, Update::OffScreen)))
    }

    pub fn listed(&self, province: u32) -> bool {
        self.update(province).is_some() || self.dirty(province)
    }

    pub fn pending(&self) -> bool {
        self.pending
    }

    pub fn take_pending(&mut self) -> bool {
        let pending = std::mem::take(&mut self.pending);
        if pending {
            self.forced.retain(|&id, remaining| {
                if self.in_view.contains(id) || self.off_screen.contains(id) {
                    *remaining -= 1;
                    *remaining != 0
                } else {
                    true
                }
            });
        }
        pending
    }

    pub fn in_view_set(&self) -> &ProvinceSet {
        &self.in_view
    }

    pub fn in_view_version(&self) -> u64 {
        self.in_view_version
    }

    pub fn all_dirty(&self) -> bool {
        self.clean.is_empty()
    }

    pub fn clean_set(&self) -> &ProvinceSet {
        &self.clean
    }

    pub fn present_matches_bounds(&self, bounds: &BTreeMap<u32, [f32; 4]>) -> bool {
        let key = (std::ptr::from_ref(bounds) as usize as u64)
            ^ (bounds.len() as u64).rotate_left(32)
            ^ 0x9e37_79b9_7f4a_7c15;
        if self.present_for.is_some_and(|(_, _, held)| held == key) {
            return true;
        }
        self.in_view_matches_admitted
            && self.admitted.len() + self.non_admitted.len() == bounds.len()
    }

    pub fn take_frame(&mut self) -> Option<(ProvinceFrame, FrameRestore)> {
        if !self.pending {
            return None;
        }
        let spent = self
            .forced
            .iter()
            .filter_map(|(&id, &count)| {
                (self.in_view.contains(id) || self.off_screen.contains(id)).then_some((id, count))
            })
            .collect();
        self.take_pending();
        Some((
            ProvinceFrame {
                in_view: self.in_view.clone(),
                off_screen: self.off_screen.clone(),
            },
            FrameRestore { spent },
        ))
    }

    pub fn untake_frame(&mut self, restore: FrameRestore) {
        self.pending = true;
        for (id, count) in restore.spent {
            self.forced.insert(id, count);
        }
    }

    pub fn cancel_pending(&mut self) {
        if !std::mem::take(&mut self.pending) {
            return;
        }
        self.clean.remove_all(&self.off_screen);
        self.in_view.clear();
        self.in_view_version = self.in_view_version.wrapping_add(1);
        self.in_view_matches_admitted = false;
        self.in_view_matches_present = false;
        self.off_screen.clear();
        self.presented = None;
    }

    pub fn dirty(&self, province: u32) -> bool {
        !self.clean.contains(province)
    }

    pub fn cleans(&self, province: u32) -> bool {
        self.dirty(province) && self.update(province) != Some(Update::InView)
    }

    pub fn reset(&mut self, provinces: Option<&BTreeSet<u32>>) {
        match provinces {
            None => self.clean.clear(),
            Some(provinces) if !self.clean.is_empty() => {
                for &id in provinces {
                    self.clean.remove(id);
                }
            }
            Some(_) => {}
        }
    }
}
