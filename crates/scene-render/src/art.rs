use crate::QueueWrites;
use crate::gpu::ArtGpu;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArtError {
    EmptyImage { width: u32, height: u32 },
    PixelBytes { expected: u64, got: usize },
    LargerThanPage { width: u32, height: u32, page: u32 },
    IdBeyondTable { id: u32, limit: u64 },
    AtlasFull,
}

impl std::fmt::Display for ArtError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for ArtError {}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Place {
    x: u32,
    y: u32,
    layer: u32,
}

struct Image {
    width: u32,
    height: u32,
    padded: Vec<u8>,
    place: Place,
}

impl Image {
    fn padded_size(&self) -> (u32, u32) {
        (self.width + 2, self.height + 2)
    }
}

struct Entry {
    name: String,
    image: Option<Image>,
}

#[derive(Clone, Copy)]
struct Shelf {
    x: u32,
    y: u32,
    row: u32,
    layer: u32,
}

impl Shelf {
    fn alloc(&mut self, (pw, ph): (u32, u32), page: u32, layers: u32) -> Option<Place> {
        if self.x + pw > page {
            self.x = 0;
            self.y += self.row;
            self.row = 0;
        }
        if self.y + ph > page {
            self.x = 0;
            self.y = 0;
            self.row = 0;
            self.layer += 1;
        }
        if self.layer >= layers {
            return None;
        }
        let at = Place { x: self.x, y: self.y, layer: self.layer };
        self.x += pw;
        self.row = self.row.max(ph);
        Some(at)
    }
}

const PLACEHOLDER: u32 = 8;

pub(crate) struct ArtAtlas {
    pub page: u32,
    pub layers: u32,
    pub texture: wgpu::Texture,
    pub table: Vec<ArtGpu>,
    pub dirty: bool,
    entries: Vec<Option<Entry>>,
    shelf: Shelf,
    placeholder: u32,
    placeholder_sent: bool,
}

