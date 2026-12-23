
use viewer_layer_core::{layers::{Carried, Change, Settling, Dirty, Gpu, Inputs, Layer, Upstream, View}, vision::Vision};
use viewer_layer_core::playhead_host::mirror::Mirrors;
use playhead::Step;
use std::{io, sync::Arc};
use viewer_gpu::textures::IntelCells;

pub struct Content {
    cells: IntelCells,
    provinces: usize,
}

impl Content {
    pub fn new(cells: IntelCells, largest: u32) -> Self {
        Self { cells, provinces: largest as usize + 1 }
    }
}

pub struct Intel {
    content: Result<Arc<Content>, String>,
    bytes: Vec<u8>,
    drawn: bool,
    texels: Vec<u8>,
    fogged: usize,
    cells: Dirty,
    frame: u64,
    marked: u64,
    shown: Option<map_display_data::Paged<u8>>,
    staged: Option<(map_display_data::Paged<u8>, u64)>,
    shown_drawn: bool,
    upload_cells: Vec<u32>,
    gpu_uploaded: bool,
    gpu_dirty: bool,
}

impl Intel {
    pub fn new(content: Result<Arc<Content>, String>) -> Self {
        Self { content, bytes: Vec::new(), drawn: false, texels: Vec::new(), fogged: 0, cells: Dirty::default(), frame: 0, marked: 0, shown: None, staged: None, shown_drawn: false, upload_cells: Vec::new(), gpu_uploaded: false, gpu_dirty: true }
    }

    pub fn map(&self) -> (&[u8], bool, usize) {
        let fogged = if !self.drawn {
            0
        } else if !self.texels.is_empty() {
            self.fogged
        } else if let Ok(content) = &self.content {
            let mut count = 0usize;
            for cell in 0..content.cells.cells() {
                if content.cells.cell_byte(cell, |province| self.bytes.get(province as usize).copied().unwrap_or(u8::MAX)) > 0 {
                    count += 1;
                }
            }
            count
        } else {
            0
        };
        (&self.texels, self.drawn, fogged)
    }

    pub fn province_bytes(&self) -> Option<&[u8]> {
        self.drawn.then_some(&self.bytes[..])
    }

    pub fn marked(&self) -> u64 {
        self.marked
    }

    pub fn refused(&self) -> Option<String> {
        self.content.as_ref().err().cloned()
    }

    pub fn composed(&self) -> Self {
        let mut fresh = Self::new(self.content.clone());
        if let Ok(content) = &self.content {
            fresh.whole(content, self.drawn, |province| self.bytes.get(province as usize).copied().unwrap_or(u8::MAX));
        }
        fresh
    }

    fn whole(&mut self, content: &Content, drawn: bool, byte: impl Fn(u32) -> u8) {
        self.shown = None;
        self.staged = None;
        self.upload_cells.clear();
        self.drawn = drawn;
        self.bytes = (0..content.provinces as u32).map(byte).collect();
        let cells = content.cells.cells();
        self.texels.clear();
        self.texels.resize(cells, 0);
        self.fogged = 0;
        self.cells.clear();
        if drawn {
            for cell in 0..cells {
                let value = content.cells.cell_byte(cell, |province| self.bytes.get(province as usize).copied().unwrap_or(u8::MAX));
                if value > 0 {
                    self.texels[cell] = value;
                    self.fogged += 1;
                }
            }
        }
    }

    fn mark_province(&mut self, content: &Content, province: u32) {
        if !self.drawn {
            return;
        }
        for &cell in content.cells.province_cells(province) {
            if self.cells.mark(cell as u32, self.frame) {
                self.marked += 1;
            }
        }
    }

