use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub x: f32,
    pub z: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Framing {
    pub hour: i32,
    pub view: View,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub min_height: f32,
    pub max_height: f32,
}

impl Limits {
    pub fn clamp(self, height: f32) -> f32 {
        height.clamp(self.min_height, self.max_height)
    }
}

pub fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn blend(from: View, to: View, eased: f64) -> View {
    let lerp = |a: f32, b: f32| (f64::from(a) + (f64::from(b) - f64::from(a)) * eased) as f32;
    let log = |height: f32| f64::from(height.max(f32::MIN_POSITIVE)).ln();
    View { x: lerp(from.x, to.x), z: lerp(from.z, to.z), height: (log(from.height) + (log(to.height) - log(from.height)) * eased).exp() as f32 }
}

pub fn scripted(framings: &[Framing], hour: f64) -> Option<View> {
    let first = framings.first()?;
    if hour <= f64::from(first.hour) {
        return Some(first.view);
    }
    let pair = framings.windows(2).find(|pair| hour < f64::from(pair[1].hour));
    let Some([from, to]) = pair.map(|pair| [pair[0], pair[1]]) else {
        return framings.last().map(|last| last.view);
    };
    let span = f64::from(to.hour - from.hour);
    Some(blend(from.view, to.view, smoothstep((hour - f64::from(from.hour)) / span)))
}

pub fn sorted(mut framings: Vec<Framing>) -> Vec<Framing> {
    framings.sort_by_key(|framing| framing.hour);
    framings.dedup_by_key(|framing| framing.hour);
    framings
}

pub fn zoomed(view: View, zoom: f32, limits: Limits) -> View {
    View { height: limits.clamp(view.height * zoom), ..view }
}

pub fn zoom_within(zoom: f32, follow_height: f32, limits: Limits) -> f32 {
    let height = follow_height.max(f32::MIN_POSITIVE);
    zoom.clamp(limits.min_height / height, limits.max_height / height)
}

pub fn closing(end: View, start: View, progress: f64) -> View {
    blend(end, start, smoothstep(progress))
}

pub fn smoothed(views: &[View], radius: usize) -> Vec<View> {
    (0..views.len())
        .map(|at| {
            let window = &views[at.saturating_sub(radius)..(at + radius + 1).min(views.len())];
            let count = window.len() as f64;
            let mean = |pick: fn(&View) -> f64| window.iter().map(pick).sum::<f64>() / count;
            View {
                x: mean(|view| f64::from(view.x)) as f32,
                z: mean(|view| f64::from(view.z)) as f32,
                height: mean(|view| f64::from(view.height.max(f32::MIN_POSITIVE)).ln()).exp() as f32,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: View = View { x: 100.0, z: 200.0, height: 100.0 };
    const B: View = View { x: 300.0, z: 600.0, height: 1600.0 };
    const LIMITS: Limits = Limits { min_height: 75.0, max_height: 2400.0 };

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() <= 1e-3 * b.abs().max(1.0)
    }

    #[test]
    fn a_scripted_move_holds_before_its_first_framing_and_after_its_last_and_one_framing_is_fixed() {
        let path = [Framing { hour: 10, view: A }, Framing { hour: 20, view: B }];
        assert_eq!(scripted(&path, 0.0), Some(A));
        assert_eq!(scripted(&path, 10.0), Some(A));
        assert_eq!(scripted(&path, 20.0), Some(B));
        assert_eq!(scripted(&path, 900.0), Some(B));
        let one = [Framing { hour: 15, view: B }];
        assert!([0.0, 15.0, 400.0].iter().all(|&hour| scripted(&one, hour) == Some(B)), "one framing is Fixed at it");
        assert_eq!(scripted(&[], 3.0), None);
    }

    #[test]
    fn between_framings_the_camera_eases_by_smoothstep_with_the_height_in_log_space() {
        let path = [Framing { hour: 0, view: A }, Framing { hour: 100, view: B }];
        let half = scripted(&path, 50.0).unwrap();
        assert!(near(half.x, 200.0) && near(half.z, 400.0), "the centre is linear in the eased value: {half:?}");
        assert!(near(half.height, 400.0), "the height halfway is the geometric mean, 400, not 850: {half:?}");
        let quarter = scripted(&path, 25.0).unwrap();
        let eased = smoothstep(0.25);
        assert!((eased - 0.15625).abs() < 1e-12);
        assert!(near(quarter.x, 100.0 + 200.0 * eased as f32), "{quarter:?}");
        assert!(near(quarter.height, (100.0_f64 * 16.0_f64.powf(eased)) as f32), "{quarter:?}");
        let early = scripted(&path, 1.0).unwrap();
        assert!(early.x - A.x < 0.07, "smoothstep leaves a framing slowly: {early:?}");
    }

    #[test]
    fn framings_sort_by_hour_and_a_second_framing_at_one_hour_is_dropped() {
        let framings = sorted(vec![Framing { hour: 30, view: B }, Framing { hour: 10, view: A }, Framing { hour: 30, view: A }]);
        assert_eq!(framings.iter().map(|framing| framing.hour).collect::<Vec<_>>(), [10, 30]);
    }

    #[test]
    fn a_follow_zoom_clamps_each_hour_on_its_own_and_is_limited_at_input_by_the_preview_hour() {
        let zoom = 2.0;
        assert_eq!(zoomed(View { height: 600.0, ..A }, zoom, LIMITS).height, 1200.0);
        assert_eq!(zoomed(View { height: 1500.0, ..A }, zoom, LIMITS).height, 2400.0, "an hour past the limit clamps");
        assert_eq!(zoomed(View { height: 600.0, ..A }, zoom, LIMITS).height, 1200.0, "and the zoom itself is unchanged for the next hour");
        assert_eq!(zoom_within(8.0, 600.0, LIMITS), 4.0, "at input the zoom keeps the preview hour within the limits");
        assert_eq!(zoom_within(0.01, 600.0, LIMITS), 0.125);
    }

    #[test]
    fn the_closing_seam_returns_the_camera_to_its_first_framing() {
        assert_eq!(closing(B, A, 0.0), B);
        assert_eq!(closing(B, A, 1.0), A);
        assert!(near(closing(B, A, 0.5).height, 400.0));
    }

    #[test]
    fn display_smoothing_spreads_a_jump_keeps_a_steady_camera_and_radius_zero_is_the_input() {
        let steady = vec![A; 9];
        assert_eq!(smoothed(&steady, 3), steady);
        let jump: Vec<View> = (0..9).map(|at| if at < 4 { A } else { B }).collect();
        assert_eq!(smoothed(&jump, 0), jump);
        let soft = smoothed(&jump, 2);
        assert!(soft.windows(2).all(|pair| pair[0].x <= pair[1].x), "the jump becomes a ramp: {soft:?}");
        assert!(soft[3].x > A.x && soft[4].x < B.x, "the hours around the jump move part way: {soft:?}");
        assert_eq!((soft[0], soft[8]), (A, B), "far from the jump the camera is the target");
    }
}
