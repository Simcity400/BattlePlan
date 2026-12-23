use crate::Quality;

pub const MB: f64 = 1_000_000.0;
pub const HEADROOM: f64 = 0.95;
pub(crate) const GOOD_AT: f64 = 1.0;
pub(crate) const FAIR_AT: f64 = 0.5;
pub(crate) const MIN_VIDEO_BPS: f64 = 100_000.0;
pub(crate) const VBV_SECONDS: f64 = 1.0;
pub const PROBE_SAMPLES: usize = 3;
pub const PROBE_SECONDS: f64 = 2.0;
pub const PROBE_FPS: u32 = 30;
pub const PROBE_SHORT: u32 = 1080;
pub const PROBE_QUALITY: Quality = Quality::Standard;
pub const SMALLEST_PALETTE: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub short: u32,
    pub fps: u32,
}

pub(crate) const VIDEO_LADDER: [Step; 6] = [
    Step { short: 2160, fps: 60 },
    Step { short: 2160, fps: 30 },
    Step { short: 1080, fps: 60 },
    Step { short: 1080, fps: 30 },
    Step { short: 720, fps: 30 },
    Step { short: 540, fps: 30 },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    View([u32; 2]),
    Wide,
    Tall,
    Square,
}

fn even_down(value: f64) -> u32 {
    ((value / 2.0).floor() * 2.0).max(2.0) as u32
}

impl Shape {
    pub fn size(self, short: u32) -> Option<[u32; 2]> {
        let long = even_down(f64::from(short) * 16.0 / 9.0);
        match self {
            Shape::Wide => Some([long, short]),
            Shape::Tall => Some([short, long]),
            Shape::Square => Some([short, short]),
            Shape::View([width, height]) => {
                let own = width.min(height);
                (short <= own).then(|| {
                    let factor = f64::from(short) / f64::from(own.max(1));
                    [even_down(f64::from(width) * factor), even_down(f64::from(height) * factor)]
                })
            }
        }
    }

