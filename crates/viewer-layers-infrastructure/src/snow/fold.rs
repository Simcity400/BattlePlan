
use super::{Columns, Content};
use viewer_layer_core::{layers::Dirty, owned::{Delta, Table}, playhead_host::mirror::Cell};
use map_snow::{Refresh, SnowMud, Summary};
use replay_columnar::manifest::Status;
use replay_data::rows::{Field, NativeValue, Opaque, Recorded, WeatherDisplay};
use std::{collections::BTreeSet, io, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Province {
    display: [u8; 2],
    snow: Option<i64>,
}

impl Province {
    fn counts(self) -> [usize; 3] {
        [usize::from(self.snow.is_some_and(|snow| snow > 0)), usize::from(self.display[0] != 0), usize::from(self.display[1] != 0)]
    }
}

fn held(table: Option<&Table>) -> Option<&Table> {
    table.filter(|table| matches!(table.status(), Some(Status::Complete | Status::Truncated { .. })))
}

#[derive(Default)]
struct DirtyCells {
    bits: Vec<u64>,
    list: Vec<u32>,
}

impl DirtyCells {
    fn resize(&mut self, len: usize) {
        let words = len.div_ceil(64);
        if self.bits.len() < words {
            self.bits.resize(words, 0);
        }
    }

    #[inline]
    fn mark(&mut self, cell: u32) -> bool {
        let word = (cell as usize) >> 6;
        if word >= self.bits.len() {
            self.bits.resize(word + 1, 0);
        }
        let bit = 1u64 << (cell & 63);
        if self.bits[word] & bit != 0 {
            return false;
        }
        self.bits[word] |= bit;
        self.list.push(cell);
        true
    }

    #[inline]
    fn len(&self) -> usize {
        self.list.len()
    }

    #[inline]
    fn bits(&self) -> &[u64] {
        &self.bits
    }

    fn clear(&mut self) {
        if self.list.len() >= self.bits.len().saturating_mul(4) {
            self.bits.fill(0);
        } else {
            for &cell in &self.list {
                self.bits[(cell as usize) >> 6] &= !(1u64 << (cell & 63));
            }
        }
        self.list.clear();
    }

    fn take_list(&mut self) -> Vec<u32> {
        if self.list.len() >= self.bits.len().saturating_mul(4) {
            self.bits.fill(0);
        } else {
            for &cell in &self.list {
                self.bits[(cell as usize) >> 6] &= !(1u64 << (cell & 63));
            }
        }
        std::mem::take(&mut self.list)
    }

    fn bytes(&self) -> usize {
        self.bits.capacity() * 8 + self.list.capacity() * 4
    }
}

pub(super) struct SnowGpuState {
    pub(super) provinces_lut: Vec<u32>,
    pub(super) edges: Option<Vec<u32>>,
    pub(super) factors: map_snow::winter::SnowFactors,
    pub(super) refresh: Option<Refresh>,
    pub(super) summary: Summary,
}

pub(super) struct Fold {
    content: Arc<Content>,
    columns: Columns,
    provinces: Vec<Option<Province>>,
    beyond: BTreeSet<u32>,
    counts: [usize; 3],
    present: usize,
    complete: bool,
    usable: bool,
    texels: Vec<[u8; 4]>,
    unknown: Vec<u8>,
    factors: Vec<Option<f32>>,
    display: Option<(Refresh, Vec<u8>)>,
    boundary_error: bool,
    province_dirty: Dirty,
    cell_dirty: DirtyCells,
    all_cells_dirty: bool,
    volume_dirty: Dirty,
    edges_dirty: bool,
    frame: u64,
    marked: [u64; 3],
    built: Option<Arc<SnowMud>>,
    built_gpu: Option<Arc<SnowGpuState>>,
    changed_cells: Vec<u32>,
    changed_provinces: Vec<u32>,
    changed_volumes: Vec<u32>,
    changed_rest: bool,
    full_grid_changed: bool,
}

impl Fold {
    pub(super) fn new(content: Arc<Content>, columns: Columns) -> Self {
        Self {
            content,
            columns,
            provinces: Vec::new(),
            beyond: BTreeSet::new(),
            counts: [0; 3],
            present: 0,
            complete: false,
            usable: false,
            texels: Vec::new(),
            unknown: Vec::new(),
            factors: Vec::new(),
            display: None,
            boundary_error: false,
            province_dirty: Dirty::default(),
            cell_dirty: DirtyCells::default(),
            all_cells_dirty: false,
            volume_dirty: Dirty::default(),
            edges_dirty: false,
            frame: 0,
            marked: [0; 3],
            built: None,
            built_gpu: None,
            changed_cells: Vec::new(),
            changed_provinces: Vec::new(),
            changed_volumes: Vec::new(),
            changed_rest: true,
            full_grid_changed: false,
        }
    }

    pub(super) fn is_gpu_ready(&self) -> bool {
        self.complete && self.refused().is_none() && !self.provinces.is_empty()
    }

    pub(super) fn gpu_state(&mut self) -> Option<Arc<SnowGpuState>> {
        if !self.is_gpu_ready() {
            return None;
        }
        let unchanged = !self.changed_rest && self.changed_provinces.is_empty() && self.changed_volumes.is_empty();
        if let Some(built) = self.built_gpu.as_ref().filter(|_| unchanged) {
            return Some(Arc::clone(built));
        }
        let provinces_lut: Vec<u32> = self
            .provinces
            .iter()
            .map(|p| {
                let [snow, mud] = p.map_or([0; 2], |p| p.display);
                u32::from(snow) | (u32::from(mud) << 8)
            })
            .collect();
        let edge_cells = self.content.boundary.len();
        let edges = self.display.as_ref().map(|(_, raw)| {
            let mut out = Vec::with_capacity(edge_cells);
            for edge in 0..edge_cells {
                out.push(u32::from(raw[edge]) | (u32::from(raw[edge_cells + edge]) << 8));
            }
            out
        });
        let factors = map_snow::winter::SnowFactors::try_from_iter(self.factors.len(), self.factors.iter().copied()).ok()?;
        let built = Arc::new(SnowGpuState {
            provinces_lut,
            edges,
            factors,
            refresh: self.display.as_ref().map(|(refresh, _)| *refresh),
            summary: self.summary(),
        });
        self.built_gpu = Some(Arc::clone(&built));
        self.changed_provinces.clear();
        self.changed_volumes.clear();
        self.changed_rest = false;
        Some(built)
    }

    pub(super) fn refused(&self) -> Option<String> {
        if let Some(&id) = self.beyond.first() {
            return Some(format!("Snow/mud presentation: 1 refused weather province {id} beyond the map's largest province {}", self.content.cells.largest()));
        }
        let [width, height] = self.content.cells.dimensions();
        if width == 0 || height == 0 {
            return Some("Snow/mud presentation: 1 refused empty grid".into());
        }
        self.boundary_error.then(|| "Snow/mud presentation: 1 refused retained boundary size mismatch".into())
    }

    pub(super) fn marked(&self) -> [u64; 3] {
        self.marked
    }

    fn snow(&self, id: u32) -> Option<i64> {
        self.provinces[id as usize].and_then(|province| province.snow)
    }

    fn summary(&self) -> Summary {
        Summary {
            provinces: self.present + self.beyond.len(),
            complete: self.complete,
            with_snow: self.counts[0],
            shown_snow: self.counts[1],
            shown_mud: self.counts[2],
            missing_edges: if self.display.is_some() { 0 } else { self.content.boundary.len() },
        }
    }

    pub(super) fn grid(&mut self) -> io::Result<(Option<Arc<SnowMud>>, Option<Vec<u32>>)> {
        if self.refused().is_some() || self.texels.is_empty() {
            return Ok((None, None));
        }
        let unchanged = !self.full_grid_changed && self.changed_cells.is_empty() && self.changed_provinces.is_empty() && self.changed_volumes.is_empty() && !self.changed_rest;
        if let Some(built) = self.built.as_ref().filter(|_| unchanged) {
            return Ok((Some(Arc::clone(built)), Some(Vec::new())));
        }
        let [width, height] = self.content.cells.dimensions();
        let cells = &self.texels;
        let edited = !self.full_grid_changed
            && self.changed_cells.len().saturating_mul(2) < self.texels.len()
            && self.built.as_ref().is_some_and(|built| built.unknown.len() == self.unknown.len() && built.province_snow.len() == self.provinces.len() && built.post_factors.as_ref().is_some_and(|factors| factors.len() == self.factors.len()));
        let (texels, unknown, province_snow, post_factors) = match &self.built {
            Some(built) if edited => (
                built.texels.try_edited_quads(&self.changed_cells, cells)?,
                built.unknown.try_edited_cells_from_slice(&self.changed_cells, &self.unknown)?,
                built.province_snow.try_edited(self.changed_provinces.iter().map(|&id| (id as usize, self.snow(id))))?,
                built.post_factors.as_ref().map(|factors| factors.try_edited(self.changed_volumes.iter().map(|&volume| Ok((volume as usize, self.factors[volume as usize]))))).transpose()?,
            ),
            _ => (
                map_display_data::Paged::try_from_slice(bytemuck::cast_slice::<[u8; 4], u8>(&self.texels))?,
                map_display_data::Paged::try_from_slice(&self.unknown)?,
                map_display_data::Paged::try_from_vec(self.provinces.iter().map(|province| province.and_then(|province| province.snow)).collect())?,
                Some(map_snow::winter::SnowFactors::try_from_iter(self.factors.len(), self.factors.iter().copied())?),
            ),
        };
        let built = Arc::new(SnowMud {
            width,
            height,
            texels,
            unknown,
            province_snow,
            post_factors,
            build: std::time::Duration::ZERO,
            summary: self.summary(),
            refresh: self.display.as_ref().map(|(refresh, _)| *refresh),
        });
        self.built = Some(Arc::clone(&built));
        let changed = std::mem::take(&mut self.changed_cells);
        self.changed_provinces.clear();
        self.changed_volumes.clear();
        self.changed_rest = false;
        self.full_grid_changed = false;
        Ok((Some(built), edited.then_some(changed)))
    }

    pub(super) fn held(&self) -> usize {
        self.provinces.capacity() * std::mem::size_of::<Option<Province>>()
            + self.texels.capacity() * 4
            + self.unknown.capacity()
            + self.factors.capacity() * 8
            + self.display.as_ref().map_or(0, |(_, edges)| edges.capacity())
            + self.beyond.len() * 8
            + self.province_dirty.bytes()
            + self.cell_dirty.bytes()
            + self.volume_dirty.bytes()
            + (self.changed_cells.capacity() + self.changed_provinces.capacity() + self.changed_volumes.capacity()) * 4
    }

    fn mark_province(&mut self, id: u32) {
        if self.province_dirty.mark(id, self.frame) {
            self.marked[0] += 1;
        }
    }

    fn mark_cells_of(&mut self, id: u32) {
        if self.complete || self.all_cells_dirty {
            return;
        }
        for &cell in self.content.cells.province_cells(id) {
            if !self.content.on_boundary[cell as usize] && self.cell_dirty.mark(cell) {
                self.marked[1] += 1;
            }
        }
    }

    fn mark_volumes_of(&mut self, id: u32) {
        for &volume in self.content.volumes.get(id as usize).into_iter().flatten() {
            if self.volume_dirty.mark(volume, self.frame) {
                self.marked[2] += 1;
            }
        }
    }

    fn ensure_cpu_buffers(&mut self) {
        let cells = self.content.cells.cells();
        if self.texels.len() != cells {
            self.texels = vec![[0; 4]; cells];
            self.unknown = vec![1; cells];
            self.cell_dirty.resize(cells);
            self.cell_dirty.clear();
            self.all_cells_dirty = true;
            self.built = None;
        }
    }

    fn mark_all(&mut self) {
        let provinces = self.content.cells.provinces();
        let volumes = self.content.winter.records.len();
        if self.provinces.len() != provinces {
            self.provinces = vec![None; provinces];
            self.factors = vec![None; volumes];
            for volume in 0..volumes as u32 {
                self.volume_dirty.mark(volume, self.frame);
            }
            self.built = None;
            self.built_gpu = None;
        }
        if !self.complete {
            self.ensure_cpu_buffers();
        }
        for id in 0..provinces as u32 {
            self.province_dirty.mark(id, self.frame);
        }
        for id in std::mem::take(&mut self.beyond) {
            self.province_dirty.mark(id, self.frame);
        }
        self.edges_dirty = true;
    }

    fn apply_province(&mut self, id: u32, read: Option<Province>) {
        let largest = self.content.cells.largest();
        if id > largest {
            if read.is_some() {
                if self.beyond.insert(id) {
                    self.changed_rest = true;
                }
            } else if self.beyond.remove(&id) {
                self.changed_rest = true;
            }
            return;
        }
        let old = self.provinces[id as usize];
        if old == read {
            return;
        }
        self.provinces[id as usize] = read;
        self.changed_rest = true;
        if let Some(old) = old {
            self.present -= 1;
            for (sum, count) in self.counts.iter_mut().zip(old.counts()) {
                *sum -= count;
            }
        }
        if let Some(new) = read {
            self.present += 1;
            for (sum, count) in self.counts.iter_mut().zip(new.counts()) {
                *sum += count;
            }
        }
        let display = |province: Option<Province>| province.map_or([0; 2], |province| province.display);
        if display(old) != display(read) || (!self.complete && old.is_some() != read.is_some()) {
            self.mark_cells_of(id);
        }
        if old.and_then(|province| province.snow) != read.and_then(|province| province.snow) {
            self.changed_provinces.push(id);
            self.mark_volumes_of(id);
        }
    }

    fn read_province_at(columns: Columns, rows: &Table, slot: u32) -> Province {
        let byte = |column| match rows.number(column, slot) {
            Cell::Value(value) => value,
            _ => 0,
        };
        let snow = match rows.number(columns.snow, slot) {
            Cell::Value(value) => Some(value),
            _ => Some(0),
        };
        Province { display: [byte(columns.display_snow), byte(columns.display_mud)], snow }
    }

    fn settle_province(&mut self, id: u32, rows: Option<&Table>) {
        let columns = self.columns;
        let read = rows.and_then(|rows| {
            let slot = rows.slot(u128::from(id))?;
            Some(Self::read_province_at(columns, rows, slot))
        });
        self.apply_province(id, read);
    }

    fn settle_cell(&mut self, cell: usize) {
        let [snow, mud] = self.content.cells.cell_bytes(cell, |province| self.provinces.get(province as usize).copied().flatten().map_or([0; 2], |province| province.display));
        let complete = self.complete;
        let unknown = if complete {
            0
        } else {
            self.content.cells.cell_unknown(cell, |province| self.provinces.get(province as usize).is_some_and(Option::is_some))
        };
        self.set_cell(cell, [mud, snow, snow, mud], unknown);
    }

    fn set_cell(&mut self, cell: usize, texel: [u8; 4], unknown: u8) {
        if (self.texels[cell], self.unknown[cell]) != (texel, unknown) {
            self.texels[cell] = texel;
            self.unknown[cell] = unknown;
            self.changed_cells.push(cell as u32);
        }
    }

    fn settle_volume(&mut self, volume: usize) {
        let factor = map_snow::winter::snow_factor_with(&self.content.winter.records[volume], |province| self.provinces.get(province as usize).copied().flatten().and_then(|province| province.snow), self.content.winter.defines);
        if self.factors[volume].map(f32::to_bits) != factor.map(f32::to_bits) {
            self.factors[volume] = factor;
            self.changed_volumes.push(volume as u32);
        }
    }

    fn settle_edges(&mut self, rows: Option<&Table>) {
        let columns = self.columns;
        let content = Arc::clone(&self.content);
        let [width, height] = content.cells.dimensions();
        let decoded = rows.and_then(|rows| {
            let slot = rows.slot(0)?;
            let field = match rows.list(columns.display, slot) {
                Cell::Value(bytes) => Field::Opaque(Opaque::Encoded(bytes, rows.format())),
                _ => Field::NotRecorded,
            };
            match <Recorded<Option<WeatherDisplay>> as NativeValue>::from_field(field) {
                Ok(Recorded::Value(Some(display))) => Some(display),
                _ => None,
            }
        });
        let edge_cells = content.boundary.len();
        let new_boundary_error = decoded.as_ref().is_some_and(|display| [display.width, display.height] != [width, height] || display.edges.len() != edge_cells * 2);
        let new_display = decoded.filter(|_| !new_boundary_error).map(|display| (Refresh { interval: display.refresh_interval, identity: display.refresh_identity }, display.edges));
        if self.boundary_error == new_boundary_error && self.display == new_display && (self.built.is_some() || self.built_gpu.is_some()) {
            return;
        }
        self.boundary_error = new_boundary_error;
        if !self.texels.is_empty() {
            if let Some((_, edges)) = &new_display {
                for (edge, &cell) in content.boundary.iter().enumerate() {
                    let (snow, mud) = (edges[edge], edges[edge_cells + edge]);
                    self.set_cell(cell as usize, [mud, snow, snow, mud], 0);
                }
            } else {
                for &cell in &content.boundary {
                    self.set_cell(cell as usize, [0; 4], 0);
                }
            }
        }
        self.display = new_display;
        self.changed_rest = true;
    }

    pub(super) fn reset(&mut self, columns: Columns, table: Option<&Table>) {
        self.columns = columns;
        self.frame += 1;
        let provinces = self.content.cells.provinces();
        let rows = held(table);
        let complete = table.is_some_and(Table::complete);
        if self.provinces.len() != provinces {
            let volumes = self.content.winter.records.len();
            self.provinces = vec![None; provinces];
            self.factors = vec![None; volumes];
            for volume in 0..volumes as u32 {
                self.volume_dirty.mark(volume, self.frame);
            }
            self.built = None;
            self.built_gpu = None;
            self.usable = rows.is_some();
            self.complete = complete;
            self.changed_rest = true;
            if !complete {
                self.ensure_cpu_buffers();
            }
        }
        let flipped = complete != self.complete;
        if rows.is_some() != self.usable || flipped {
            self.usable = rows.is_some();
            self.complete = complete;
            self.changed_rest = true;
            if !complete {
                self.ensure_cpu_buffers();
            }
            if flipped {
                self.all_cells_dirty = true;
                self.cell_dirty.clear();
                self.edges_dirty = true;
            }
        }
        self.province_dirty.clear();
        let mut seen = vec![false; provinces];
        let mut seen_beyond = BTreeSet::new();
        let largest = self.content.cells.largest();
        let mut display_changed = 0usize;
        let half_cells = self.texels.len() / 2;
        if let Some(rows) = rows {
            if !self.complete && !self.all_cells_dirty {
                let mut changed_provs = 0usize;
                for slot in rows.rows() {
                    let Some(key) = rows.key(slot) else { continue };
                    let id = key as u32;
                    if id <= largest {
                        let read = Self::read_province_at(columns, rows, slot);
                        if self.provinces[id as usize].map_or([0; 2], |p| p.display) != read.display {
                            changed_provs += 1;
                            if changed_provs >= 1500 {
                                self.all_cells_dirty = true;
                                self.cell_dirty.clear();
                                break;
                            }
                        }
                    }
                }
            }
            for slot in rows.rows() {
                let Some(key) = rows.key(slot) else { continue };
                let id = key as u32;
                let read = Self::read_province_at(columns, rows, slot);
                if id <= largest {
                    seen[id as usize] = true;
                    let prev = self.provinces[id as usize];
                    if prev != Some(read) {
                        if !self.complete && !self.all_cells_dirty && prev.map_or([0; 2], |p| p.display) != read.display {
                            display_changed += 1;
                            if display_changed >= 512 && self.cell_dirty.len() >= half_cells {
                                self.all_cells_dirty = true;
                                self.cell_dirty.clear();
                            }
                        }
                        self.apply_province(id, Some(read));
                    }
                } else {
                    seen_beyond.insert(id);
                    if self.beyond.insert(id) {
                        self.changed_rest = true;
                    }
                }
            }
        }
        for id in 0..provinces {
            if !seen[id] && self.provinces[id].is_some() {
                self.apply_province(id as u32, None);
            }
        }
        if self.beyond != seen_beyond {
            self.beyond = seen_beyond;
            self.changed_rest = true;
        }
        self.edges_dirty = true;
    }

    pub(super) fn apply(&mut self, delta: &Delta, table: &Table) {
        let columns = self.columns;
        for &key in delta.deleted().keys().unwrap_or_default().iter().chain(delta.inserted().keys().unwrap_or_default()) {
            self.mark_province(key as u32);
            if key == 0 {
                self.edges_dirty = true;
            }
        }
        let read = [columns.snow.column, columns.display_snow.column, columns.display_mud.column];
        for written in delta.columns() {
            if read.contains(&written.column()) {
                for &slot in written.slots() {
                    if let Some(key) = table.key(slot) {
                        self.mark_province(key as u32);
                    }
                }
            } else if written.column() == columns.display.column && written.slots().iter().any(|&slot| table.key(slot) == Some(0)) {
                self.edges_dirty = true;
            }
        }
    }

    pub(super) fn apply_changes(&mut self, changes: &playhead::changes::Changes, table: &Table) {
        let columns = self.columns;
        for &key in changes.deleted().keys().unwrap_or_default().iter().chain(changes.inserted().keys().unwrap_or_default()) {
            self.mark_province(key as u32);
            if key == 0 {
                self.edges_dirty = true;
            }
        }
        let read = [columns.snow.column, columns.display_snow.column, columns.display_mud.column];
        for written in changes.columns() {
            if read.contains(&written.column()) {
                for &slot in written.slots() {
                    if let Some(key) = table.key(slot) {
                        self.mark_province(key as u32);
                    }
                }
            } else if written.column() == columns.display.column && written.slots().iter().any(|&slot| table.key(slot) == Some(0)) {
                self.edges_dirty = true;
            }
        }
    }

    pub(super) fn settle(&mut self, table: Option<&Table>) {
        self.frame += 1;
        let rows = held(table);
        let complete = table.is_some_and(Table::complete);
        if rows.is_some() != self.usable || complete != self.complete || self.provinces.is_empty() {
            let flipped = complete != self.complete;
            self.usable = rows.is_some();
            self.complete = complete;
            self.changed_rest = true;
            self.mark_all();
            if flipped {
                self.all_cells_dirty = true;
                self.cell_dirty.clear();
            }
        }
        if !self.all_cells_dirty && self.province_dirty.len() >= 1024 {
            self.all_cells_dirty = true;
            self.cell_dirty.clear();
        }
        let mut dirty = std::mem::take(&mut self.province_dirty);
        if dirty.len() >= 1024 && let Some(rows) = rows {
            let columns = self.columns;
            let provinces_len = self.provinces.len();
            let largest = self.content.cells.largest();
            let mut seen = vec![false; provinces_len];
            let mut seen_beyond = BTreeSet::new();
            for slot in rows.rows() {
                let Some(key) = rows.key(slot) else { continue };
                let id = key as u32;
                let read = Self::read_province_at(columns, rows, slot);
                if id <= largest {
                    seen[id as usize] = true;
                    if self.provinces[id as usize] != Some(read) {
                        self.apply_province(id, Some(read));
                    }
                } else {
                    seen_beyond.insert(id);
                    if self.beyond.insert(id) {
                        self.changed_rest = true;
                    }
                }
            }
            for id in 0..provinces_len {
                if !seen[id] && self.provinces[id].is_some() {
                    self.apply_province(id as u32, None);
                }
            }
            if self.beyond != seen_beyond {
                self.beyond = seen_beyond;
                self.changed_rest = true;
            }
            dirty.clear();
        } else {
            let _ = dirty.settle(|id| {
                self.settle_province(id, rows);
                Ok(())
            });
        }
        self.province_dirty = dirty;
        if std::mem::take(&mut self.edges_dirty) {
            self.settle_edges(rows);
        }
        if !self.complete {
            self.ensure_cpu_buffers();
            let mut dirty = std::mem::take(&mut self.cell_dirty);
            let all_dirty = std::mem::take(&mut self.all_cells_dirty);
            if all_dirty || dirty.len() >= 1024 {
                let display_by_prov: Vec<[u8; 2]> = self
                    .provinces
                    .iter()
                    .map(|p| p.map_or([0; 2], |p| p.display))
                    .collect();
                let display_ref = display_by_prov.as_slice();
                let complete = self.complete;
                let content = &*self.content;
                let provinces = &self.provinces;
                let texels = &mut self.texels;
                let unknown_buf = &mut self.unknown;
                let changed_cells = &mut self.changed_cells;
                if all_dirty || dirty.len().saturating_mul(2) >= texels.len() {
                    dirty.clear();
                    let n = texels.len();
                    let chunk_len = n.div_ceil(12).max(4096);
                    let any_changed = viewer_runtime::parallel::map_chunks_mut(
                        texels,
                        unknown_buf,
                        chunk_len,
                        |start, tex_slice, unk_slice| {
                            let mut changed = false;
                            for local in 0..tex_slice.len() {
                                let idx = start + local;
                                if content.on_boundary[idx] {
                                    continue;
                                }
                                let [snow, mud] = content.cells.cell_bytes_slice(idx, display_ref);
                                let unknown = if complete {
                                    0
                                } else {
                                    content
                                        .cells
                                        .cell_unknown(idx, |province| provinces.get(province as usize).is_some_and(Option::is_some))
                                };
                                let texel = [mud, snow, snow, mud];
                                if (tex_slice[local], unk_slice[local]) != (texel, unknown) {
                                    tex_slice[local] = texel;
                                    unk_slice[local] = unknown;
                                    changed = true;
                                }
                            }
                            changed
                        },
                    )
                    .into_iter()
                    .any(|c| c);
                    if any_changed {
                        self.full_grid_changed = true;
                        changed_cells.clear();
                    }
                } else if dirty.len() >= 4096 {
                    let chunk_len = 65_536usize;
                    let dirty_bits = dirty.bits();
                    let parts: Vec<Vec<u32>> = viewer_runtime::parallel::map_chunks_mut(
                        texels,
                        unknown_buf,
                        chunk_len,
                        |start, tex_slice, unk_slice| {
                            let first_word = start >> 6;
                            let end_idx = start + tex_slice.len();
                            let last_word = end_idx.div_ceil(64).min(dirty_bits.len());
                            let est: usize = dirty_bits[first_word..last_word]
                                .iter()
                                .map(|w| w.count_ones() as usize)
                                .sum();
                            if est == 0 {
                                return Vec::new();
                            }
                            let mut changed = Vec::with_capacity(est);
                            for word_idx in first_word..last_word {
                                let mut w = dirty_bits[word_idx];
                                while w != 0 {
                                    let tz = w.trailing_zeros() as usize;
                                    w &= w - 1;
                                    let idx = (word_idx << 6) + tz;
                                    if idx >= end_idx {
                                        break;
                                    }
                                    let local = idx - start;
                                    let [snow, mud] = content.cells.cell_bytes_slice(idx, display_ref);
                                    let unknown = if complete {
                                        0
                                    } else {
                                        content
                                            .cells
                                            .cell_unknown(idx, |province| provinces.get(province as usize).is_some_and(Option::is_some))
                                    };
                                    let texel = [mud, snow, snow, mud];
                                    if (tex_slice[local], unk_slice[local]) != (texel, unknown) {
                                        tex_slice[local] = texel;
                                        unk_slice[local] = unknown;
                                        changed.push(idx as u32);
                                    }
                                }
                            }
                            changed
                        },
                    );
                    dirty.clear();
                    let total_changed: usize = parts.iter().map(Vec::len).sum();
                    changed_cells.reserve(total_changed);
                    for part in parts {
                        changed_cells.extend(part);
                    }
                } else {
                    let dirty_cells = dirty.take_list();
                    for cell in dirty_cells {
                        let idx = cell as usize;
                        let [snow, mud] = content.cells.cell_bytes_slice(idx, display_ref);
                        let unknown = if complete {
                            0
                        } else {
                            content
                                .cells
                                .cell_unknown(idx, |province| provinces.get(province as usize).is_some_and(Option::is_some))
                        };
                        let texel = [mud, snow, snow, mud];
                        if (texels[idx], unknown_buf[idx]) != (texel, unknown) {
                            texels[idx] = texel;
                            unknown_buf[idx] = unknown;
                            changed_cells.push(cell);
                        }
                    }
                }
            } else {
                let dirty_cells = dirty.take_list();
                for cell in dirty_cells {
                    self.settle_cell(cell as usize);
                }
            }
            self.cell_dirty = dirty;
        } else {
            self.cell_dirty.clear();
            self.all_cells_dirty = false;
        }
        let mut dirty = std::mem::take(&mut self.volume_dirty);
        let _ = dirty.settle(|volume| {
            self.settle_volume(volume as usize);
            Ok(())
        });
        self.volume_dirty = dirty;
    }
}
