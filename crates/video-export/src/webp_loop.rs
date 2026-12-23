use std::io;

use webp_animation::{AnimParams, ColorMode, Encoder, EncoderOptions, EncodingConfig, EncodingType, LossyEncodingConfig};

use crate::Quality;
use crate::loops::milliseconds;

pub(crate) const TARGET_PASSES: usize = 6;

pub fn quality(quality: Quality) -> f32 {
    match quality {
        Quality::Standard => 60.0,
        Quality::High => 75.0,
        Quality::Maximum => 90.0,
    }
}

pub struct WebpLoop {
    encoder: Encoder,
    size: [u32; 2],
    fps: u32,
    index: u32,
    at_ms: i32,
}

fn webp_error(error: webp_animation::Error) -> io::Error {
    io::Error::other(format!("The WebP encoder refused the loop: {error:?}"))
}

impl WebpLoop {
    pub fn new(size: [u32; 2], fps: u32, quality: f32, frame_bytes: Option<usize>) -> io::Result<Self> {
        let lossy = LossyEncodingConfig { target_size: frame_bytes.unwrap_or(0), pass: if frame_bytes.is_some() { TARGET_PASSES } else { 1 }, ..LossyEncodingConfig::default() };
        let encoding = EncodingConfig { encoding_type: EncodingType::Lossy(lossy), quality, method: 4 };
        let options = EncoderOptions { anim_params: AnimParams { loop_count: 0 }, color_mode: ColorMode::Rgba, encoding_config: Some(encoding), ..EncoderOptions::default() };
        let encoder = Encoder::new_with_options((size[0], size[1]), options).map_err(webp_error)?;
        Ok(WebpLoop { encoder, size, fps: fps.max(1), index: 0, at_ms: 0 })
    }

    pub fn push_rgba(&mut self, rgba: &[u8]) -> io::Result<()> {
        let wanted = self.size[0] as usize * self.size[1] as usize * 4;
        if rgba.len() != wanted {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("A WebP frame of {} × {} takes {wanted} bytes of RGBA, not {}", self.size[0], self.size[1], rgba.len())));
        }
        self.encoder.add_frame(rgba, self.at_ms).map_err(webp_error)?;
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
