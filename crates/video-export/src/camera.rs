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
