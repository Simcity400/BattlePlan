use std::io;
use std::sync::Arc;

use webp_animation::{AnimParams, ColorMode, Encoder, EncoderOptions, EncodingConfig, EncodingType, LossyEncodingConfig};

use crate::Quality;
use crate::in_order::{InOrder, QUEUED};
use crate::loops::{Lanes, milliseconds};

pub(crate) const TARGET_PASSES: usize = 6;
const BLOCK: usize = 8;
pub(crate) const RUN: usize = 4;
const WORKING: usize = 24;
const LONGEST_MS: u32 = (1 << 24) - 1;
const ALPHA: u8 = 0x10;
const VP8X_FLAGS: usize = 8;
const ANMF_DURATION: usize = 8 + 12;

pub fn quality(quality: Quality) -> f32 {
    match quality {
        Quality::Standard => 60.0,
        Quality::High => 75.0,
        Quality::Maximum => 90.0,
    }
}

pub(crate) fn held_bytes(size: [u32; 2], Lanes { lanes, run }: Lanes) -> u64 {
    let frames = if lanes == 0 { run } else { run * (lanes + QUEUED + 1) + 1 };
    u64::from(size[0]) * u64::from(size[1]) * (4 * frames + WORKING * lanes.max(1)) as u64
}

#[derive(Default)]
struct Run {
    before: Option<Arc<Vec<u8>>>,
    frames: Vec<Arc<Vec<u8>>>,
}

struct Chunks {
    canvas: Vec<u8>,
    animation: Vec<u8>,
    frames: Vec<Vec<u8>>,
}

#[derive(Clone)]
struct Encoding {
    size: [u32; 2],
    real: EncodingConfig,
}

pub struct WebpLoop {
    lanes: InOrder<Run, Chunks>,
    held: Lanes,
    run: Run,
    encoding: Encoding,
    fps: u32,
    index: u32,
    shown: Shown,
    shown_ms: Vec<u32>,
    made: Vec<Chunks>,
}

fn webp_error(error: webp_animation::Error) -> io::Error {
    io::Error::other(format!("The WebP encoder refused the loop: {error:?}"))
}

fn malformed() -> io::Error {
    io::Error::other("The WebP encoder wrote a frame that could not be read back")
}

fn most_similar(quality: f32) -> u8 {
    let kept = (f64::from(quality) / 100.0).powf(0.5);
    (31.0 * (1.0 - kept) + kept + 0.5) as u8
}

struct Shown {
    rgba: Option<Arc<Vec<u8>>>,
    width: usize,
    similar: u8,
}

impl Shown {
    fn show(&mut self, drawn: Arc<Vec<u8>>) -> bool {
        let Some(held) = &mut self.rgba else {
            self.rgba = Some(drawn);
            return true;
        };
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
        for (y, (shown, drawn)) in held.chunks_exact(stride).zip(drawn.chunks_exact(stride)).enumerate() {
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
        if top >= bottom {
            return false;
        }
        let shown = Arc::make_mut(held);
        for y in top..bottom {
            for column in (left / BLOCK..right.div_ceil(BLOCK)).filter(|column| changed[y / BLOCK * across + column]) {
                let sent = y * stride + (column * BLOCK).max(left) * 4..y * stride + ((column + 1) * BLOCK).min(right) * 4;
                shown[sent.clone()].copy_from_slice(&drawn[sent]);
            }
        }
        true
    }
}

fn passing() -> EncodingConfig {
    EncodingConfig { encoding_type: EncodingType::Lossy(LossyEncodingConfig { segments: 1, pass: 1, ..LossyEncodingConfig::default() }), quality: 0.0, method: 4 }
}

impl Encoding {
    fn encoder(&self) -> io::Result<Encoder> {
        let options = EncoderOptions { anim_params: AnimParams { loop_count: 0 }, color_mode: ColorMode::Rgba, encoding_config: Some(self.real.clone()), ..EncoderOptions::default() };
        Encoder::new_with_options((self.size[0], self.size[1]), options).map_err(webp_error)
    }

