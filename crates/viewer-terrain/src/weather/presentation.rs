
use map_display_data::{Refresh, SnowMud};
use map_display_data::Paged;
use std::{io, ops::Range, sync::Arc};
use viewer_runtime::presentation::Continuity;

#[derive(Default)]
pub struct Presentation {
    pub size: [u32; 2],
    texels: Vec<u8>,
    shown: Vec<bool>,
    rect: Vec<u8>,
    pub unknown: Vec<u8>,
    coverage: Option<super::HatchCoverage>,
    hatch_whole: bool,
    hatch_writes: Vec<Range<usize>>,
    refreshed: [Option<Paged<u8>>; 3],
    shown_unknown: Paged<u8>,
    faded_unknown: Option<Paged<u8>>,
    shared_pending: Option<Arc<SnowMud>>,
    target: Paged<u8>,
    mismatched: Vec<usize>,
    uploads: Vec<Range<usize>>,
    dirty: bool,
    refresh: Option<Refresh>,
    last_time: Option<f32>,
    last_refresh: f64,
    fade: f32,
}

const MERGE: usize = 32 * 1024;

static CHECKED_GRIDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn shared_page(now: &Paged<u8>, was: &Paged<u8>, page: usize) -> bool {
    let (pages, held) = (now.pages().len(), was.pages().len());
    (page >= pages && page >= held)
        || (page < pages
            && page < held
            && {
                let (a, b) = (now.page(page), was.page(page));
                a.len() == b.len() && std::ptr::eq(a.as_ptr(), b.as_ptr())
            })
}

fn same_page(now: &Option<Paged<u8>>, was: &Option<Paged<u8>>, page: usize) -> bool {
    match (now, was) {
        (None, None) => true,
        (Some(now), Some(was)) => shared_page(now, was, page),
        _ => false,
    }
}

fn mismatching(bytes: &[u8]) -> bool {
    bytes.chunks_exact(4).fold(0u32, |differs, cell| {
        let cell = u32::from_ne_bytes([cell[0], cell[1], cell[2], cell[3]]);
        differs | (cell ^ cell.swap_bytes())
    }) != 0
}

fn dirty_pages(mut pages: Vec<usize>, mismatched: &[usize]) -> io::Result<map_display_data::retained::Retained<Vec<usize>>> {
    pages
        .try_reserve(mismatched.len())
        .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
    pages.extend_from_slice(mismatched);
    pages.sort_unstable();
    pages.dedup();
    Ok(map_display_data::retained::Retained::new(pages))
}

fn reserve<T>(values: &mut Vec<T>, additional: usize) -> io::Result<()> {
    values
        .try_reserve(additional)
        .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))
}

impl Presentation {
    fn reserve(&mut self, snow: &SnowMud) -> io::Result<()> {
        let texels = snow.texels.len().saturating_sub(self.texels.len());
        reserve(&mut self.texels, texels)?;
        let shown = snow.texels.pages().len().saturating_sub(self.shown.len());
        reserve(&mut self.shown, shown)?;
        let unknown = (snow.texels.len() / 4).saturating_sub(self.unknown.len());
        reserve(&mut self.unknown, unknown)?;
        let pages = snow.texels.pages().len();
        let mismatched = pages.saturating_sub(self.mismatched.len());
        reserve(&mut self.mismatched, mismatched)?;
        let uploads = pages.max(1).saturating_sub(self.uploads.len());
        reserve(&mut self.uploads, uploads)
    }

    fn upload(&mut self, mut range: Range<usize>) {
        let start = self
            .uploads
            .partition_point(|old| old.end.saturating_add(MERGE) < range.start);
        let mut end = start;
        while end < self.uploads.len()
            && self.uploads[end].start <= range.end.saturating_add(MERGE)
        {
            range.start = range.start.min(self.uploads[end].start);
            range.end = range.end.max(self.uploads[end].end);
            end += 1;
        }
        if start == end {
            self.uploads.insert(start, range);
        } else {
            self.uploads[start] = range;
            self.uploads.drain(start + 1..end);
        }
    }

    pub fn planes_shown(&mut self) -> &[u8] {
        self.planes();
        &self.texels
    }

