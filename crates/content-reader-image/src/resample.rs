use std::sync::OnceLock;

use crate::Rgba8Image;

fn linear(value: u8) -> f32 {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|index| {
            let encoded = index as f32 / 255.0;
            if encoded <= 0.04045 { encoded / 12.92 } else { ((encoded + 0.055) / 1.055).powf(2.4) }
        })
    })[usize::from(value)]
}

fn encoded(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let encoded = if value <= 0.003_130_8 { value * 12.92 } else { 1.055 * value.powf(1.0 / 2.4) - 0.055 };
    (encoded * 255.0).round() as u8
}

struct Taps {
    first: usize,
    weights: Vec<f32>,
}

fn taps(from: u32, to: u32) -> Vec<Taps> {
    let scale = f64::from(from) / f64::from(to);
    (0..to)
        .map(|index| {
            let (start, end) = (f64::from(index) * scale, f64::from(index + 1) * scale);
            let first = start.floor() as usize;
            let last = (end.ceil() as usize).min(from as usize);
            let weights = (first..last).map(|source| ((end.min(source as f64 + 1.0) - start.max(source as f64)) / (end - start)) as f32).collect();
            Taps { first, weights }
        })
        .collect()
}

pub fn resample<P: AsRef<[u8]>>(image: &Rgba8Image<P>, width: u32, height: u32) -> Rgba8Image {
    let source = image.pixels.as_ref();
    let (from_width, from_height) = (image.width as usize, image.height as usize);
    if (width, height) == (image.width, image.height) {
        return Rgba8Image { width, height, pixels: source.to_vec() };
    }
    let count = width as usize * height as usize;
    if count == 0 || from_width * from_height == 0 || source.len() < from_width * from_height * 4 {
        return Rgba8Image { width, height, pixels: vec![0; count * 4] };
    }
    let premultiplied: Vec<[f32; 4]> = source[..from_width * from_height * 4]
        .chunks_exact(4)
        .map(|pixel| {
            let alpha = f32::from(pixel[3]) / 255.0;
            [linear(pixel[0]) * alpha, linear(pixel[1]) * alpha, linear(pixel[2]) * alpha, alpha]
        })
        .collect();
    let across = taps(image.width, width);
    let mut rows = vec![[0.0_f32; 4]; width as usize * from_height];
    for y in 0..from_height {
        let row = &premultiplied[y * from_width..(y + 1) * from_width];
        for (x, tap) in across.iter().enumerate() {
            let out = &mut rows[y * width as usize + x];
            for (offset, weight) in tap.weights.iter().enumerate() {
                let pixel = row[tap.first + offset];
                for channel in 0..4 {
                    out[channel] += pixel[channel] * weight;
                }
            }
        }
    }
    let down = taps(image.height, height);
    let mut pixels = Vec::with_capacity(count * 4);
    for tap in &down {
        for x in 0..width as usize {
            let mut sum = [0.0_f32; 4];
            for (offset, weight) in tap.weights.iter().enumerate() {
                let pixel = rows[(tap.first + offset) * width as usize + x];
                for channel in 0..4 {
                    sum[channel] += pixel[channel] * weight;
                }
            }
            let alpha = sum[3].clamp(0.0, 1.0);
            if alpha <= 0.0 {
                pixels.extend_from_slice(&[0; 4]);
            } else {
                pixels.extend_from_slice(&[encoded(sum[0] / alpha), encoded(sum[1] / alpha), encoded(sum[2] / alpha), (alpha * 255.0).round() as u8]);
            }
        }
    }
    Rgba8Image { width, height, pixels }
}
