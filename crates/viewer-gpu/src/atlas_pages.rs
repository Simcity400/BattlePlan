
use std::{
    io,
    sync::atomic::{AtomicU32, Ordering},
};

use wgpu;

static DEVICE_LIMIT: AtomicU32 = AtomicU32::new(0);

pub(crate) fn record_device_limit(limit: u32) {
    DEVICE_LIMIT.store(limit, Ordering::Relaxed);
}

pub fn page_limit() -> u32 {
    let default = wgpu::Limits::default().max_texture_dimension_2d;
    match DEVICE_LIMIT.load(Ordering::Relaxed) {
        0 => default,
        device => device.min(default),
    }
}

const SIDE_CELLS: u32 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellPages {
    pub cell: [u32; 2],
    pub columns: u32,
    pub rows: u32,
}

impl CellPages {
    pub fn plan(cell: [u32; 2], limit: u32, what: &str) -> io::Result<Self> {
        if cell[0] == 0 || cell[1] == 0 || cell[0] > limit || cell[1] > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "{what}: a {} x {} cell does not fit a {limit} px texture",
                    cell[0], cell[1]
                ),
            ));
        }
        Ok(Self {
            cell,
            columns: (limit / cell[0]).clamp(1, SIDE_CELLS),
            rows: (limit / cell[1]).clamp(1, SIDE_CELLS),
        })
    }

    pub(crate) fn cells_per_page(&self) -> u32 {
        self.columns * self.rows
    }

    pub fn page_size(&self) -> [u32; 2] {
        [self.columns * self.cell[0], self.rows * self.cell[1]]
    }

    pub fn page_bytes(&self) -> usize {
        let [width, height] = self.page_size();
        width as usize * height as usize * 4
    }


    pub fn locate(&self, index: u32) -> (u32, [u32; 2]) {
        let page = index / self.cells_per_page();
        let within = index % self.cells_per_page();
        (
            page,
            [
                within % self.columns * self.cell[0],
                within / self.columns * self.cell[1],
            ],
        )
    }

    pub fn uv(&self, index: u32) -> (u32, [f32; 4]) {
        let (page, [x, y]) = self.locate(index);
        let [width, height] = self.page_size().map(|side| side as f32);
        (
            page,
            [
                x as f32 / width,
                y as f32 / height,
                (x + self.cell[0]) as f32 / width,
                (y + self.cell[1]) as f32 / height,
            ],
        )
    }

    pub fn cell_at(&self, page: u32, uv: [f32; 4]) -> Option<u32> {
        let [width, height] = self.page_size().map(|side| side as f32);
        let column = (uv[0] * width / self.cell[0] as f32).round() as u32;
        let row = (uv[1] * height / self.cell[1] as f32).round() as u32;
        (column < self.columns && row < self.rows).then(|| {
            page.saturating_mul(self.cells_per_page())
                .saturating_add(row * self.columns + column)
        })
    }

    pub fn blit(&self, page: &mut [u8], at: [u32; 2], pixels: &[u8]) {
        let page_width = self.page_size()[0] as usize;
        let row_bytes = self.cell[0] as usize * 4;
        for row in 0..self.cell[1] as usize {
            let from = row * row_bytes;
            let to = ((at[1] as usize + row) * page_width + at[0] as usize) * 4;
            page[to..to + row_bytes].copy_from_slice(&pixels[from..from + row_bytes]);
        }
    }
}
