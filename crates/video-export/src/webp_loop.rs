use std::io;

use webp_animation::{AnimParams, ColorMode, Encoder, EncoderOptions, EncodingConfig, EncodingType, LossyEncodingConfig};

use crate::Quality;
use crate::loops::milliseconds;

pub(crate) const TARGET_PASSES: usize = 6;
const BLOCK: usize = 8;

pub fn quality(quality: Quality) -> f32 {
    match quality {
        Quality::Standard => 60.0,
        Quality::High => 75.0,
        Quality::Maximum => 90.0,
    }
}

fn most_similar(quality: f32) -> u8 {
    let kept = (f64::from(quality) / 100.0).sqrt();
    (31.0 * (1.0 - kept) + kept + 0.5) as u8
}

struct Shown {
    rgba: Vec<u8>,
    width: usize,
    similar: u8,
}

impl Shown {
    fn show(&mut self, drawn: &[u8]) -> &[u8] {
        if self.rgba.is_empty() {
            self.rgba = drawn.to_vec();
            return &self.rgba;
        }
        let (width, stride, similar) = (self.width, self.width * 4, self.similar);
        let differs = |shown: &[u8], drawn: &[u8]| {
            shown.chunks_exact(4).zip(drawn.chunks_exact(4)).any(|(shown, drawn)| {
                shown[3] != drawn[3] || shown[..3].iter().zip(&drawn[..3]).any(|(a, b)| u32::from(a.abs_diff(*b)) * u32::from(drawn[3]) > u32::from(similar) * 255)
            })
        };
        let rows = drawn.len() / stride;
        let across = width.div_ceil(BLOCK);
        let mut changed = vec![false; across * rows.div_ceil(BLOCK)];
        let (mut left, mut right, mut top, mut bottom) = (width, 0, rows, 0);
        for (y, (shown, drawn)) in self.rgba.chunks_exact(stride).zip(drawn.chunks_exact(stride)).enumerate() {
            if shown == drawn {
                continue;
            }
            for (column, (shown, drawn)) in shown.chunks(BLOCK * 4).zip(drawn.chunks(BLOCK * 4)).enumerate() {
                if !differs(shown, drawn) {
                    continue;
                }
                changed[y / BLOCK * across + column] = true;
                for (x, _) in shown.chunks_exact(4).zip(drawn.chunks_exact(4)).enumerate().filter(|(_, (shown, drawn))| differs(shown, drawn)) {
                    left = left.min(column * BLOCK + x);
                    right = right.max(column * BLOCK + x + 1);
                }
                (top, bottom) = (top.min(y), y + 1);
            }
        }
        for y in top..bottom {
            for column in (left / BLOCK..right.div_ceil(BLOCK)).filter(|column| changed[y / BLOCK * across + column]) {
                let sent = y * stride + (column * BLOCK).max(left) * 4..y * stride + ((column + 1) * BLOCK).min(right) * 4;
                self.rgba[sent.clone()].copy_from_slice(&drawn[sent]);
            }
        }
        &self.rgba
    }
}

pub struct WebpLoop {
    encoder: Encoder,
    shown: Shown,
    size: [u32; 2],
    fps: u32,
    index: u32,
    at_ms: i32,
}

// SAFETY: libwebp's encoder and picture own the memory they point to and keep nothing for the thread that made them, and only one thread at a time has the loop.
unsafe impl Send for WebpLoop {}

fn webp_error(error: webp_animation::Error) -> io::Error {
    io::Error::other(format!("The WebP encoder refused the loop: {error:?}"))
}

impl WebpLoop {
    pub fn new(size: [u32; 2], fps: u32, quality: f32, frame_bytes: Option<usize>) -> io::Result<Self> {
        let lossy = LossyEncodingConfig { target_size: frame_bytes.unwrap_or(0), pass: if frame_bytes.is_some() { TARGET_PASSES } else { 1 }, ..LossyEncodingConfig::default() };
        let encoding = EncodingConfig { encoding_type: EncodingType::Lossy(lossy), quality, method: 4 };
        let options = EncoderOptions { anim_params: AnimParams { loop_count: 0 }, color_mode: ColorMode::Rgba, encoding_config: Some(encoding), ..EncoderOptions::default() };
        let encoder = Encoder::new_with_options((size[0], size[1]), options).map_err(webp_error)?;
        let shown = Shown { rgba: Vec::new(), width: size[0] as usize, similar: most_similar(quality) };
        Ok(WebpLoop { encoder, shown, size, fps: fps.max(1), index: 0, at_ms: 0 })
    }

    pub fn push_rgba(&mut self, rgba: &[u8]) -> io::Result<()> {
        let wanted = self.size[0] as usize * self.size[1] as usize * 4;
        if rgba.len() != wanted {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("A WebP frame of {} × {} takes {wanted} bytes of RGBA, not {}", self.size[0], self.size[1], rgba.len())));
        }
        self.encoder.add_frame(self.shown.show(rgba), self.at_ms).map_err(webp_error)?;
        self.at_ms += milliseconds(self.index, self.fps) as i32;
        self.index += 1;
        Ok(())
    }

    pub fn frames(&self) -> u32 {
        self.index
    }

    pub fn finish(self) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.finish_into(&mut bytes)?;
        Ok(bytes)
    }

    pub(crate) fn finish_into(self, output: &mut impl io::Write) -> io::Result<()> {
        let data = self.encoder.finalize(self.at_ms).map_err(webp_error)?;
        output.write_all(&data)
    }
}