    fn take_vision(&mut self, upstream: &Upstream<'_>) {
        let (Ok(content), Some(vision)) = (&self.content, upstream.get::<Vision>()) else { return };
        let content = Arc::clone(content);
        let drawn = vision.fog_drawn();
        let changed = upstream.changed::<Vision>();
        if self.bytes.len() != content.provinces {
            self.bytes = (0..content.provinces as u32).map(|p| vision.intel_byte(p)).collect();
            self.drawn = drawn;
            self.gpu_dirty = true;
            return;
        }
        if drawn != self.drawn {
            self.drawn = drawn;
            self.gpu_dirty = true;
            if !self.gpu_uploaded {
                for cell in 0..self.texels.len() as u32 {
                    if self.cells.mark(cell, self.frame) {
                        self.marked += 1;
                    }
                }
            }
        }
        let Change::Marked(changed) = changed else {
            let mut any_changed = false;
            for province in 0..self.bytes.len() as u32 {
                let byte = vision.intel_byte(province);
                if self.bytes[province as usize] != byte {
                    self.bytes[province as usize] = byte;
                    any_changed = true;
                    if !self.gpu_uploaded {
                        self.mark_province(&content, province);
                    }
                }
            }
            if any_changed {
                self.gpu_dirty = true;
            }
            return;
        };
        let mut any_changed = false;
        for province in changed.of("province").iter().map(|&id| id as u32) {
            let byte = vision.intel_byte(province);
            if let Some(held) = self.bytes.get_mut(province as usize)
                && *held != byte
            {
                *held = byte;
                any_changed = true;
                if !self.gpu_uploaded {
                    self.mark_province(&content, province);
                }
            }
        }
        if any_changed {
            self.gpu_dirty = true;
        }
    }

    fn settle_cells(&mut self, content: &Content) {
        let mut dirty = std::mem::take(&mut self.cells);
        let _ = dirty.settle(|cell| {
            let byte = if self.drawn { content.cells.cell_byte(cell as usize, |province| self.bytes.get(province as usize).copied().unwrap_or(u8::MAX)) } else { 0 };
            let held = &mut self.texels[cell as usize];
            self.fogged = self.fogged - usize::from(*held > 0) + usize::from(byte > 0);
            if *held != byte {
                self.upload_cells.push(cell);
            }
            *held = byte;
            Ok(())
        });
        self.cells = dirty;
    }
    fn stage_pending(&mut self) -> io::Result<()> {
        if self.texels.is_empty() {
            return Ok(());
        }
        let base = self.staged.as_ref().map(|(p, _)| p).or(self.shown.as_ref());
        if let Some(base) = base
            && base.len() == self.texels.len()
        {
            if self.upload_cells.is_empty() {
                return Ok(());
            }
            let texels = &self.texels;
            let count = self.upload_cells.len() as u64;
            let prev_count = self.staged.as_ref().map_or(0, |&(_, c)| c);
            let edited = base.try_edited(self.upload_cells.iter().map(|&cell| (cell as usize, texels[cell as usize])))?;
            self.upload_cells.clear();
            self.staged = Some((edited, prev_count + count));
        } else {
            let count = self.texels.len() as u64;
            let built = map_display_data::Paged::try_from_vec(self.texels.clone())?;
            self.upload_cells.clear();
            self.staged = Some((built, count));
        }
        Ok(())
    }

    fn take_pending(&mut self) -> io::Result<(map_display_data::Paged<u8>, u64)> {
        self.stage_pending()?;
        if let Some(pair) = self.staged.take() {
            return Ok(pair);
        }
        if let Some(shown) = &self.shown {
            return Ok((shown.clone(), 0));
        }
        let count = self.texels.len() as u64;
        Ok((map_display_data::Paged::try_from_vec(self.texels.clone())?, count))
    }
}

