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

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(width: u32, height: u32, shift: u8) -> Vec<u8> {
        (0..width * height).flat_map(|at| [((at % width) * 255 / width) as u8, ((at / width) * 255 / height) as u8, shift, 255]).collect()
    }

    fn written(colours: u32, dither: bool, frames: u32, fps: u32) -> Vec<u8> {
        let mut gif = GifLoop::new(Vec::new(), [48, 32], fps, colours, dither).unwrap();
        for at in 0..frames {
            gif.push_rgba(&gradient(48, 32, (at * 40) as u8)).unwrap();
        }
        assert_eq!(gif.frames(), frames);
        gif.finish().unwrap()
    }

    fn read(bytes: &[u8]) -> Vec<(u16, usize)> {
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::Indexed);
        let mut decoder = options.read_info(bytes).unwrap();
        let mut frames = Vec::new();
        while let Some(frame) = decoder.read_next_frame().unwrap() {
            frames.push((frame.delay, frame.palette.as_ref().map_or(0, |palette| palette.len() / 3)));
        }
        frames
    }

    #[test]
    fn a_gif_loop_writes_its_delays_in_hundredths_and_loops_forever() {
        let frames = read(&written(64, true, 6, 15));
        assert_eq!(frames.iter().map(|(delay, _)| *delay).collect::<Vec<_>>(), [7, 7, 6, 7, 7, 6], "15 fps alternates 7, 7, 6");
        let bytes = written(64, false, 2, 10);
        assert!(bytes.windows(11).any(|window| window == b"NETSCAPE2.0"), "the loop repeats");
    }

    #[test]
    fn the_palette_holds_the_quality_s_colours_and_halving_it_makes_a_smaller_file() {
        for colours in [128, 64, 16] {
            assert!(read(&written(colours, true, 2, 15)).iter().all(|(_, held)| *held <= colours as usize && *held > 0), "{colours}");
        }
        assert!(written(16, false, 4, 15).len() < written(128, true, 4, 15).len(), "the smallest palette, undithered, is the smallest file");
    }

    #[test]
    fn a_frame_of_the_wrong_size_or_a_palette_outside_2_to_256_is_refused_by_name() {
        let mut gif = GifLoop::new(Vec::new(), [4, 4], 15, 16, false).unwrap();
        assert!(gif.push_rgba(&[0; 12]).unwrap_err().to_string().contains("takes 64 bytes"));
        assert!(GifLoop::new(Vec::new(), [4, 4], 15, 512, false).err().unwrap().to_string().contains("2 to 256"));
    }
}
