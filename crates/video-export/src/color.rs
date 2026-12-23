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

pub(crate) fn rgb_to_y_bt709(r: u8, g: u8, b: u8) -> u8 {
    let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
    (16 + ((11_966 * r + 40_254 * g + 4_064 * b + 32_768) >> 16)).clamp(16, 235) as u8
}

pub(crate) fn rgb_to_cbcr_bt709(r: i32, g: i32, b: i32) -> (u8, u8) {
    let cb = 128 + ((-6_596 * r - 22_179 * g + 28_775 * b + 32_768) >> 16);
    let cr = 128 + ((28_775 * r - 26_149 * g - 2_626 * b + 32_768) >> 16);
    (cb.clamp(16, 240) as u8, cr.clamp(16, 240) as u8)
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

pub(crate) fn nv12_planes_tight(width: usize, height: usize) -> io::Result<usize> {
    width
        .checked_mul(height)
        .and_then(|y| y.checked_add(y / 2))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "NV12 frame size overflows memory"))
}