impl<S: viewer_layer_core::layers::Stage<Scene = viewer_world::scene::Scene>> viewer_layer_core::layers::Draw<S> for Intel {
    fn upload(&mut self, gpu: &mut Gpu<'_, S>) -> io::Result<()> {
        if self.uploaded() {
            return Ok(());
        }
        if let Ok(content) = &self.content
            && !self.bytes.is_empty()
            && gpu.scene.set_fog_of_war_provinces(
                gpu.device,
                gpu.queue,
                &self.bytes,
                content.cells.land_provinces(),
                self.drawn,
            )?
        {
            self.gpu_uploaded = true;
            self.gpu_dirty = false;
            self.shown_drawn = self.drawn;
            self.shown = None;
            self.staged = None;
            self.upload_cells.clear();
            self.cells.clear();
            return Ok(());
        }
        if let Ok(content) = &self.content
            && self.texels.len() != content.cells.cells()
            && !self.bytes.is_empty()
        {
            let content = Arc::clone(content);
            let drawn = self.drawn;
            let prev = std::mem::take(&mut self.bytes);
            self.whole(&content, drawn, |p| prev.get(p as usize).copied().unwrap_or(u8::MAX));
            self.stage_pending()?;
        }
        if self.texels.is_empty() {
            return Ok(());
        }
        let (texels, _) = self.take_pending()?;
        gpu.scene.set_hour_layers(gpu.device, gpu.queue, viewer_world::scene::HourLayers { buildings: None, political: None, border_plans: None, snow_mud: None, fog: Some((&texels, self.drawn)), unit_models: None, rails: None, names: None, orders: None })?;
        self.gpu_uploaded = false;
        self.gpu_dirty = false;
        self.shown = Some(texels);
        self.shown_drawn = self.drawn;
        self.upload_cells.clear();
        Ok(())
    }
}

impl Layer for Intel {
    fn name(&self) -> &'static str {
        "intel"
    }

    fn placed(&mut self, _view: &viewer_layer_core::layers::View) -> Option<u64> {
        Some(0)
    }

    fn inputs(&mut self, _view: &View, inputs: &mut Inputs<'_>) -> io::Result<()> {
        if let Err(why) = &self.content {
            return Err(io::Error::other(format!("The intel layer is refused: its content cannot be read: {why}")));
        }
        inputs.after("vision");
        Ok(())
    }

    fn compose_with(&mut self, _mirrors: &Mirrors, upstream: &Upstream<'_>) -> io::Result<()> {
        let (Ok(content), Some(vision)) = (&self.content, upstream.get::<Vision>()) else { return Ok(()) };
        let drawn = vision.fog_drawn();
        let mut changed = self.drawn != drawn || self.bytes.len() != content.provinces;
        self.drawn = drawn;
        if self.bytes.len() != content.provinces {
            self.bytes = (0..content.provinces as u32).map(|p| vision.intel_byte(p)).collect();
        } else {
            for province in 0..content.provinces as u32 {
                let byte = vision.intel_byte(province);
                if self.bytes[province as usize] != byte {
                    self.bytes[province as usize] = byte;
                    changed = true;
                }
            }
        }
        if changed {
            self.gpu_dirty = true;
            self.shown = None;
            self.staged = None;
            self.upload_cells.clear();
        }
        self.cells.clear();
        Ok(())
    }

    fn apply_with(&mut self, _step: &Step, _mirrors: &Mirrors, upstream: &Upstream<'_>) {
        self.take_vision(upstream);
    }

    fn settle_with(&mut self, _mirrors: &Mirrors, upstream: &Upstream<'_>, _settling: Settling) -> io::Result<()> {
        self.frame += 1;
        self.take_vision(upstream);
        if !self.gpu_uploaded && !self.texels.is_empty() && let Ok(content) = &self.content {
            let content = Arc::clone(content);
            self.settle_cells(&content);
        }
        Ok(())
    }

    fn uploaded(&self) -> bool {
        if self.gpu_uploaded {
            return !self.gpu_dirty && self.shown_drawn == self.drawn;
        }
        self.shown.is_some() && self.staged.is_none() && self.upload_cells.is_empty() && self.shown_drawn == self.drawn
    }

    fn carried(&self) -> Carried {
        Carried { entities: self.cells.len() }
    }

    fn held(&self) -> usize {
        self.texels.capacity() + self.bytes.capacity() + self.cells.bytes()
    }
}
