use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ColorSignal {
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
    pub full_range: bool,
}

impl ColorSignal {
    pub const BT709_LIMITED: Self = Self { primaries: 1, transfer: 1, matrix: 1, full_range: false };

    pub fn describe(self) -> String {
        let name = |code: u8| match code {
            1 => "BT.709".to_owned(),
            2 => "unspecified".to_owned(),
            5 | 6 => "BT.601".to_owned(),
            9 => "BT.2020".to_owned(),
            other => format!("code {other}"),
        };
        format!(
            "primaries {}, transfer {}, matrix {}, {} range",
            name(self.primaries),
            name(self.transfer),
            name(self.matrix),
            if self.full_range { "full" } else { "limited" }
        )
    }
}

pub fn rgb_to_y_bt709(r: u8, g: u8, b: u8) -> u8 {
    let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
    (16 + ((11_966 * r + 40_254 * g + 4_064 * b + 32_768) >> 16)).clamp(16, 235) as u8
}

pub fn rgb_to_cbcr_bt709(r: i32, g: i32, b: i32) -> (u8, u8) {
    let cb = 128 + ((-6_596 * r - 22_179 * g + 28_775 * b + 32_768) >> 16);
    let cr = 128 + ((28_775 * r - 26_149 * g - 2_626 * b + 32_768) >> 16);
    (cb.clamp(16, 240) as u8, cr.clamp(16, 240) as u8)
}

pub fn ycbcr_to_rgb_bt709(y: u8, cb: u8, cr: u8) -> [u8; 3] {
    let y = (f64::from(y) - 16.0) * 255.0 / 219.0;
    let cb = (f64::from(cb) - 128.0) * 255.0 / 224.0;
    let cr = (f64::from(cr) - 128.0) * 255.0 / 224.0;
    let r = y + 1.5748 * cr;
    let g = y - 0.187_324 * cb - 0.468_124 * cr;
    let b = y + 1.8556 * cb;
    [r, g, b].map(|v| v.round().clamp(0.0, 255.0) as u8)
}

pub fn rgba_to_nv12_bt709(rgba: &[u8], width: usize, height: usize, out: &mut Vec<u8>) {
    rgba_to_nv12_bt709_strided(rgba, width, height, width, out);
}

pub fn rgba_to_nv12_bt709_strided(rgba: &[u8], width: usize, height: usize, stride: usize, out: &mut Vec<u8>) {
    debug_assert_eq!(width % 2, 0);
    debug_assert_eq!(height % 2, 0);
    debug_assert!(stride >= width);
    debug_assert_eq!(rgba.len(), width * height * 4);
    let y_len = stride * height;
    out.clear();
    out.resize(y_len + y_len / 2, 0);
    let (y_plane, uv_plane) = out.split_at_mut(y_len);
    for row in 0..height {
        let src_row = &rgba[row * width * 4..(row + 1) * width * 4];
        let dst_row = &mut y_plane[row * stride..row * stride + width];
        for (dst, px) in dst_row.iter_mut().zip(src_row.chunks_exact(4)) {
            *dst = rgb_to_y_bt709(px[0], px[1], px[2]);
        }
    }
    for row_pair in 0..(height / 2) {
        let top = &rgba[(row_pair * 2) * width * 4..(row_pair * 2 + 1) * width * 4];
        let bot = &rgba[(row_pair * 2 + 1) * width * 4..(row_pair * 2 + 2) * width * 4];
        let uv_row = &mut uv_plane[row_pair * stride..row_pair * stride + width];
        for col_pair in 0..(width / 2) {
            let p0 = col_pair * 8;
            let p1 = p0 + 4;
            let avg = |c: usize| (i32::from(top[p0 + c]) + i32::from(top[p1 + c]) + i32::from(bot[p0 + c]) + i32::from(bot[p1 + c]) + 2) >> 2;
            let (cb, cr) = rgb_to_cbcr_bt709(avg(0), avg(1), avg(2));
            uv_row[col_pair * 2] = cb;
            uv_row[col_pair * 2 + 1] = cr;
        }
    }
}

pub fn nv12_planes_tight(width: usize, height: usize) -> io::Result<usize> {
    width
        .checked_mul(height)
        .and_then(|y| y.checked_add(y / 2))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "NV12 frame size overflows memory"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_nv12(r: u8, g: u8, b: u8) -> (u8, u8, u8) {
        let rgba = [r, g, b, 255].repeat(4);
        let mut out = Vec::new();
        rgba_to_nv12_bt709(&rgba, 2, 2, &mut out);
        assert_eq!(out.len(), 6);
        (out[0], out[4], out[5])
    }

    #[test]
    fn bt709_limited_range_primaries_match_reference_values() {
        assert_eq!(solid_nv12(0, 0, 0), (16, 128, 128));
        assert_eq!(solid_nv12(255, 255, 255), (235, 128, 128));
        let (ry, rcb, rcr) = solid_nv12(255, 0, 0);
        assert!((i16::from(ry) - 63).abs() <= 1, "red Y={ry}");
        assert!((i16::from(rcb) - 102).abs() <= 1, "red Cb={rcb}");
        assert!((i16::from(rcr) - 240).abs() <= 1, "red Cr={rcr}");
        let (gy, gcb, gcr) = solid_nv12(0, 255, 0);
        assert!((i16::from(gy) - 173).abs() <= 1, "green Y={gy}");
        assert!((i16::from(gcb) - 42).abs() <= 1, "green Cb={gcb}");
        assert!((i16::from(gcr) - 26).abs() <= 1, "green Cr={gcr}");
        let (by, bcb, bcr) = solid_nv12(0, 0, 255);
        assert!((i16::from(by) - 32).abs() <= 1, "blue Y={by}");
        assert!((i16::from(bcb) - 240).abs() <= 1, "blue Cb={bcb}");
        assert!((i16::from(bcr) - 118).abs() <= 1, "blue Cr={bcr}");
        for rgb in [[0, 0, 0], [255, 255, 255], [255, 0, 0], [0, 255, 0], [0, 0, 255], [128, 64, 200]] {
            let (y, cb, cr) = solid_nv12(rgb[0], rgb[1], rgb[2]);
            let back = ycbcr_to_rgb_bt709(y, cb, cr);
            for (got, want) in back.iter().zip(rgb) {
                assert!((i16::from(*got) - i16::from(want)).abs() <= 2, "{rgb:?} came back as {back:?}");
            }
        }
    }

    #[test]
    fn strided_planes_leave_padding_and_match_tight_rows() {
        let (w, h, stride) = (6usize, 4usize, 16usize);
        let rgba: Vec<u8> = (0..w * h * 4).map(|i| (i * 37 % 251) as u8).collect();
        let (mut tight, mut padded) = (Vec::new(), Vec::new());
        rgba_to_nv12_bt709(&rgba, w, h, &mut tight);
        rgba_to_nv12_bt709_strided(&rgba, w, h, stride, &mut padded);
        assert_eq!(padded.len(), stride * h * 3 / 2);
        for row in 0..h + h / 2 {
            assert_eq!(&padded[row * stride..row * stride + w], &tight[row * w..row * w + w]);
        }
    }
}
