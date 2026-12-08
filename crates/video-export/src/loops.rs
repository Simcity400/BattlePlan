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
    fn ping_pong_plays_forward_then_back_to_the_start_in_the_loop_s_own_length() {
        assert_eq!(order(5, Seam::StartEqualsEnd), [0, 1, 2, 3, 4]);
        assert_eq!(order(8, Seam::PingPong), [0, 1, 2, 3, 4, 3, 2, 1], "each way takes half and the seam does not repeat the first frame");
        assert_eq!(sources(8, Seam::PingPong), 5);
        assert_eq!(order(7, Seam::PingPong), [0, 1, 2, 3, 2, 1, 0]);
        assert_eq!(order(90, Seam::PingPong).len(), 90, "Length is the whole loop");
    }
}
