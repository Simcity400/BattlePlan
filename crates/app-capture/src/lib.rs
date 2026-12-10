use scene_marks::Fades;
use scene_render::{BackdropSpec, GlassTier, Renderer};
use scene_style::Tokens;
use std::path::Path;

pub mod capture;
pub mod present;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Difference {
    pub max: u8,
    pub over: u64,
}

const RASTER_NOISE: u8 = 4;
const STRAY_PIXELS: u64 = 16;
const STRAY_MAX: u8 = 24;

impl Difference {
    pub fn is_raster_noise(&self) -> bool {
        self.over <= STRAY_PIXELS && self.max <= STRAY_MAX
    }
}

impl Shot {
    pub fn write_png(&self, path: &Path) -> std::io::Result<()> {
        self.png_into(std::fs::File::create(path)?)
    }

    pub fn png_into<W: std::io::Write>(&self, out: W) -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::io::BufWriter::new(out);
        let mut e = png::Encoder::new(&mut f, self.width, self.height);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().map_err(std::io::Error::other)?;
        w.write_image_data(&self.rgba).map_err(std::io::Error::other)?;
        w.finish().map_err(std::io::Error::other)?;
        f.flush()
    }

    pub fn read_png(path: &Path) -> std::io::Result<Shot> {
        let d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path)?));
        let mut r = d.read_info().map_err(std::io::Error::other)?;
        let mut buf = vec![0; r.output_buffer_size().unwrap_or(0)];
        let info = r.next_frame(&mut buf).map_err(std::io::Error::other)?;
        buf.truncate(info.buffer_size());
        if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
            return Err(std::io::Error::other("golden is not 8-bit RGBA"));
        }
        Ok(Shot { width: info.width, height: info.height, rgba: buf })
    }

    pub fn compare(&self, other: &Shot, threshold: u8) -> Option<Difference> {
        if (self.width, self.height) != (other.width, other.height) {
            return None;
        }
        let mut max = 0u8;
        let mut over = 0u64;
        for (a, b) in self.rgba.chunks_exact(4).zip(other.rgba.chunks_exact(4)) {
            let d = (0..4).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
            max = max.max(d);
            if d > threshold {
                over += 1;
            }
        }
        Some(Difference { max, over })
    }

    pub fn compare_to_golden(&self, golden: &Shot) -> Option<Difference> {
        self.compare(golden, RASTER_NOISE)
    }

    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Result<Shot, String> {
        let inside = |at: u32, len: u32, max: u32| len > 0 && at.checked_add(len).is_some_and(|end| end <= max);
        if !inside(x, w, self.width) || !inside(y, h, self.height) {
            return Err(format!("crop {x},{y},{w},{h} is not inside the {}x{} picture", self.width, self.height));
        }
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for row in y..y + h {
            let a = ((row * self.width + x) * 4) as usize;
            rgba.extend_from_slice(&self.rgba[a..a + (w * 4) as usize]);
        }
        Ok(Shot { width: w, height: h, rgba })
    }
}

pub struct Look {
    pub backdrop: BackdropSpec,
    pub tier: GlassTier,
    pub text_gamma: (f32, f32),
    pub glass: scene_style::LiquidGlass,
}

impl Look {
    pub fn dress(&self, renderer: &mut Renderer) {
        renderer.set_backdrop(self.backdrop.clone());
        renderer.set_tier(self.tier);
        renderer.set_text_gamma(self.text_gamma.0, self.text_gamma.1);
        renderer.set_faces(&self.glass);
    }
}

pub fn ctx_revision(mode: scene_style::Mode, scale: f32) -> u64 {
    scene_marks::Key::of(("widget-ctx", mode, scale.to_bits())).0
}

pub fn text_gamma() -> (f32, f32) {
    (scene_render::TEXT_GAMMA[0], scene_render::TEXT_GAMMA[1])
}

pub fn fades(tokens: &Tokens, interval: f32) -> Fades {
    if interval >= 1.0 / 60.0 {
        Fades { enter: tokens.motion.enter.seconds().min(interval), exit: tokens.motion.exit.seconds().min(interval) }
    } else {
        Fades::NONE
    }
}

pub fn look(tokens: &Tokens) -> Look {
    Look { backdrop: BackdropSpec::ambient(&tokens.backdrop(), tokens.glass_saturation), tier: GlassTier::Full, text_gamma: text_gamma(), glass: tokens.lens }
}
