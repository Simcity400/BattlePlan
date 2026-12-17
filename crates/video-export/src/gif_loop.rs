use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use crate::loops::centiseconds;

pub const NEUQUANT_SAMPLE: i32 = 10;

pub struct GifLoop<W: Write> {
    encoder: gif::Encoder<W>,
    size: [u16; 2],
    fps: u32,
    colours: u32,
    dither: bool,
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

impl GifLoop<BufWriter<File>> {
    pub fn create(path: &Path, size: [u32; 2], fps: u32, colours: u32, dither: bool) -> io::Result<Self> {
        GifLoop::new(BufWriter::new(File::create(path)?), size, fps, colours, dither)
    }
}

impl<W: Write> GifLoop<W> {
    pub fn new(out: W, size: [u32; 2], fps: u32, colours: u32, dither: bool) -> io::Result<Self> {
        let side = |value: u32| u16::try_from(value).map_err(|_| invalid(format!("A GIF frame is at most 65,535 pixels a side, not {value}")));
        let size = [side(size[0])?, side(size[1])?];
        if !(2..=256).contains(&colours) {
            return Err(invalid(format!("A GIF palette holds 2 to 256 colours, not {colours}")));
        }
        let mut encoder = gif::Encoder::new(out, size[0], size[1], &[]).map_err(gif_error)?;
        encoder.set_repeat(gif::Repeat::Infinite).map_err(gif_error)?;
        Ok(GifLoop { encoder, size, fps: fps.max(1), colours, dither, index: 0 })
    }

    pub fn push_rgba(&mut self, rgba: &[u8]) -> io::Result<()> {
        let pixels = usize::from(self.size[0]) * usize::from(self.size[1]);
        if rgba.len() != pixels * 4 {
            return Err(invalid(format!("A GIF frame of {} × {} takes {} bytes of RGBA, not {}", self.size[0], self.size[1], pixels * 4, rgba.len())));
        }
        let (palette, indices) = quantize(rgba, usize::from(self.size[0]), self.colours, self.dither);
        let mut frame = gif::Frame { width: self.size[0], height: self.size[1], delay: centiseconds(self.index, self.fps), palette: Some(palette), ..gif::Frame::default() };
        frame.buffer = std::borrow::Cow::Owned(indices);
        self.encoder.write_frame(&frame).map_err(gif_error)?;
        self.index += 1;
        Ok(())
    }

    pub fn frames(&self) -> u32 {
        self.index
    }

    pub fn finish(self) -> io::Result<W> {
        self.encoder.into_inner().map_err(gif_error)
    }
}

pub fn quantize(rgba: &[u8], width: usize, colours: u32, dither: bool) -> (Vec<u8>, Vec<u8>) {
    let quant = color_quant::NeuQuant::new(NEUQUANT_SAMPLE, colours as usize, rgba);
    let palette: Vec<u8> = quant.color_map_rgb();
    if !dither {
        let indices = rgba.chunks_exact(4).map(|pixel| quant.index_of(pixel) as u8).collect();
        return (palette, indices);
    }
    let height = rgba.len() / 4 / width.max(1);
    let mut error = vec![[0.0_f32; 3]; width * height];
    let mut indices = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let at = y * width + x;
            let pixel = &rgba[at * 4..at * 4 + 4];
            let wanted: [f32; 3] = std::array::from_fn(|channel| (f32::from(pixel[channel]) + error[at][channel]).clamp(0.0, 255.0));
            let probe = [wanted[0] as u8, wanted[1] as u8, wanted[2] as u8, pixel[3]];
            let index = quant.index_of(&probe);
            indices.push(index as u8);
            let chosen = &palette[index * 3..index * 3 + 3];
            let miss: [f32; 3] = std::array::from_fn(|channel| wanted[channel] - f32::from(chosen[channel]));
            let mut spread = |dx: isize, dy: usize, share: f32| {
                let (nx, ny) = (x as isize + dx, y + dy);
                if nx >= 0 && (nx as usize) < width && ny < height {
                    let next = &mut error[ny * width + nx as usize];
                    for channel in 0..3 {
                        next[channel] += miss[channel] * share;
                    }
                }
            };
            spread(1, 0, 7.0 / 16.0);
            spread(-1, 1, 3.0 / 16.0);
            spread(0, 1, 5.0 / 16.0);
            spread(1, 1, 1.0 / 16.0);
        }
    }
    (palette, indices)
}