    pub fn owed_planes(&mut self) -> (&[Range<usize>], &[u8]) {
        self.planes_owed();
        (&self.uploads, &self.texels)
    }

    fn planes(&mut self) {
        for page in 0..self.shown.len() {
            self.plane_page(page);
        }
    }

    fn plane_page(&mut self, page: usize) -> Range<usize> {
        let start = page * map_display_data::PAGE_ITEMS;
        if std::mem::replace(&mut self.shown[page], true) {
            return start..(start + map_display_data::PAGE_ITEMS).min(self.texels.len());
        }
        let bytes = self.target.page(page);
        let end = start + bytes.len();
        self.texels[start..end].copy_from_slice(bytes);
        start..end
    }

    fn shown_page(&self, page: usize) -> &[u8] {
        let start = page * map_display_data::PAGE_ITEMS;
        if self.shown[page] {
            return &self.texels[start..(start + map_display_data::PAGE_ITEMS).min(self.texels.len())];
        }
        self.target.page(page)
    }

    fn planes_owed(&mut self) {
        let owed: Vec<Range<usize>> = self.uploads.clone();
        for range in owed {
            for page in range.start / map_display_data::PAGE_ITEMS..range.end.div_ceil(map_display_data::PAGE_ITEMS).min(self.shown.len()) {
                self.plane_page(page);
            }
        }
    }

    fn planes_are_the_target(&mut self) {
        self.shown.clear();
        self.shown.resize(self.target.pages().len(), false);
    }

    pub fn set_shared(&mut self, snow: &Arc<SnowMud>, continuity: Continuity) -> io::Result<bool> {
        let size = [snow.width, snow.height];
        let reset = continuity == Continuity::Reset || self.size != size || self.texels.is_empty();
        let changed = reset
            || self.refresh != snow.refresh
            || !(self
                .shared_pending
                .as_ref()
                .is_some_and(|had| Arc::ptr_eq(had, snow))
                || self
                    .shared_pending
                    .as_ref()
                    .is_some_and(|had| had.texels == snow.texels && had.unknown == snow.unknown));
        if !reset && !changed {
            return Ok(false);
        }
        self.reserve(snow)?;
        let dirty = if !reset && snow.refresh.is_none() {
            let rebuilt = (0..snow.texels.pages().len()).filter(|&page| !shared_page(&snow.texels, &self.target, page)).collect();
            Some(dirty_pages(rebuilt, &self.mismatched)?)
        } else {
            None
        };
        self.size = size;
        self.shared_pending = Some(Arc::clone(snow));
        self.refresh = snow.refresh;
        if reset || self.refresh.is_none() {
            if reset {
                self.texels.resize(snow.texels.len(), 0);
                self.uploads.clear();
                self.uploads.push(0..snow.texels.len());
            } else {
                for &page in dirty.as_ref().unwrap().iter() {
                    let start = page * map_display_data::PAGE_ITEMS;
                    self.upload(start..start + snow.texels.page(page).len());
                }
                if viewer_runtime::checks::INSTALL.due(&CHECKED_GRIDS) {
                    let owed = |page: usize| {
                        let start = page * map_display_data::PAGE_ITEMS;
                        self.uploads.iter().any(|range| range.start <= start && start < range.end)
                    };
                    if let Some(page) = (0..snow.texels.pages().len()).find(|&page| !owed(page) && self.shown_page(page) != snow.texels.page(page)) {
                        viewer_runtime::checks::INSTALL.found(
                            "snow grid",
                            format_args!("page {page} of {} shows planes unlike the grid and is not written", snow.texels.pages().len()),
                        );
                    }
                }
            }
            self.installed_at_once(&snow.texels);
            self.target = snow.texels.clone();
            self.planes_are_the_target();
            self.shown_unknown = snow.unknown.clone();
            self.faded_unknown = None;
            self.refresh_unknown();
            self.dirty = false;
            self.fade = 0.0;
            if reset {
                self.last_time = None;
                self.last_refresh = 0.0;
            }
            return Ok(true);
        }
        self.dirty = true;
        self.refresh_unknown();
        Ok(false)
    }

