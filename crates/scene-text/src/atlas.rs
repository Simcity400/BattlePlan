use crate::{GlyphBitmap, InkedGlyph, TextSystem};
use std::sync::Arc;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct AtlasEntry {
    pub page: u16,
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    pub left: i16,
    pub top: i16,
    pub missing: bool,
}

impl AtlasEntry {
    fn missing(b: crate::MissingBox) -> Self {
        AtlasEntry { w: b.width, h: b.height, left: b.left, top: b.top, missing: true, ..AtlasEntry::default() }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AtlasUpload {
    pub page: u16,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct AtlasStats {
    pub pages: usize,
    pub max_pages: usize,
    pub page_bytes: usize,
    pub resident: usize,
    pub referenced: usize,
    pub evictions: u64,
    pub refused: u64,
}

struct Page {
    class: u32,
    free: Vec<u32>,
    owners: Vec<Option<InkedGlyph>>,
}

struct Slot {
    entry: AtlasEntry,
    cell: Option<(u16, u32)>,
    refs: u32,
    last: u64,
    placed: bool,
}

pub struct GlyphAtlas {
    page_size: u32,
    max_pages: usize,
    pages: Vec<Page>,
    slots: HashMap<InkedGlyph, Slot>,
    tick: u64,
    uploads: Vec<AtlasUpload>,
    table: Vec<(InkedGlyph, AtlasEntry)>,
    evictions: u64,
    refused: u64,
    waiting: Vec<InkedGlyph>,
    room: bool,
    text: Arc<TextSystem>,
}

const MIN_CLASS: u32 = 8;

impl GlyphAtlas {
    pub fn new(page_size: u32, budget_bytes: usize, text: Arc<TextSystem>) -> Self {
        let page_bytes = (page_size * page_size) as usize;
        GlyphAtlas {
            page_size,
            max_pages: (budget_bytes / page_bytes).max(1),
            pages: Vec::new(),
            slots: HashMap::new(),
            tick: 0,
            uploads: Vec::new(),
            table: Vec::new(),
            evictions: 0,
            refused: 0,
            waiting: Vec::new(),
            room: false,
            text,
        }
    }

    pub fn page_size(&self) -> u32 {
        self.page_size
    }

    pub fn max_pages(&self) -> usize {
        self.max_pages
    }

    pub fn stats(&self) -> AtlasStats {
        AtlasStats {
            pages: self.pages.len(),
            max_pages: self.max_pages,
            page_bytes: (self.page_size * self.page_size) as usize,
            resident: self.slots.values().filter(|s| s.placed).count(),
            referenced: self.slots.values().filter(|s| s.placed && s.refs > 0).count(),
            evictions: self.evictions,
            refused: self.refused,
        }
    }

    pub fn acquire(&mut self, id: InkedGlyph) -> AtlasEntry {
        if !self.text.glyphs().contains(id.id) {
            return AtlasEntry::default();
        }
        self.acquire_known(id, None)
    }

    pub fn prerender(&self, ids: &[InkedGlyph]) -> HashMap<InkedGlyph, GlyphBitmap> {
        if ids.is_empty() {
            return HashMap::new();
        }
        let mut missing: Vec<InkedGlyph> = Vec::new();
        let mut seen: std::collections::HashSet<InkedGlyph> = std::collections::HashSet::new();
        {
            let glyphs = self.text.glyphs();
            for &id in ids {
                if !glyphs.contains(id.id) {
                    continue;
                }
                if let Some(s) = self.slots.get(&id)
                    && s.placed
                {
                    continue;
                }
                if seen.insert(id) {
                    missing.push(id);
                }
            }
        }
        if missing.is_empty() {
            HashMap::new()
        } else if missing.len() >= 12 {
            let max_threads = std::thread::available_parallelism()
                .map_or(1, std::num::NonZero::get)
                .min(8)
                .min(missing.len() / 6)
                .max(1);
            if max_threads <= 1 {
                self.text.raster_batch(&missing).into_iter().collect()
            } else {
                let chunk_len = missing.len().div_ceil(max_threads);
                let text = &self.text;
                let parts: Vec<Vec<(InkedGlyph, GlyphBitmap)>> = std::thread::scope(|s| {
                    let handles: Vec<_> = missing
                        .chunks(chunk_len)
                        .map(|chunk| s.spawn(move || text.raster_batch(chunk)))
                        .collect();
                    handles.into_iter().map(|h| h.join().expect("glyph raster worker")).collect()
                });
                let mut map = HashMap::with_capacity(missing.len());
                for part in parts {
                    map.extend(part);
                }
                map
            }
        } else {
            self.text.raster_batch(&missing).into_iter().collect()
        }
    }

    pub fn acquire_batch_with(
        &mut self,
        ids: &[InkedGlyph],
        prerendered: &HashMap<InkedGlyph, GlyphBitmap>,
    ) {
        if ids.is_empty() {
            return;
        }
        let valid_ids: Vec<InkedGlyph> = {
            let glyphs = self.text.glyphs();
            ids.iter().copied().filter(|id| glyphs.contains(id.id)).collect()
        };
        for id in valid_ids {
            self.acquire_known(id, prerendered.get(&id));
        }
    }

    pub fn acquire_batch(&mut self, ids: &[InkedGlyph]) {
        if ids.is_empty() {
            return;
        }
        let rasters = self.prerender(ids);
        self.acquire_batch_with(ids, &rasters);
    }

    fn acquire_known(&mut self, id: InkedGlyph, prerendered: Option<&GlyphBitmap>) -> AtlasEntry {
        self.tick += 1;
        if let Some(s) = self.slots.get_mut(&id) {
            s.refs += 1;
            s.last = self.tick;
            if s.placed {
                return s.entry;
            }
        }
        let owned;
        let bitmap = match prerendered {
            Some(b) => b,
            None => {
                owned = self.text.raster(id.id, id.ink);
                &owned
            }
        };
        let (entry, cell) = self.place(bitmap);
        let placed = cell.is_some() || bitmap.width == 0 || bitmap.height == 0;
        if let Some((page, c)) = cell {
            self.pages[usize::from(page)].owners[c as usize] = Some(id);
        }
        let refs = self.slots.get(&id).map_or(1, |s| s.refs);
        if placed {
            self.table.push((id, entry));
        } else {
            self.refused += 1;
            if let Some(b) = self.text.missing_box(id.id) {
                self.table.push((id, AtlasEntry::missing(b)));
            }
            if refs == 1 {
                self.waiting.push(id);
            }
        }
        self.slots.insert(id, Slot { entry, cell, refs, last: self.tick, placed });
        entry
    }

    pub fn release(&mut self, id: InkedGlyph) {
        if let Some(s) = self.slots.get_mut(&id) {
            s.refs = s.refs.saturating_sub(1);
            self.tick += 1;
            s.last = self.tick;
            if s.refs > 0 {
                return;
            }
            if s.placed {
                self.room = true;
            } else {
                self.slots.remove(&id);
                self.waiting.retain(|w| *w != id);
            }
        }
    }

    pub fn retry(&mut self) {
        if !std::mem::take(&mut self.room) || self.waiting.is_empty() {
            return;
        }
        let waiting = std::mem::take(&mut self.waiting);
        for id in waiting {
            if !self.slots.get(&id).is_some_and(|s| s.refs > 0 && !s.placed) {
                continue;
            }
            let bitmap = self.text.raster(id.id, id.ink);
            let (entry, cell) = self.place(&bitmap);
            let Some((page, c)) = cell else {
                self.waiting.push(id);
                continue;
            };
            self.pages[usize::from(page)].owners[c as usize] = Some(id);
            self.table.push((id, entry));
            if let Some(s) = self.slots.get_mut(&id) {
                *s = Slot { entry, cell, placed: true, ..*s };
            }
        }
    }

    pub fn take_uploads(&mut self) -> Vec<AtlasUpload> {
        std::mem::take(&mut self.uploads)
    }

    pub fn take_table(&mut self) -> Vec<(InkedGlyph, AtlasEntry)> {
        std::mem::take(&mut self.table)
    }

    fn place(&mut self, b: &GlyphBitmap) -> (AtlasEntry, Option<(u16, u32)>) {
        let mut entry = AtlasEntry { left: b.left as i16, top: b.top as i16, ..AtlasEntry::default() };
        if b.width == 0 || b.height == 0 {
            return (entry, None);
        }
        let class = b.width.max(b.height).next_power_of_two().max(MIN_CLASS);
        if class > self.page_size {
            return (entry, None);
        }
        let Some((page, cell)) = self.cell(class) else { return (entry, None) };
        let per_row = self.page_size / class;
        let (x, y) = ((cell % per_row) * class, (cell / per_row) * class);
        entry.page = page;
        entry.x = x as u16;
        entry.y = y as u16;
        entry.w = b.width as u16;
        entry.h = b.height as u16;
        self.uploads.push(AtlasUpload { page, x, y, w: b.width, h: b.height, data: b.data.clone() });
        (entry, Some((page, cell)))
    }

    fn cell(&mut self, class: u32) -> Option<(u16, u32)> {
        if let Some((i, p)) = self.pages.iter_mut().enumerate().find(|(_, p)| p.class == class && !p.free.is_empty()) {
            return Some((i as u16, p.free.pop().expect("free cell")));
        }
        if self.pages.len() < self.max_pages {
            self.pages.push(self.new_page(class));
            let i = self.pages.len() - 1;
            return Some((i as u16, self.pages[i].free.pop().expect("free cell")));
        }
        let victim = self
            .slots
            .iter()
            .filter(|(_, s)| s.refs == 0 && s.cell.is_some_and(|(p, _)| self.pages[usize::from(p)].class == class))
            .min_by_key(|(_, s)| s.last)
            .map(|(id, _)| *id);
        if let Some(id) = victim {
            let s = self.slots.remove(&id).expect("victim");
            self.evict(id);
            let (p, c) = s.cell.expect("victim cell");
            self.pages[usize::from(p)].owners[c as usize] = None;
            return Some((p, c));
        }
        let page = self.pages.iter().position(|p| {
            p.owners.iter().flatten().all(|id| self.slots.get(id).is_none_or(|s| s.refs == 0))
        })?;
        let owners: Vec<InkedGlyph> = self.pages[page].owners.iter().flatten().copied().collect();
        for id in owners {
            self.slots.remove(&id);
            self.evict(id);
        }
        self.pages[page] = self.new_page(class);
        Some((page as u16, self.pages[page].free.pop().expect("free cell")))
    }

    fn evict(&mut self, id: InkedGlyph) {
        self.evictions += 1;
        self.table.push((id, AtlasEntry::default()));
    }

    fn new_page(&self, class: u32) -> Page {
        let per_row = self.page_size / class;
        let cells = per_row * per_row;
        Page { class, free: (0..cells).rev().collect(), owners: vec![None; cells as usize] }
    }
}
