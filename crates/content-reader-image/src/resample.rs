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

#[cfg(test)]
mod tests {
    use super::resample;
    use crate::Rgba8Image;

    fn image(width: u32, height: u32, pixels: &[[u8; 4]]) -> Rgba8Image {
        assert_eq!(pixels.len(), (width * height) as usize);
        Rgba8Image { width, height, pixels: pixels.concat() }
    }

    fn pixel(image: &Rgba8Image, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * image.width + x) * 4) as usize;
        image.pixels[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn the_resampler_gives_exactly_the_asked_size_at_any_ratio_and_keeps_a_flat_colour() {
        let flat = image(82, 52, &[[200, 120, 40, 255]; 82 * 52]);
        for (width, height) in [(20, 13), (41, 26), (40, 26), (82, 52), (100, 63), (1, 1), (3, 1), (1, 7)] {
            let out = resample(&flat, width, height);
            assert_eq!((out.width, out.height, out.pixels.len()), (width, height, (width * height * 4) as usize));
            assert!(out.pixels.chunks_exact(4).all(|p| p == [200, 120, 40, 255]), "{width}x{height} keeps the colour");
        }
        let upscaled = resample(&image(1, 1, &[[9, 8, 7, 255]]), 3, 2);
        assert!(upscaled.pixels.chunks_exact(4).all(|p| p == [9, 8, 7, 255]), "one pixel fills any size");
        assert_eq!(resample(&image(2, 1, &[[1, 2, 3, 4], [5, 6, 7, 8]]), 2, 1).pixels, [1, 2, 3, 4, 5, 6, 7, 8], "the same size is the same pixels");
    }

    #[test]
    fn each_pixel_takes_the_source_area_it_covers_in_proportion() {
        let line = image(3, 1, &[[255, 255, 255, 255], [255, 255, 255, 0], [255, 255, 255, 0]]);
        let two = resample(&line, 2, 1);
        assert_eq!(pixel(&two, 0, 0)[3], 170, "the first pixel covers one and a half source pixels, two thirds of them opaque");
        assert_eq!(pixel(&two, 1, 0)[3], 0, "the second covers only transparent ones");
        let halves = image(4, 2, &[[255, 0, 0, 255], [255, 0, 0, 255], [0, 0, 255, 255], [0, 0, 255, 255], [255, 0, 0, 255], [255, 0, 0, 255], [0, 0, 255, 255], [0, 0, 255, 255]]);
        let small = resample(&halves, 2, 1);
        assert_eq!((pixel(&small, 0, 0), pixel(&small, 1, 0)), ([255, 0, 0, 255], [0, 0, 255, 255]), "a sharp edge on a pixel boundary stays sharp");
        let grey = resample(&image(2, 1, &[[0, 0, 0, 255], [255, 255, 255, 255]]), 1, 1);
        assert_eq!(pixel(&grey, 0, 0), [188, 188, 188, 255], "black and white average in linear light, not to 128");
    }

    #[test]
    fn a_transparent_edge_lowers_alpha_without_darkening_the_colour() {
        let edge = resample(&image(2, 1, &[[255, 0, 0, 255], [0, 0, 0, 0]]), 1, 1);
        assert_eq!(pixel(&edge, 0, 0), [255, 0, 0, 128]);
        let clear = resample(&image(2, 2, &[[10, 20, 30, 0]; 4]), 1, 1);
        assert_eq!(pixel(&clear, 0, 0), [0, 0, 0, 0]);
        assert_eq!(resample(&image(0, 0, &[]), 2, 1).pixels, [0; 8], "an empty source gives a transparent picture of the asked size");
    }
}
