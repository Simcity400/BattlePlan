use std::io;

use webp_animation::{AnimParams, ColorMode, Encoder, EncoderOptions, EncodingConfig, EncodingType, LossyEncodingConfig};

use crate::Quality;
use crate::loops::milliseconds;

pub const TARGET_PASSES: usize = 6;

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

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: u32, height: u32, shift: u32) -> Vec<u8> {
        let noise = |at: u32| (at.wrapping_add(shift.wrapping_mul(7919)).wrapping_mul(2_654_435_761) >> 24) as u8;
        (0..width * height).flat_map(|at| [((at % width + shift) * 255 / width) as u8 ^ noise(at), ((at / width) * 255 / height) as u8 ^ noise(at.wrapping_add(1)), noise(at.wrapping_add(2)), 255]).collect()
    }

    fn encoded(frames: u32, fps: u32, frame_bytes: Option<usize>) -> Vec<u8> {
        let mut webp = WebpLoop::new([64, 48], fps, quality(Quality::High), frame_bytes).unwrap();
        for at in 0..frames {
            webp.push_rgba(&frame(64, 48, at)).unwrap();
        }
        assert_eq!(webp.frames(), frames);
        webp.finish().unwrap()
    }

    #[test]
    fn a_webp_loop_round_trips_its_frame_count_and_delays() {
        let bytes = encoded(6, 15, None);
        let decoded: Vec<i32> = webp_animation::Decoder::new(&bytes).unwrap().into_iter().map(|frame| frame.timestamp()).collect();
        assert_eq!(decoded.len(), 6, "every frame is kept");
        let delays: Vec<i32> = decoded.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(delays.iter().all(|delay| (66..=67).contains(delay)), "15 fps frames last 66 or 67 ms: {delays:?}");
    }

    #[test]
    fn a_webp_loop_keeps_its_per_frame_byte_budget() {
        let unbounded = encoded(4, 15, None).len();
        let budget = unbounded / 4 / 3;
        let bytes = encoded(4, 15, Some(budget));
        assert!(bytes.len() <= 4 * budget * 11 / 10 + 400, "four frames at {budget} bytes each, plus the container: {} (unbounded {unbounded})", bytes.len());
        assert!(bytes.len() < encoded(4, 15, Some(budget * 2)).len(), "a smaller budget is a smaller file");
    }
}
