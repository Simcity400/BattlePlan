use std::io::{self, Write};
use std::sync::Arc;

use crate::in_order::{InOrder, QUEUED};
use crate::loops::{Lanes, centiseconds};

pub(crate) const NEUQUANT_SAMPLE: i32 = 10;

pub(crate) fn held_bytes(size: [u32; 2], Lanes { lanes, .. }: Lanes) -> u64 {
    let frames = if lanes == 0 { 0 } else { lanes + QUEUED };
    u64::from(size[0]) * u64::from(size[1]) * (4 * frames + 4 * lanes.max(1)) as u64
}

struct Job {
    rgba: Arc<Vec<u8>>,
    delay: u16,
}

pub struct GifLoop<W: Write> {
    encoder: gif::Encoder<W>,
    lanes: InOrder<Job, gif::Frame<'static>>,
    size: [u16; 2],
    fps: u32,
    index: u32,
}

fn invalid(why: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, why.into())
}

fn gif_error(error: gif::EncodingError) -> io::Error {
    match error {
        gif::EncodingError::Io(error) => error,
        other => io::Error::other(other.to_string()),
    }
}

impl<W: Write> GifLoop<W> {
    pub fn new(out: W, size: [u32; 2], fps: u32, colours: u32, dither: bool, lanes: Lanes) -> io::Result<Self> {
        let side = |value: u32| u16::try_from(value).map_err(|_| invalid(format!("A GIF frame is at most 65,535 pixels a side, not {value}")));
        let size = [side(size[0])?, side(size[1])?];
        if !(2..=256).contains(&colours) {
            return Err(invalid(format!("A GIF palette holds 2 to 256 colours, not {colours}")));
        }
        let mut encoder = gif::Encoder::new(out, size[0], size[1], &[]).map_err(gif_error)?;
        encoder.set_repeat(gif::Repeat::Infinite).map_err(gif_error)?;
        let lanes = InOrder::new("gif frame", lanes.lanes, move |job: Job| {
            let (palette, indices) = quantize(&job.rgba, usize::from(size[0]), colours, dither);
            let mut frame = gif::Frame { width: size[0], height: size[1], delay: job.delay, palette: Some(palette), buffer: indices.into(), ..gif::Frame::default() };
            frame.make_lzw_pre_encoded();
            Ok(frame)
        })?;
        Ok(GifLoop { encoder, lanes, size, fps: fps.max(1), index: 0 })
    }

    pub fn push_rgba(&mut self, rgba: Arc<Vec<u8>>) -> io::Result<()> {
        let pixels = usize::from(self.size[0]) * usize::from(self.size[1]);
        if rgba.len() != pixels * 4 {
            return Err(invalid(format!("A GIF frame of {} × {} takes {} bytes of RGBA, not {}", self.size[0], self.size[1], pixels * 4, rgba.len())));
        }
        let delay = centiseconds(self.index, self.fps);
        self.index += 1;
        let encoder = &mut self.encoder;
        self.lanes.push(Job { rgba, delay }, |frame| encoder.write_lzw_pre_encoded_frame(&frame).map_err(gif_error))
    }

    pub fn frames(&self) -> u32 {
        self.index
    }

    pub fn finish(self) -> io::Result<W> {
        let GifLoop { mut encoder, lanes, .. } = self;
        lanes.finish(|frame| encoder.write_lzw_pre_encoded_frame(&frame).map_err(gif_error))?;
        encoder.into_inner().map_err(gif_error)
    }
}

pub(crate) fn quantize(rgba: &[u8], width: usize, colours: u32, dither: bool) -> (Vec<u8>, Vec<u8>) {
    let quant = color_quant::NeuQuant::new(NEUQUANT_SAMPLE, colours as usize, rgba);
    let palette: Vec<u8> = quant.color_map_rgb();
    if !dither {
        let indices = rgba.chunks_exact(4).map(|pixel| quant.index_of(pixel) as u8).collect();
        return (palette, indices);
    }
    let height = rgba.len() / 4 / width.max(1);
    let mut here = vec![[0.0_f32; 3]; width];
    let mut below = vec![[0.0_f32; 3]; width];
    let mut indices = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let at = y * width + x;
            let pixel = &rgba[at * 4..at * 4 + 4];
            let wanted: [f32; 3] = std::array::from_fn(|channel| (f32::from(pixel[channel]) + here[x][channel]).clamp(0.0, 255.0));
            let probe = [wanted[0] as u8, wanted[1] as u8, wanted[2] as u8, pixel[3]];
            let index = quant.index_of(&probe);
            indices.push(index as u8);
            let chosen = &palette[index * 3..index * 3 + 3];
            let miss: [f32; 3] = std::array::from_fn(|channel| wanted[channel] - f32::from(chosen[channel]));
            let spread = |row: &mut [[f32; 3]], at: usize, share: f32| {
                if let Some(next) = row.get_mut(at) {
                    for channel in 0..3 {
                        next[channel] += miss[channel] * share;
                    }
                }
            };
            spread(&mut here, x + 1, 7.0 / 16.0);
            spread(&mut below, x.wrapping_sub(1), 3.0 / 16.0);
            spread(&mut below, x, 5.0 / 16.0);
            spread(&mut below, x + 1, 1.0 / 16.0);
        }
        std::mem::swap(&mut here, &mut below);
        below.fill([0.0; 3]);
    }
    (palette, indices)
}