    pub fn takes_parts(&self, snow: &SnowMud, continuity: Continuity) -> bool {
        continuity == Continuity::Continue
            && self.size == [snow.width, snow.height]
            && !self.texels.is_empty()
            && self.refresh.is_none()
            && snow.refresh.is_none()
            && !self.dirty
    }

    pub fn begin_parts(&mut self, snow: &SnowMud, continuity: Continuity) -> io::Result<()> {
        if continuity == Continuity::Reset {
            self.reserve(snow)?;
            self.size = [snow.width, snow.height];
            self.texels.resize(snow.texels.len(), 0);
            self.dirty = false;
        }
        self.uploads.clear();
        Ok(())
    }

    pub fn take_rect(&mut self, snow: &SnowMud, rows: Range<u32>, columns: Range<u32>) -> io::Result<&[u8]> {
        let [width, height] = self.size;
        if rows.end > height || columns.end > width || snow.texels.len() != self.texels.len() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "snow rectangle outside the grid"));
        }
        let page = map_display_data::PAGE_ITEMS;
        self.rect.clear();
        for row in rows {
            let mut at = (row as usize * width as usize + columns.start as usize) * 4;
            let end = at + columns.len() * 4;
            while at < end {
                let bytes = &snow.texels.page(at / page)[at % page..];
                let take = bytes.len().min(end - at);
                self.rect.extend_from_slice(&bytes[..take]);
                at += take;
            }
        }
        Ok(&self.rect)
    }

    pub fn finish_parts(&mut self, snow: &Arc<SnowMud>, continuity: Continuity) {
        self.installed_at_once(&snow.texels);
        self.shared_pending = Some(Arc::clone(snow));
        self.refresh = snow.refresh;
        self.target = snow.texels.clone();
        self.planes_are_the_target();
        self.shown_unknown = snow.unknown.clone();
        self.faded_unknown = None;
        self.refresh_unknown();
        self.dirty = false;
        self.fade = 0.0;
        if continuity == Continuity::Reset {
            self.last_time = None;
            self.last_refresh = 0.0;
        }
    }

    fn refresh_unknown(&mut self) {
        let count = self.size[0] as usize * self.size[1] as usize;
        let masks = [
            self.shared_pending
                .as_ref()
                .map(|snow| snow.unknown.clone()),
            Some(self.shown_unknown.clone()),
            self.faded_unknown.clone(),
        ];
        if self.unknown.len() != count {
            self.unknown.clear();
            self.unknown.resize(count, 0);
            self.refreshed = Default::default();
            self.coverage = None;
            self.hatch_writes.clear();
        }
        let mut folded = [0u8; map_display_data::PAGE_ITEMS];
        for page in 0..count.div_ceil(map_display_data::PAGE_ITEMS) {
            if masks
                .iter()
                .zip(&self.refreshed)
                .all(|(now, was)| same_page(now, was, page))
            {
                continue;
            }
            let first = page * map_display_data::PAGE_ITEMS;
            let folded = &mut folded[..(count - first).min(map_display_data::PAGE_ITEMS)];
            folded.fill(0);
            for mask in masks.iter().flatten() {
                if page < mask.pages().len() {
                    for (flag, &byte) in folded.iter_mut().zip(mask.page(page)) {
                        *flag |= byte;
                    }
                }
            }
            if self.unknown[first..first + folded.len()] == *folded {
                continue;
            }
            for at in 0..folded.len() {
                let (held, now) = (self.unknown[first + at], folded[at]);
                if held == now {
                    continue;
                }
                if let Some(coverage) = self
                    .coverage
                    .as_mut()
                    .filter(|_| (held != 0) != (now != 0))
                {
                    coverage.patch((first + at) as u32, now != 0);
                }
                self.unknown[first + at] = now;
                self.owe_mask(first + at);
            }
        }
        self.refreshed = masks;
        self.settle_coverage();
    }

    fn owe_mask(&mut self, cell: usize) {
        match self.hatch_writes.last_mut() {
            Some(last) if cell + MERGE >= last.start && cell <= last.end.saturating_add(MERGE) => {
                last.start = last.start.min(cell);
                last.end = last.end.max(cell + 1);
            }
            _ => self.hatch_writes.push(cell..cell + 1),
        }
    }

    fn installed_at_once(&mut self, texels: &Paged<u8>) {
        self.mismatched.clear();
        if viewer_runtime::checks::INSTALL.due(&CHECKED_GRIDS) {
            if let Some(page) = (0..texels.pages().len()).find(|&page| mismatching(texels.page(page))) {
                viewer_runtime::checks::INSTALL.found(
                    "snow grid",
                    format_args!("page {page} of {} shows planes unlike its bytes, so an install at once owes it", texels.pages().len()),
                );
            }
        }
    }

    fn settle_coverage(&mut self) {
        if self
            .coverage
            .as_ref()
            .is_some_and(|coverage| coverage.counts(self.size))
        {
            return;
        }
        self.coverage = Some(super::HatchCoverage::new(&self.unknown, self.size));
        self.hatch_writes.clear();
        self.hatch_whole = true;
    }

    pub fn coverage(&self) -> Option<&super::HatchCoverage> {
        self.coverage.as_ref()
    }

    pub fn hatch_whole(&self) -> bool {
        self.hatch_whole
    }

    pub fn hatch_writes(&self) -> &[Range<usize>] {
        &self.hatch_writes
    }

    pub fn clear_hatch(&mut self) {
        self.hatch_whole = false;
        self.hatch_writes.clear();
    }

    pub fn advance(&mut self, now: f32, render_delta: f32) -> io::Result<bool> {
        let dt = if self.last_time.is_some() {
            render_delta
        } else {
            0.0
        };
        let last_refresh = if self.last_time.is_none() {
            f64::from(now)
        } else {
            self.last_refresh
        };
        let refreshed = self.dirty
            && self.refresh.is_some_and(|refresh| {
                f64::from(refresh.interval as f32 / 100_000.0) <= f64::from(now) - last_refresh
            });
        let dirty = if refreshed {
            let pending = &self.shared_pending.as_ref().expect("pending snow").texels;
            Some(dirty_pages(pending.changed_pages(&self.target), &self.mismatched)?)
        } else {
            None
        };
        self.last_refresh = last_refresh;
        self.last_time = Some(now);
        if refreshed {
            self.last_refresh = f64::from(now);
            let pending = self
                .shared_pending
                .as_ref()
                .expect("pending snow")
                .texels
                .clone();
            self.mismatched.clear();
            for &page in dirty.as_ref().unwrap().iter() {
                let Range { start, end } = self.plane_page(page);
                let target = pending.page(page);
                let mut mismatch = false;
                let mut changed = false;
                for (cell, target) in self.texels[start..end]
                    .chunks_exact_mut(4)
                    .zip(target.chunks_exact(4))
                {
                    let next = [cell[3], target[1], cell[1], target[3]];
                    mismatch |= next[0] != next[3] || next[2] != next[1] || next[..] != *target;
                    changed |= *cell != next;
                    cell.copy_from_slice(&next);
                }
                if changed {
                    self.upload(start..end);
                }
                if mismatch {
                    self.mismatched.push(page);
                }
            }
            self.target = pending;
            let shown = self
                .shared_pending
                .as_ref()
                .expect("pending snow")
                .unknown
                .clone();
            self.faded_unknown = Some(std::mem::replace(&mut self.shown_unknown, shown));
            self.dirty = false;
            self.fade = 0.0;
        }
        self.fade = (self.fade + dt).clamp(0.0, 1.0);
        let faded = self.fade >= 1.0 && self.faded_unknown.take().is_some();
        if refreshed || faded {
            self.refresh_unknown();
        }
        Ok(refreshed)
    }

    pub fn uploads(&self) -> &[Range<usize>] {
        &self.uploads
    }
    pub fn clear_uploads(&mut self) {
        self.uploads.clear();
    }

    pub fn changing(&self) -> bool {
        self.dirty && self.refresh.is_some() || self.fade < 1.0 && self.faded_unknown.is_some()
    }

    pub fn fade(&self) -> f32 {
        self.fade
    }
}
