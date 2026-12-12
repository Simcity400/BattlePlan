use serde::{Deserialize, Serialize};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::gif_loop::GifLoop;
use crate::transport::cancelled;
use crate::webp_loop::WebpLoop;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Encoding {
    Gif { colours: u32 },
    Webp { quality: f32, frame_bytes: Option<usize> },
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
    pub fn new(output: W, size: [u32; 2], fps: u32, encoding: Encoding) -> io::Result<Self> {
        let output = Counted { output, bytes: 0 };
        let writer = match encoding {
            Encoding::Gif { colours } => Writer::Gif(GifLoop::new(output, size, fps, colours, colours > crate::size_plan::SMALLEST_PALETTE)?),
            Encoding::Webp { quality, frame_bytes } => Writer::Webp(Box::new(WebpLoop::new(size, fps, quality, frame_bytes)?), output),
        };
        Ok(Self { writer, size })
    }

    pub fn push_rgba(&mut self, pixels: &[u8], stop: &AtomicBool) -> io::Result<()> {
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
        let mut pixels = Vec::new();
        for index in order {
            if stop.load(Ordering::Acquire) {
                return Err(cancelled());
            }
            source.seek(SeekFrom::Start(bytes.checked_mul(u64::from(index)).ok_or_else(too_large)?))?;
            pixels.resize(frame_len, 0);
            source.read_exact(&mut pixels)?;
            if from == self.size {
                self.push_rgba(&pixels, stop)?;
            } else {
                self.push_rgba(&shrink(&pixels, from, self.size), stop)?;
            }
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

pub fn centiseconds(index: u32, fps: u32) -> u16 {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_encoding_consumes_frames_as_they_arrive_and_stops_between_frames() {
        let stop = AtomicBool::new(false);
        let pixels = [120, 10, 180, 255].repeat(32 * 24);
        let mut output = Vec::new();
        let mut gif = Encoder::new(&mut output, [32, 24], 15, Encoding::Gif { colours: 16 }).unwrap();
        gif.push_rgba(&pixels, &stop).unwrap();
        drop(gif);
        let mut first = gif::DecodeOptions::new().read_info(output.as_slice()).unwrap();
        assert!(first.read_next_frame().unwrap().is_some(), "the GIF writer receives its first image before the next frame is rendered");
        let mut source = io::Cursor::new([pixels.as_slice(), &[20, 40, 180, 255].repeat(32 * 24), &[240, 50, 50, 255].repeat(32 * 24)].concat());
        for encoding in [Encoding::Gif { colours: 16 }, Encoding::Webp { quality: 75.0, frame_bytes: None }] {
            stop.store(false, Ordering::Release);
            let mut output = Vec::new();
            let mut retry = Encoder::new(&mut output, [16, 12], 15, encoding).unwrap();
            retry.replay(&mut source, [32, 24], indices(4, Seam::PingPong), &stop).unwrap();
            let bytes = retry.finish(&stop).unwrap();
            assert_eq!(bytes, output.len() as u64);
            let mut sample = Encoder::new(io::sink(), [16, 12], 15, encoding).unwrap();
            sample.replay(&mut source, [32, 24], indices(4, Seam::PingPong), &stop).unwrap();
            assert_eq!(sample.finish(&stop).unwrap(), bytes);
            if matches!(encoding, Encoding::Gif { .. }) {
                let mut options = gif::DecodeOptions::new();
                options.set_color_output(gif::ColorOutput::RGBA);
                let mut decoder = options.read_info(output.as_slice()).unwrap();
                let mut red = Vec::new();
                while let Some(frame) = decoder.read_next_frame().unwrap() {
                    assert_eq!((frame.width, frame.height), (16, 12));
                    red.push(frame.buffer[0]);
                }
                assert_eq!(red.len(), 4);
                assert!(red[1] < red[0] && red[0] < red[2] && red[1] == red[3], "{red:?}");
            }
            let mut writer = Encoder::new(io::sink(), [32, 24], 15, encoding).unwrap();
            writer.push_rgba(&pixels, &stop).unwrap();
            stop.store(true, Ordering::Release);
            let position = source.position();
            assert_eq!(writer.replay(&mut source, [32, 24], [0], &stop).unwrap_err().kind(), io::ErrorKind::Interrupted);
            assert_eq!(source.position(), position);
            assert_eq!(writer.push_rgba(&pixels, &stop).unwrap_err().kind(), io::ErrorKind::Interrupted);
            assert_eq!(writer.finish(&stop).unwrap_err().kind(), io::ErrorKind::Interrupted);
        }
    }

    #[test]
    fn gif_delays_count_hundredths_and_add_up_to_the_loop_s_length() {
        assert_eq!((0..6).map(|at| centiseconds(at, 15)).collect::<Vec<_>>(), [7, 7, 6, 7, 7, 6], "15 fps alternates 7, 7, 6");
        assert_eq!((0..2).map(|at| centiseconds(at, 10)).collect::<Vec<_>>(), [10, 10]);
        assert_eq!((0..90).map(|at| u32::from(centiseconds(at, 15))).sum::<u32>(), 600, "90 frames at 15 fps are exactly 6 s");
        assert_eq!((0..25).map(|at| milliseconds(at, 25)).sum::<u32>(), 1000);
    }

    #[test]
    fn a_loop_frame_shrinks_to_the_next_size_by_averaging_and_keeps_a_flat_colour() {
        let flat: Vec<u8> = [12, 200, 90, 255].repeat(960 * 540);
        let small = shrink(&flat, [960, 540], [640, 360]);
        assert_eq!(small.len(), 640 * 360 * 4);
        assert!(small.chunks_exact(4).all(|pixel| pixel == [12, 200, 90, 255]));
        let halves: Vec<u8> = (0..4u32).flat_map(|at| if at % 2 == 0 { [0, 0, 0, 255] } else { [200, 200, 200, 255] }).collect();
        assert_eq!(shrink(&halves, [2, 2], [1, 1]), [100, 100, 100, 255], "a 2 x 2 block averages to one pixel");
    }

    #[test]
    fn ping_pong_plays_forward_then_back_to_the_start_in_the_loop_s_own_length() {
        assert_eq!(order(5, Seam::StartEqualsEnd), [0, 1, 2, 3, 4]);
        assert_eq!(order(8, Seam::PingPong), [0, 1, 2, 3, 4, 3, 2, 1], "each way takes half and the seam does not repeat the first frame");
        assert_eq!(sources(8, Seam::PingPong), 5);
        assert_eq!(order(7, Seam::PingPong), [0, 1, 2, 3, 2, 1, 0]);
        assert_eq!(order(90, Seam::PingPong).len(), 90, "Length is the whole loop");
    }
}