    pub fn loop_sizes(self) -> Vec<[u32; 2]> {
        match self {
            Shape::Wide => vec![[960, 540], [640, 360], [480, 270]],
            Shape::Tall => vec![[540, 960], [360, 640], [270, 480]],
            Shape::Square => vec![[1080, 1080], [720, 720], [480, 480]],
            Shape::View(view) => vec![view],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Good,
    Fair,
    Low,
}

impl Level {
    pub fn of(share: f64) -> Self {
        if share >= GOOD_AT {
            Level::Good
        } else if share >= FAIR_AT {
            Level::Fair
        } else {
            Level::Low
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Level::Good => "Good",
            Level::Fair => "Fair",
            Level::Low => "Low",
        }
    }
}

fn pixels(size: [u32; 2]) -> f64 {
    f64::from(size[0]) * f64::from(size[1])
}

pub fn budget(limit_mb: f64, seconds: f64, audio_bps: f64) -> f64 {
    (limit_mb * MB * 8.0 * HEADROOM - audio_bps * seconds) / seconds.max(f64::MIN_POSITIVE)
}

pub fn share(rate: f64, need: f64, size: [u32; 2], fps: u32) -> f64 {
    rate / (need * pixels(size) * f64::from(fps)).max(f64::MIN_POSITIVE)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ask {
    pub limit_mb: f64,
    pub seconds: f64,
    pub audio_bps: f64,
    pub quality: Quality,
    pub shape: Shape,
    pub size: Option<u32>,
    pub fps: Option<u32>,
    pub need: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub size: [u32; 2],
    pub fps: u32,
    pub video_bps: f64,
    pub bytes: f64,
    pub level: Level,
    pub too_long: bool,
}

fn steps(ask: &Ask) -> Vec<([u32; 2], u32)> {
    let shorts = [2160, 1080, 720, 540];
    let wanted: Vec<Step> = match (ask.size, ask.fps) {
        (Some(short), Some(fps)) => vec![Step { short, fps }],
        (Some(short), None) => [60, 30].map(|fps| Step { short, fps }).to_vec(),
        (None, Some(fps)) => shorts.map(|short| Step { short, fps }).to_vec(),
        (None, None) => VIDEO_LADDER.to_vec(),
    };
    wanted.into_iter().filter_map(|step| ask.shape.size(step.short).map(|size| (size, step.fps))).collect()
}

pub fn video(ask: &Ask) -> Option<Plan> {
    let room = budget(ask.limit_mb, ask.seconds, ask.audio_bps);
    let plans: Vec<Plan> = steps(ask)
        .into_iter()
        .map(|(size, fps)| {
            let rate = room.min(f64::from(ask.quality.target_bitrate(size[0], size[1], fps)));
            Plan { size, fps, video_bps: rate, bytes: (rate + ask.audio_bps) * ask.seconds / 8.0, level: Level::of(share(rate, ask.need, size, fps)), too_long: false }
        })
        .collect();
    let chosen = plans.iter().find(|plan| plan.level == Level::Good).or(plans.last()).copied()?;
    Some(Plan { too_long: chosen.video_bps < MIN_VIDEO_BPS, ..chosen })
}

pub fn uncapped_bytes(quality: Quality, size: [u32; 2], fps: u32, seconds: f64, audio_bps: f64) -> f64 {
    (f64::from(quality.target_bitrate(size[0], size[1], fps)) + audio_bps) * seconds / 8.0
}

pub fn at_most_seconds(limit_mb: f64, audio_bps: f64) -> f64 {
    limit_mb * MB * 8.0 * HEADROOM / (MIN_VIDEO_BPS + audio_bps)
}

pub fn good_seconds(limit_mb: f64, need: f64, size: [u32; 2], fps: u32, audio_bps: f64) -> f64 {
    limit_mb * MB * 8.0 * HEADROOM / (need * pixels(size) * f64::from(fps) * GOOD_AT + audio_bps)
}

pub fn shortened_to(from: i32, seconds: f64, hours_per_second: f64) -> i32 {
    from + (seconds * hours_per_second).floor() as i32
}

pub fn faster(from: i32, to: i32, seconds: f64) -> f64 {
    (f64::from(to - from) / seconds.max(f64::MIN_POSITIVE)).ceil().max(1.0)
}

pub fn retry_rate(rate: f64, limit_mb: f64, first_bytes: f64, seconds: f64, audio_bps: f64, overhead_bytes: f64) -> f64 {
    let limit = limit_mb * MB;
    let bound = (limit * 8.0 - audio_bps * seconds - overhead_bytes * 8.0) / (seconds + VBV_SECONDS);
    (rate * limit * HEADROOM / first_bytes.max(1.0)).min(bound)
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopFormat {
    Gif,
    Webp,
}

pub fn palette(quality: Quality) -> u32 {
    match quality {
        Quality::Standard => 64,
        Quality::High => 128,
        Quality::Maximum => 256,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoopAsk {
    pub limit_mb: f64,
    pub frames: u32,
    pub format: LoopFormat,
    pub quality: Quality,
    pub sizes: Vec<[u32; 2]>,
    pub need: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopPlan {
    pub size: [u32; 2],
    pub palette: Option<u32>,
    pub dither: bool,
    pub frame_bytes: Option<f64>,
    pub bytes: f64,
    pub level: Level,
    pub too_long: bool,
}

pub fn palettes(quality: Quality) -> Vec<u32> {
    std::iter::successors(Some(palette(quality)), |&colours| (colours > SMALLEST_PALETTE).then_some(colours / 2)).collect()
}

fn gif_bytes(need: f64, size: [u32; 2], frames: u32, colours: u32, full: u32) -> f64 {
    need * pixels(size) * f64::from(frames) / 8.0 * f64::from(colours).log2() / f64::from(full).log2()
}

pub fn loop_plan(ask: &LoopAsk) -> Option<LoopPlan> {
    let room = ask.limit_mb * MB * HEADROOM;
    let plans: Vec<LoopPlan> = ask
        .sizes
        .iter()
        .map(|&size| {
            let wanted = ask.need * pixels(size) * f64::from(ask.frames) / 8.0;
            let level = Level::of(room / wanted.max(f64::MIN_POSITIVE));
            match ask.format {
                LoopFormat::Webp => {
                    let budget = (wanted > room).then(|| room / f64::from(ask.frames.max(1)));
                    LoopPlan { size, palette: None, dither: false, frame_bytes: budget, bytes: wanted.min(room), level, too_long: false }
                }
                LoopFormat::Gif => {
                    let full = palette(ask.quality);
                    let fitting = palettes(ask.quality).into_iter().map(|colours| (colours, gif_bytes(ask.need, size, ask.frames, colours, full))).find(|(_, bytes)| *bytes <= room);
                    let (colours, bytes, too_long) = match fitting {
                        Some((colours, bytes)) => (colours, bytes, false),
                        None => (SMALLEST_PALETTE, gif_bytes(ask.need, size, ask.frames, SMALLEST_PALETTE, full), true),
                    };
                    LoopPlan { size, palette: Some(colours), dither: colours > SMALLEST_PALETTE, frame_bytes: None, bytes, level, too_long }
                }
            }
        })
        .collect();
    plans.iter().find(|plan| plan.level == Level::Good && !plan.too_long).or(plans.last()).copied()
}

