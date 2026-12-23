
use std::cell::RefCell;

const CHUNK: u64 = 4 << 20;
const RECENT: usize = 8;
const BELT_CHUNK: u64 = 1 << 20;

pub struct Arena {
    watch_motion: std::cell::Cell<bool>,
    device: wgpu::Device,
    alignment: u64,
    storage_limit: u64,
    chunk_size: u64,
    inner: RefCell<Inner>,
    packed: RefCell<Vec<f32>>,
    belt: RefCell<Option<wgpu::util::StagingBelt>>,
}

#[derive(Default)]
struct Inner {
    chunks: Vec<Chunk>,
    current: usize,
    frame: u64,
    needs_frame: bool,
    waiting_draw: Option<String>,
    recent: Vec<Recent>,
    last: [Option<Recent>; super::CONSTANT_BINDINGS],
    vertices: Vec<Recent>,
    writes: Vec<(wgpu::Buffer, u64, Vec<u8>)>,
    refusals: std::collections::BTreeSet<String>,
    written: u64,
}

struct Chunk {
    buffer: wgpu::Buffer,
    staged: Vec<u8>,
    flushed: usize,
    held: Vec<u8>,
}

use super::unheld;

#[derive(Clone, Copy)]
struct Recent {
    offset: usize,
    length: usize,
    reserved: usize,
}

#[derive(Clone, Debug)]
pub struct Slice {
    pub buffer: wgpu::Buffer,
    pub offset: u64,
    pub size: u64,
}

impl Slice {
    pub fn slice(&self) -> wgpu::BufferSlice<'_> {
        self.buffer.slice(self.offset..self.offset + self.size)
    }
}

impl Arena {
    pub fn track_motion(&self, track: bool) {
        self.watch_motion.set(track);
    }

    pub fn check_motion(&self, live: impl FnOnce() -> bool) {
        if self.watch_motion.get() && !self.needs_frame() && live() {
            self.request_frame();
        }
    }

    pub fn request_frame(&self) {
        self.inner.borrow_mut().needs_frame = true;
    }

    pub fn draw_waited(&self, name: impl FnOnce() -> String) {
        self.request_frame();
        if self.inner.borrow().waiting_draw.is_none() {
            let name = name();
            self.inner.borrow_mut().waiting_draw = Some(name);
        }
    }

    pub fn waiting_draw(&self) -> Option<String> {
        self.inner.borrow().waiting_draw.clone()
    }

    pub fn needs_frame(&self) -> bool {
        self.inner.borrow().needs_frame
    }

    pub fn refuse(&self, reason: &str) {
        let mut inner = self.inner.borrow_mut();
        if !inner.refusals.contains(reason) {
            inner.refusals.insert(reason.to_owned());
        }
    }

    pub fn refusals(&self) -> std::collections::BTreeSet<String> {
        self.inner.borrow().refusals.clone()
    }

    pub fn written_bytes(&self) -> u64 {
        self.inner.borrow().written
    }

    pub fn new(device: &wgpu::Device) -> Self {
        Self::with_chunk(device, CHUNK)
    }

    pub(crate) fn with_chunk(device: &wgpu::Device, chunk_size: u64) -> Self {
        Self {
            watch_motion: Default::default(),
            device: device.clone(),
            alignment: u64::from(device.limits().min_uniform_buffer_offset_alignment),
            storage_limit: u64::from(device.limits().max_storage_buffer_binding_size),
            chunk_size: chunk_size.max(4096),
            inner: RefCell::default(),
            packed: RefCell::default(),
            belt: RefCell::default(),
        }
    }

