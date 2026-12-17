
use viewer_gpu::camera::{Camera, WATER_HEIGHT, frustum::TERRAIN_TOP};
use viewer_gpu::province_map::HeightField;

const TOUCH: f32 = 1e-4;
const BISECTIONS: u32 = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Pick {
    #[default]
    Idle,
    Choosing,
    At([f32; 2]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Choice {
    Wait,
    Cancel,
    Start([f32; 2]),
}

pub(super) fn choose(escape: bool, clicked: Option<[f32; 3]>, width: f32) -> Choice {
    if escape {
        return Choice::Cancel;
    }
    match clicked {
        Some([x, _, z]) => Choice::Start([x.rem_euclid(width.max(1.0)), z]),
        None => Choice::Wait,
    }
}

pub(super) fn ground_at(
    camera: &Camera,
    screen: [f32; 2],
    viewport: [u32; 2],
    field: &HeightField<'_>,
) -> Option<[f32; 3]> {
    let direction = camera.pick_ray(screen, viewport);
    let forward = camera.look_direction();
    let depth: f32 = (0..3).map(|axis| direction[axis] * forward[axis]).sum();
    if depth.is_nan() || depth <= 0.0 {
        return None;
    }
    first_meeting(
        camera.eye(),
        direction,
        camera.lens().far / depth,
        camera.map.y(),
        &|x, z| field.surface_height(x, z),
    )
}

fn within(origin: f32, slope: f32, low: f32, high: f32) -> Option<[f32; 2]> {
    if slope == 0.0 {
        return (low..=high)
            .contains(&origin)
            .then_some([f32::NEG_INFINITY, f32::INFINITY]);
    }
    let [a, b] = [(low - origin) / slope, (high - origin) / slope];
    Some([a.min(b), a.max(b)])
}

fn first_meeting(
    eye: [f32; 3],
    direction: [f32; 3],
    far: f32,
    rows: f32,
    ground: &dyn Fn(f32, f32) -> f32,
) -> Option<[f32; 3]> {
    let [dx, dy, dz] = direction;
    if !eye.iter().chain(&direction).all(|value| value.is_finite()) || far.is_nan() || far <= 0.0 {
        return None;
    }
    let [low_y, high_y] = within(eye[1], dy, f32::NEG_INFINITY, TERRAIN_TOP)?;
    let [low_z, high_z] = within(eye[2], dz, 0.0, rows)?;
    let start = low_y.max(low_z).max(0.0);
    let end = high_y.min(high_z).min(far);
    if start.is_nan() || end.is_nan() || start > end {
        return None;
    }
    let mut origin: [f32; 3] = std::array::from_fn(|axis| eye[axis] + direction[axis] * start);
    if start == low_y && start > 0.0 {
        origin[1] = TERRAIN_TOP;
    }
    let [ox, oy, oz] = origin;
    let mut end = end - start;
    let at = |t: f32| [ox + dx * t, oy + dy * t, oz + dz * t];
    let over_ground = |t: f32| {
        let [x, y, z] = at(t);
        y - ground(x, z)
    };
    let place = |t: f32| {
        let [x, _, z] = at(t);
        [x, ground(x, z).max(WATER_HEIGHT), z]
    };
    let entry = over_ground(0.0).min(oy - WATER_HEIGHT);
    if entry < -TOUCH {
        return None;
    }
    if entry <= TOUCH {
        return Some(place(0.0));
    }
    let water = (dy < 0.0)
        .then(|| (oy - WATER_HEIGHT) / -dy)
        .filter(|t| *t <= end);
    if let Some(water) = water {
        end = water;
    }
    let families = [(ox, dx), (oz, dz), (ox - oz, dx - dz), (ox + oz, dx + dz)];
    let mut lines = families.map(|(value, slope)| {
        if slope > 0.0 {
            value.floor() + 1.0
        } else if slope < 0.0 {
            value.ceil() - 1.0
        } else {
            f32::NAN
        }
    });
    let crossing = |family: usize, line: f32| {
        let (value, slope) = families[family];
        if line.is_nan() {
            f32::INFINITY
        } else {
            (line - value) / slope
        }
    };
    let mut a = 0.0;
    let mut above = over_ground(a);
    while a < end {
        let (family, next) = (0..4)
            .map(|family| (family, crossing(family, lines[family])))
            .fold((0, f32::INFINITY), |best, candidate| {
                if candidate.1 < best.1 {
                    candidate
                } else {
                    best
                }
            });
        let b = next.min(end);
        let below = over_ground(b);
        if below <= 0.0 {
            let [x, _, z] = at(a);
            if ground(x, z) > WATER_HEIGHT {
                return Some(place(a + (b - a) * above / (above - below)));
            }
            let (mut low, mut high) = (a, b);
            for _ in 0..BISECTIONS {
                let middle = 0.5 * (low + high);
                if over_ground(middle) > 0.0 {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            return Some(place(high));
        }
        if next >= end {
            break;
        }
        lines[family] += families[family].1.signum();
        (a, above) = (b, below);
    }
    water.map(place)
}

impl Pick {
    pub(super) fn at(self) -> Option<[f32; 2]> {
        match self {
            Self::At(at) => Some(at),
            _ => None,
        }
    }

    pub(super) fn choosing(self) -> bool {
        self == Self::Choosing
    }
}
