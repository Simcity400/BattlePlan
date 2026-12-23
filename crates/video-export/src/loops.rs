use serde::{Deserialize, Serialize};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::gif_loop::GifLoop;
use crate::transport::cancelled;
use crate::webp_loop::WebpLoop;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Encoding {
    Gif { colours: u32 },
    Webp { quality: f32, frame_bytes: Option<usize> },
}

impl Encoding {
    pub fn held_bytes(self, size: [u32; 2], lanes: Lanes) -> u64 {
        match self {
            Encoding::Gif { .. } => crate::gif_loop::held_bytes(size, lanes),
            Encoding::Webp { .. } => crate::webp_loop::held_bytes(size, lanes),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lanes {
    pub(crate) lanes: usize,
    pub(crate) run: usize,
}

impl Lanes {
    pub const SMALLEST: Self = Self { lanes: 0, run: 1 };

    pub fn apart(processors: usize) -> impl Iterator<Item = Self> {
        (1..=processors.max(1)).rev().map(|lanes| Self { lanes, run: crate::webp_loop::RUN })
    }

    pub fn in_place() -> impl Iterator<Item = Self> {
        (1..=crate::webp_loop::RUN).rev().map(|run| Self { lanes: 0, run })
    }
}

struct Counted<W> {
    output: W,
    bytes: u64,
}

impl<W: Write> Write for Counted<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let written = self.output.write(data)?;
        self.bytes += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

enum Writer<W: Write> {
    Gif(GifLoop<Counted<W>>),
    Webp(Box<WebpLoop>, Counted<W>),
}

pub struct Encoder<W: Write> {
    writer: Writer<W>,
    size: [u32; 2],
}

impl<W: Write> Encoder<W> {
    pub fn new(output: W, size: [u32; 2], fps: u32, encoding: Encoding, lanes: Lanes) -> io::Result<Self> {
        let output = Counted { output, bytes: 0 };
        let writer = match encoding {
            Encoding::Gif { colours } => Writer::Gif(GifLoop::new(output, size, fps, colours, colours > crate::size_plan::SMALLEST_PALETTE, lanes)?),
            Encoding::Webp { quality, frame_bytes } => Writer::Webp(Box::new(WebpLoop::new(size, fps, quality, frame_bytes, lanes)?), output),
        };
        Ok(Self { writer, size })
    }

    pub fn push_rgba(&mut self, pixels: Arc<Vec<u8>>, stop: &AtomicBool) -> io::Result<()> {
        if stop.load(Ordering::Acquire) {
            return Err(cancelled());
        }
        match &mut self.writer {
            Writer::Gif(gif) => gif.push_rgba(pixels),
            Writer::Webp(webp, _) => webp.push_rgba(pixels),
        }
    }

    pub fn replay(&mut self, source: &mut (impl Read + Seek), from: [u32; 2], order: impl IntoIterator<Item = u32>, stop: &AtomicBool) -> io::Result<()> {
        let too_large = || io::Error::new(io::ErrorKind::InvalidInput, "The loop's frame data is too large to address");
        let bytes = u64::from(from[0]).checked_mul(u64::from(from[1])).and_then(|n| n.checked_mul(4)).ok_or_else(too_large)?;
        let frame_len = usize::try_from(bytes).map_err(|_| too_large())?;
        for index in order {
            if stop.load(Ordering::Acquire) {
                return Err(cancelled());
            }
            source.seek(SeekFrom::Start(bytes.checked_mul(u64::from(index)).ok_or_else(too_large)?))?;
            let mut pixels = vec![0; frame_len];
            source.read_exact(&mut pixels)?;
            if from != self.size {
                pixels = shrink(&pixels, from, self.size);
            }
            self.push_rgba(Arc::new(pixels), stop)?;
        }
        Ok(())
    }

    pub fn finish(self, stop: &AtomicBool) -> io::Result<u64> {
        if stop.load(Ordering::Acquire) {
            return Err(cancelled());
        }
        let mut output = match self.writer {
            Writer::Gif(gif) => gif.finish()?,
            Writer::Webp(webp, mut output) => {
                webp.finish_into(&mut output)?;
                output
            }
        };
        output.flush()?;
        Ok(output.bytes)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Seam {
    StartEqualsEnd,
    PingPong,
}

pub(crate) fn centiseconds(index: u32, fps: u32) -> u16 {
    let fps = u64::from(fps.max(1));
    let edge = |n: u64| (n * 100).div_ceil(fps);
    (edge(u64::from(index) + 1) - edge(u64::from(index))) as u16
}

pub fn milliseconds(index: u32, fps: u32) -> u32 {
    let fps = u64::from(fps.max(1));
    let edge = |n: u64| (n * 1000).div_ceil(fps);
    (edge(u64::from(index) + 1) - edge(u64::from(index))) as u32
}

pub fn sources(frames: u32, seam: Seam) -> u32 {
    match seam {
        Seam::StartEqualsEnd => frames,
        Seam::PingPong if frames % 2 == 0 => frames / 2 + 1,
        Seam::PingPong => frames.div_ceil(2),
    }
}

pub fn indices(frames: u32, seam: Seam) -> impl Iterator<Item = u32> {
    let count = sources(frames, seam);
    let last = u32::from(frames % 2 == 0);
    (0..count).chain((last..count.saturating_sub(1)).rev()).take(frames as usize)
}

pub fn order(frames: u32, seam: Seam) -> Vec<u32> {
    indices(frames, seam).collect()
}

pub fn shrink(rgba: &[u8], from: [u32; 2], to: [u32; 2]) -> Vec<u8> {
    let [fw, fh] = from.map(|side| side.max(1) as usize);
    let [tw, th] = to.map(|side| side.max(1) as usize);
    let mut out = vec![0u8; tw * th * 4];
    for y in 0..th {
        let (y0, y1) = (y * fh / th, ((y + 1) * fh).div_ceil(th).max(y * fh / th + 1));
        for x in 0..tw {
            let (x0, x1) = (x * fw / tw, ((x + 1) * fw).div_ceil(tw).max(x * fw / tw + 1));
            let mut sum = [0u32; 4];
            for sy in y0..y1.min(fh) {
                for sx in x0..x1.min(fw) {
                    let at = (sy * fw + sx) * 4;
                    for channel in 0..4 {
                        sum[channel] += u32::from(rgba[at + channel]);
                    }
                }
            }
            let count = ((y1.min(fh) - y0) * (x1.min(fw) - x0)).max(1) as u32;
            let at = (y * tw + x) * 4;
            for channel in 0..4 {
                out[at + channel] = ((sum[channel] + count / 2) / count) as u8;
            }
        }
    }
    out
}