    pub(crate) fn packed_vertices(
        &self,
        packing: &crate::vertices::Packing,
        vertices: &crate::vertices::Vertices<'_>,
    ) -> Result<Slice, String> {
        let mut packed = self.packed.borrow_mut();
        packing.pack_into(vertices, &mut packed)?;
        self.vertices(bytemuck::cast_slice(&packed))
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn reset(&self) {
        let mut inner = self.inner.borrow_mut();
        let keep = (inner.current + 2).min(inner.chunks.len());
        inner.chunks.truncate(keep);
        for chunk in &mut inner.chunks {
            chunk.staged.clear();
            chunk.flushed = 0;
        }
        inner.current = 0;
        inner.frame += 1;
        (inner.needs_frame, inner.waiting_draw) = (false, None);
        inner.recent.clear();
        inner.last.fill(None);
        inner.vertices.clear();
    }

    pub fn frame(&self) -> u64 {
        self.inner.borrow().frame
    }

    pub fn flush(&self, queue: &wgpu::Queue) {
        self.flush_with(|buffer, offset, bytes| {
            crate::gpu::stats::write_buffer(queue, buffer, offset, bytes);
        });
    }

    pub fn flush_into(&self, encoder: &mut wgpu::CommandEncoder) {
        let mut belt = self.belt.borrow_mut();
        let belt = belt.get_or_insert_with(|| wgpu::util::StagingBelt::new(self.device.clone(), BELT_CHUNK));
        self.flush_with(|buffer, offset, bytes| {
            for (at, piece) in (offset..).step_by(BELT_CHUNK as usize).zip(bytes.chunks(BELT_CHUNK as usize)) {
                crate::gpu::stats::belt_write(belt, encoder, buffer, at, piece);
            }
        });
        belt.finish_and_recall_on_submit(encoder);
    }

    fn flush_with(&self, mut write: impl FnMut(&wgpu::Buffer, u64, &[u8])) {
        let mut inner = self.inner.borrow_mut();
        let mut written = 0;
        for (buffer, offset, bytes) in std::mem::take(&mut inner.writes) {
            written += bytes.len() as u64;
            write(&buffer, offset, &bytes);
        }
        for chunk in &mut inner.chunks {
            if chunk.staged.len() == chunk.flushed {
                continue;
            }
            chunk.staged.resize(align(chunk.staged.len(), 4), 0);
            let (from, to) = (chunk.flushed, chunk.staged.len());
            chunk.flushed = to;
            let known = chunk.held.len().clamp(from, to);
            for span in unheld(from, &chunk.staged[from..known], &chunk.held[from..known]) {
                written += (span.end - span.start) as u64;
                write(&chunk.buffer, span.start as u64, &chunk.staged[span.clone()]);
                chunk.held[span.clone()].copy_from_slice(&chunk.staged[span]);
            }
            if to > known {
                written += (to - known) as u64;
                write(&chunk.buffer, known as u64, &chunk.staged[known..to]);
                chunk.held.resize(to, 0);
                chunk.held[known..to].copy_from_slice(&chunk.staged[known..to]);
            }
        }
        inner.written += written;
    }


    pub(crate) fn constants(
        &self,
        blocks: &[(&[u8], u64)],
        offsets: &mut [u32],
    ) -> Result<wgpu::Buffer, String> {
        let alignment = self.alignment as usize;
        let reserved = |bytes: &[u8], size: u64| bytes.len().max(size as usize);
        let total = blocks
            .iter()
            .map(|(bytes, size)| align(reserved(bytes, *size), alignment))
            .sum::<usize>();
        let mut inner = self.inner.borrow_mut();
        let inner = &mut *inner;
        if inner.room(&self.device, self.chunk_size, total + alignment, 1, u64::MAX)? {
            inner.recent.clear();
            inner.last.fill(None);
            inner.vertices.clear();
        }
        let chunk = &mut inner.chunks[inner.current];
        for (index, (&(bytes, size), slot)) in blocks.iter().zip(offsets).enumerate() {
            let reserved = reserved(bytes, size);
            let matches = |recent: &Recent| {
                recent.length == bytes.len()
                    && recent.reserved >= reserved
                    && chunk.staged[recent.offset..recent.offset + recent.length] == *bytes
            };
            let found = inner.last[index]
                .filter(matches)
                .or_else(|| inner.recent.iter().find(|recent| matches(recent)).copied());
            let recent = match found {
                Some(recent) => recent,
                None => {
                    let offset = align(chunk.staged.len(), alignment);
                    chunk.staged.resize(offset, 0);
                    super::stats::staged(bytes.len());
                    chunk.staged.extend_from_slice(bytes);
                    chunk.staged.resize(offset + reserved, 0);
                    if inner.recent.len() == RECENT {
                        inner.recent.remove(0);
                    }
                    let recent = Recent {
                        offset,
                        length: bytes.len(),
                        reserved,
                    };
                    inner.recent.push(recent);
                    recent
                }
            };
            inner.last[index] = Some(recent);
            *slot = u32::try_from(recent.offset).map_err(|_| "constant offset exceeds u32")?;
        }
        Ok(chunk.buffer.clone())
    }

    pub fn write(&self, buffer: &wgpu::Buffer, offset: u64, bytes: &[u8]) {
        super::stats::staged(bytes.len());
        self.inner
            .borrow_mut()
            .writes
            .push((buffer.clone(), offset, bytes.to_vec()));
    }

    pub(crate) fn storage(&self, bytes: &[u8], stride: usize) -> Result<Slice, String> {
        let alignment = stride;
        let size = align(bytes.len().max(4), 4);
        let mut inner = self.inner.borrow_mut();
        let inner = &mut *inner;
        if inner.room(&self.device, self.chunk_size, size, alignment, self.storage_limit)? {
            inner.recent.clear();
            inner.last.fill(None);
            inner.vertices.clear();
        }
        let chunk = &mut inner.chunks[inner.current];
        let offset = align(chunk.staged.len(), alignment);
        chunk.staged.resize(offset, 0);
        super::stats::staged(bytes.len());
        chunk.staged.extend_from_slice(bytes);
        chunk.staged.resize(offset + size, 0);
        Ok(Slice {
            buffer: chunk.buffer.clone(),
            offset: offset as u64,
            size: size as u64,
        })
    }

    pub fn vertices(&self, bytes: &[u8]) -> Result<Slice, String> {
        let size = align(bytes.len().max(4), 4);
        let mut inner = self.inner.borrow_mut();
        let inner = &mut *inner;
        if let Some(chunk) = inner.chunks.get(inner.current)
            && let Some(recent) = inner.vertices.iter().find(|recent| {
                recent.length == bytes.len()
                    && chunk.staged[recent.offset..recent.offset + recent.length] == *bytes
            })
        {
            return Ok(Slice {
                buffer: chunk.buffer.clone(),
                offset: recent.offset as u64,
                size: size as u64,
            });
        }
        if inner.room(&self.device, self.chunk_size, size, 4, u64::MAX)? {
            inner.recent.clear();
            inner.last.fill(None);
            inner.vertices.clear();
        }
        let chunk = &mut inner.chunks[inner.current];
        let offset = align(chunk.staged.len(), 4);
        chunk.staged.resize(offset, 0);
        super::stats::staged(bytes.len());
        chunk.staged.extend_from_slice(bytes);
        chunk.staged.resize(offset + size, 0);
        if inner.vertices.len() == RECENT {
            inner.vertices.remove(0);
        }
        inner.vertices.push(Recent {
            offset,
            length: bytes.len(),
            reserved: size,
        });
        Ok(Slice {
            buffer: chunk.buffer.clone(),
            offset: offset as u64,
            size: size as u64,
        })
    }
}

impl Inner {
    fn room(
        &mut self,
        device: &wgpu::Device,
        chunk_size: u64,
        size: usize,
        alignment: usize,
        limit: u64,
    ) -> Result<bool, String> {
        let original = self.current;
        let mut changed = false;
        loop {
            let replace = match self.chunks.get(self.current) {
                Some(chunk)
                    if (align(chunk.staged.len(), alignment) + size) as u64
                        <= chunk.buffer.size().min(limit) =>
                {
                    return Ok(changed);
                }
                Some(chunk) if !chunk.staged.is_empty() || self.current + 1 < self.chunks.len() => {
                    self.current += 1;
                    changed = true;
                    continue;
                }
                found => found.is_some(),
            };
            let bytes = chunk_size.min(limit).max(size as u64);
            if bytes > device.limits().max_buffer_size.min(limit) {
                self.current = original;
                return Err(format!(
                    "a draw's {bytes} upload bytes exceed the device's {}-byte buffer limit",
                    device.limits().max_buffer_size.min(limit)
                ));
            }
            let chunk = Chunk {
                buffer: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("native upload arena"),
                    size: bytes,
                    usage: wgpu::BufferUsages::UNIFORM
                        | wgpu::BufferUsages::STORAGE
                        | wgpu::BufferUsages::VERTEX
                        | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                staged: Vec::new(),
                flushed: 0,
                held: Vec::new(),
            };
            if replace {
                self.chunks[self.current] = chunk;
            } else {
                self.chunks.push(chunk);
            }
            changed = true;
        }
    }
}


fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