fn pad(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let (pw, ph) = (width + 2, height + 2);
    let mut padded = vec![0u8; (pw * ph * 4) as usize];
    for py in 0..ph {
        let sy = py.saturating_sub(1).min(height - 1);
        for px in 0..pw {
            let sx = px.saturating_sub(1).min(width - 1);
            let s = ((sy * width + sx) * 4) as usize;
            let d = ((py * pw + px) * 4) as usize;
            padded[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
        }
    }
    padded
}

fn gpu(place: Place, width: u32, height: u32) -> ArtGpu {
    let (x, y) = (place.x + 1, place.y + 1);
    ArtGpu { rect: [x as f32, y as f32, (x + width) as f32, (y + height) as f32], layer: place.layer, pad: [0; 3] }
}

impl ArtAtlas {
    pub fn new(texture: wgpu::Texture, page: u32, layers: u32) -> Self {
        let placeholder = PLACEHOLDER.min(page - 2);
        let side = placeholder + 2;
        ArtAtlas {
            page,
            layers,
            texture,
            table: Vec::new(),
            dirty: true,
            entries: Vec::new(),
            shelf: Shelf { x: side, y: 0, row: side, layer: 0 },
            placeholder,
            placeholder_sent: false,
        }
    }

    pub fn known(&self, id: u32) -> bool {
        self.entries.get(id as usize).is_some_and(Option::is_some)
    }

    pub fn name(&self, id: u32) -> Option<&str> {
        self.entries.get(id as usize)?.as_ref().map(|e| e.name.as_str())
    }

    pub fn is_placeholder(&self, id: u32) -> bool {
        self.entries.get(id as usize).is_some_and(|e| e.as_ref().is_some_and(|e| e.image.is_none()))
    }

    pub fn cpu_bytes(&self) -> u64 {
        self.entries.iter().flatten().filter_map(|e| e.image.as_ref()).map(|i| i.padded.capacity() as u64).sum::<u64>() + (self.table.capacity() * size_of::<ArtGpu>()) as u64
    }

    fn upload(&self, queue: &wgpu::Queue, writes: &mut QueueWrites, place: Place, (pw, ph): (u32, u32), padded: &[u8]) {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.texture, mip_level: 0, origin: wgpu::Origin3d { x: place.x, y: place.y, z: place.layer }, aspect: wgpu::TextureAspect::All },
            padded,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pw * 4), rows_per_image: None },
            wgpu::Extent3d { width: pw, height: ph, depth_or_array_layers: 1 },
        );
        writes.count(padded.len() as u64);
    }

    pub fn send_placeholder(&mut self, queue: &wgpu::Queue, writes: &mut QueueWrites) {
        if self.placeholder_sent {
            return;
        }
        let s = self.placeholder;
        let cell = (s / 2).max(1);
        let pixels: Vec<u8> = (0..s * s)
            .flat_map(|i| if ((i % s) / cell + (i / s) / cell) % 2 == 0 { [150, 150, 158, 255] } else { [86, 86, 94, 255] })
            .collect();
        self.upload(queue, writes, Place { x: 0, y: 0, layer: 0 }, (s + 2, s + 2), &pad(s, s, &pixels));
        self.placeholder_sent = true;
    }

    fn placeholder_gpu(&self) -> ArtGpu {
        gpu(Place { x: 0, y: 0, layer: 0 }, self.placeholder, self.placeholder)
    }

    fn slot(&mut self, i: usize) {
        if self.table.len() <= i {
            self.table.resize(i + 1, ArtGpu::default());
            self.entries.resize_with(i + 1, || None);
        }
    }

    pub fn set(&mut self, queue: &wgpu::Queue, writes: &mut QueueWrites, id: u32, name: &str, width: u32, height: u32, rgba: &[u8]) -> Result<(), ArtError> {
        self.send_placeholder(queue, writes);
        let placed = self.place(queue, writes, id, width, height, rgba);
        let i = id as usize;
        if placed.is_err() && !self.known(id) {
            self.slot(i);
            self.entries[i] = Some(Entry { name: name.to_owned(), image: None });
            self.table[i] = self.placeholder_gpu();
            self.dirty = true;
        } else if let Some(e) = self.entries[i].as_mut() {
            name.clone_into(&mut e.name);
        }
        placed
    }

    fn place(&mut self, queue: &wgpu::Queue, writes: &mut QueueWrites, id: u32, width: u32, height: u32, rgba: &[u8]) -> Result<(), ArtError> {
        if width == 0 || height == 0 {
            return Err(ArtError::EmptyImage { width, height });
        }
        if width > self.page - 2 || height > self.page - 2 {
            return Err(ArtError::LargerThanPage { width, height, page: self.page });
        }
        let expected = u64::from(width) * u64::from(height) * 4;
        if expected != rgba.len() as u64 {
            return Err(ArtError::PixelBytes { expected, got: rgba.len() });
        }
        let i = id as usize;
        let padded = pad(width, height, rgba);
        let size = (width + 2, height + 2);
        let same = self.entries.get(i).and_then(Option::as_ref).and_then(|e| e.image.as_ref()).filter(|im| (im.width, im.height) == (width, height)).map(|im| im.place);
        let place = match same.or_else(|| self.shelf.alloc(size, self.page, self.layers)) {
            Some(p) => p,
            None => self.repack(queue, writes, id, size).ok_or(ArtError::AtlasFull)?,
        };
        self.upload(queue, writes, place, size, &padded);
        self.slot(i);
        let name = self.entries[i].take().map(|e| e.name).unwrap_or_default();
        self.entries[i] = Some(Entry { name, image: Some(Image { width, height, padded, place }) });
        self.table[i] = gpu(place, width, height);
        self.dirty = true;
        Ok(())
    }

    fn repack(&mut self, queue: &wgpu::Queue, writes: &mut QueueWrites, id: u32, size: (u32, u32)) -> Option<Place> {
        let mut order: Vec<(u32, (u32, u32))> = self
            .entries
            .iter()
            .enumerate()
            .filter(|&(k, _)| k != id as usize)
            .filter_map(|(k, e)| e.as_ref().and_then(|e| e.image.as_ref()).map(|im| (k as u32, im.padded_size())))
            .chain([(id, size)])
            .collect();
        order.sort_by_key(|&(k, (pw, ph))| (std::cmp::Reverse(ph), std::cmp::Reverse(pw), k));
        let side = self.placeholder + 2;
        let mut shelf = Shelf { x: side, y: 0, row: side, layer: 0 };
        let mut places = Vec::with_capacity(order.len());
        for &(k, s) in &order {
            places.push((k, shelf.alloc(s, self.page, self.layers)?));
        }
        self.shelf = shelf;
        let mut mine = None;
        for (k, place) in places {
            if k == id {
                mine = Some(place);
                continue;
            }
            let Some(im) = self.entries[k as usize].as_mut().and_then(|e| e.image.as_mut()) else { continue };
            if im.place != place {
                im.place = place;
                let (w, h, size) = (im.width, im.height, im.padded_size());
                let padded = std::mem::take(&mut im.padded);
                self.upload(queue, writes, place, size, &padded);
                if let Some(im) = self.entries[k as usize].as_mut().and_then(|e| e.image.as_mut()) {
                    im.padded = padded;
                }
                self.table[k as usize] = gpu(place, w, h);
            }
        }
        mine
    }
}
