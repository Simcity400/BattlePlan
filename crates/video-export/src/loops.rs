use serde::{Deserialize, Serialize};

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

pub fn order(frames: u32, seam: Seam) -> Vec<u32> {
    let count = sources(frames, seam);
    match seam {
        Seam::StartEqualsEnd => (0..count).collect(),
        Seam::PingPong => {
            let last = u32::from(frames % 2 == 0);
            (0..count).chain((last..count.saturating_sub(1)).rev()).take(frames as usize).collect()
        }
    }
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