    fn make(&self, run: &Run) -> io::Result<Chunks> {
        let mut encoder = self.encoder()?;
        let mut at = 0;
        if let Some(before) = &run.before {
            encoder.set_default_encoding_config(passing()).map_err(webp_error)?;
            encoder.add_frame(before, at).map_err(webp_error)?;
            encoder.set_default_encoding_config(self.real.clone()).map_err(webp_error)?;
            at += 1;
        }
        let first = at as usize;
        for frame in &run.frames {
            encoder.add_frame(frame, at).map_err(webp_error)?;
            at += 1;
        }
        if let (None, [only]) = (&run.before, run.frames.as_slice()) {
            let mut after = only.to_vec();
            after.iter_mut().take(3).for_each(|channel| *channel = channel.wrapping_add(128));
            encoder.set_default_encoding_config(passing()).map_err(webp_error)?;
            encoder.add_frame(&after, at).map_err(webp_error)?;
            at += 1;
        }
        let file = encoder.finalize(at).map_err(webp_error)?;
        Chunks::read(&file, at as usize, first..first + run.frames.len())
    }
}

impl Chunks {
    fn read(file: &[u8], written: usize, wanted: std::ops::Range<usize>) -> io::Result<Self> {
        let (mut canvas, mut animation, mut frames) = (None, None, Vec::new());
        let mut rest = file.get(12..).ok_or_else(malformed)?;
        while !rest.is_empty() {
            let size = rest.get(4..8).map(|size| u32::from_le_bytes([size[0], size[1], size[2], size[3]]) as usize).ok_or_else(malformed)?;
            let (chunk, after) = rest.split_at_checked(8 + size.next_multiple_of(2)).ok_or_else(malformed)?;
            match &chunk[..4] {
                b"VP8X" => canvas = Some(chunk),
                b"ANIM" => animation = Some(chunk),
                b"ANMF" => frames.push(chunk),
                _ => return Err(malformed()),
            }
            rest = after;
        }
        match (canvas, animation) {
            (Some(canvas), Some(animation)) if frames.len() == written => Ok(Self { canvas: canvas.to_vec(), animation: animation.to_vec(), frames: frames[wanted].iter().map(|frame| frame.to_vec()).collect() }),
            _ => Err(malformed()),
        }
    }
}

impl WebpLoop {
    pub fn new(size: [u32; 2], fps: u32, quality: f32, frame_bytes: Option<usize>, held: Lanes) -> io::Result<Self> {
        let lossy = LossyEncodingConfig { target_size: frame_bytes.unwrap_or(0), pass: if frame_bytes.is_some() { TARGET_PASSES } else { 1 }, ..LossyEncodingConfig::default() };
        let encoding = Encoding { size, real: EncodingConfig { encoding_type: EncodingType::Lossy(lossy), quality, method: 4 } };
        encoding.encoder()?;
        let own = encoding.clone();
        let lanes = InOrder::new("webp frame", held.lanes, move |run: Run| own.make(&run))?;
        Ok(WebpLoop { lanes, held, run: Run::default(), encoding, fps: fps.max(1), index: 0, shown: Shown { rgba: None, width: size[0] as usize, similar: most_similar(quality) }, shown_ms: Vec::new(), made: Vec::new() })
    }

    pub fn push_rgba(&mut self, rgba: Arc<Vec<u8>>) -> io::Result<()> {
        let [width, height] = self.encoding.size;
        let wanted = width as usize * height as usize * 4;
        if rgba.len() != wanted {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("A WebP frame of {width} × {height} takes {wanted} bytes of RGBA, not {}", rgba.len())));
        }
        if rgba.chunks_exact(4).any(|pixel| pixel[3] != u8::MAX) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "A WebP loop takes opaque frames"));
        }
        let lasts = milliseconds(self.index, self.fps);
        self.index += 1;
        let before = self.shown.rgba.clone();
        let whole = !self.shown.show(rgba);
        if whole && let Some(ms) = self.shown_ms.last_mut() {
            let together = ms.saturating_add(lasts);
            if together <= LONGEST_MS {
                *ms = together;
                return Ok(());
            }
        }
        if whole || self.run.frames.len() == self.held.run {
            self.start_run()?;
        }
        if self.run.frames.is_empty() {
            self.run.before = before.filter(|_| !whole);
        }
        self.run.frames.extend(self.shown.rgba.clone());
        self.shown_ms.push(lasts);
        if self.held.lanes == 0 && self.run.frames.len() == self.held.run {
            self.start_run()?;
        }
        Ok(())
    }

    fn start_run(&mut self) -> io::Result<()> {
        if self.run.frames.is_empty() {
            return Ok(());
        }
        let made = &mut self.made;
        self.lanes.push(std::mem::take(&mut self.run), |chunks| {
            made.push(chunks);
            Ok(())
        })
    }

    pub fn frames(&self) -> u32 {
        self.index
    }

    pub(crate) fn finish_into(mut self, output: &mut impl io::Write) -> io::Result<()> {
        if self.shown_ms.len() > 1 {
            self.start_run()?;
        }
        let WebpLoop { lanes, encoding, shown, shown_ms, mut made, .. } = self;
        if let (Some(only), [ms]) = (&shown.rgba, shown_ms.as_slice()) {
            drop(lanes);
            let mut encoder = encoding.encoder()?;
            encoder.add_frame(only, 0).map_err(webp_error)?;
            return output.write_all(&encoder.finalize(*ms as i32).map_err(webp_error)?);
        }
        lanes.finish(|chunks| {
            made.push(chunks);
            Ok(())
        })?;
        let alpha = made.iter().fold(0, |flags, chunks| flags | chunks.canvas[VP8X_FLAGS] & ALPHA);
        let Some(first) = made.first_mut() else { return Err(webp_error(webp_animation::Error::NoFramesAdded)) };
        first.canvas[VP8X_FLAGS] |= alpha;
        let mut head = [std::mem::take(&mut first.canvas), std::mem::take(&mut first.animation)].concat();
        let bytes = 4 + head.len() + made.iter().flat_map(|chunks| &chunks.frames).map(Vec::len).sum::<usize>();
        let bytes = u32::try_from(bytes).map_err(|_| io::Error::other("A WebP file holds at most 4 GB"))?;
        head.splice(0..0, [&b"RIFF"[..], &bytes.to_le_bytes(), b"WEBP"].concat());
        output.write_all(&head)?;
        for (frame, ms) in made.iter_mut().flat_map(|chunks| &mut chunks.frames).zip(shown_ms) {
            frame[ANMF_DURATION..ANMF_DURATION + 3].copy_from_slice(&ms.to_le_bytes()[..3]);
            output.write_all(frame)?;
        }
        Ok(())
    }
}
